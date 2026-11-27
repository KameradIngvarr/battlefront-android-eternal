package org.battlefronteternal.android

import org.apache.commons.compress.archivers.zip.ZipArchiveEntry
import org.apache.commons.compress.archivers.zip.ZipFile
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.nio.file.StandardOpenOption
import java.security.MessageDigest
import java.util.UUID
import java.util.concurrent.CancellationException
import java.util.zip.CRC32

private const val MANIFEST = "bfe-content-manifest.json"
private const val RECEIPT = ".bfe-import.json"
private const val MAX_FILES = 300_000
private const val MAX_BYTES = 256L * 1024 * 1024 * 1024
private const val MAX_MANIFEST = 64L * 1024 * 1024
private const val MARGIN = 64L * 1024 * 1024
private const val MAX_ARCHIVE = MAX_BYTES + 2L * 1024 * 1024 * 1024
private val generationName = Regex("content-[a-f0-9-]{36}")
private val stageName = Regex("\\.import-[a-f0-9-]{36}")
private val hex = Regex("[a-f0-9]{64}")
private val playableMap = Regex("maps/[^/]+/map\\.json")

internal data class ImportProgress(val phase: String, val done: Long, val total: Long?, val free: Long)
internal class PackError(message: String) : IOException(message)

private data class PackFile(val name: String, val size: Long, val sha256: String, val link: String?, val hardlink: Boolean)
private data class Manifest(val files: Map<String, PackFile>, val bytes: Long)

internal class PackStore(
    private val root: File, private val version: JSONObject, private val freeSpace: () -> Long = { root.usableSpace },
) {
    private val marker get() = File(root, "active")

    fun active(): File? {
        val name = runCatching { marker.readText() }.getOrNull() ?: return null
        if (!generationName.matches(name)) return null
        return fileBelow(root, name)?.takeIf { it.isDirectory && File(it, RECEIPT).isFile }
    }

    // Call only on the import executor, with any currently mounted generation
    // pinned until its WebView has been destroyed.
    fun recover(mounted: File? = null) {
        val activeName = active()?.name
        root.listFiles()?.forEach {
            if (stageName.matches(it.name) || it.name == ".active-next" ||
                generationName.matches(it.name) && it.name != activeName && it.name != mounted?.name) {
                remove(it)
            }
        }
    }

    fun importPack(
        expectedLength: Long?, open: () -> InputStream, cancelled: () -> Boolean,
        progress: (ImportProgress) -> Unit,
    ): File {
        if (!root.isDirectory && !root.mkdirs()) throw PackError("Could not create private content storage.")
        val id = UUID.randomUUID().toString()
        val staging = File(root, ".import-$id")
        val destination = File(root, "content-$id")
        if (!staging.mkdir()) throw PackError("Could not create an import staging directory.")
        val payload = File(staging, "payload").apply { mkdir() }
        val archive = File(staging, "input.zip")
        try {
            checkCancelled(cancelled)
            val length = expectedLength?.takeIf { it >= 0 }
            if (length != null && length > MAX_ARCHIVE) throw PackError("The selected export exceeds the archive size limit.")
            requireSpace(length ?: 0)
            open().use { input ->
                FileOutputStream(archive).use { output ->
                    transfer(input, output, MAX_ARCHIVE, cancelled) { done ->
                        requireSpace(0)
                        progress(ImportProgress("Copying the export", done, length, freeSpace()))
                    }.also {
                        if (length != null && it != length) throw PackError("The selected export was truncated or changed during copying.")
                    }
                }
            }

            val reader = try {
                ZipFile.builder().setFile(archive).get()
            } catch (_: IOException) {
                throw PackError("The selected file is not a readable .bfepack. Export the pack again on desktop.")
            }
            reader.use { zip ->
                val entries = readDirectory(zip, cancelled)
                val manifestEntry = entries.remove(MANIFEST)
                    ?: throw PackError("Select a Battlefront Eternal .bfepack exported by the desktop app.")
                if (manifestEntry.size !in 1..MAX_MANIFEST) throw PackError("The export manifest exceeds its size limit.")
                requireSpace(manifestEntry.size)
                val receipt = File(payload, RECEIPT)
                extract(zip, manifestEntry, receipt, null, cancelled) {}
                val manifest = parseManifest(receipt, cancelled)
                val expected = manifest.files.values.filter { it.link == null }
                if (entries.size != expected.size || expected.any { entries[it.name]?.size != it.size }) {
                    throw PackError("Archive files or sizes do not match the manifest. Export the pack again on desktop.")
                }
                // Includes every alias at full size for filesystems where hardlinks
                // fail, and measured free space already accounts for the active
                // pack and the temporary archive.
                progress(ImportProgress("Checking space for verified content", 0, manifest.bytes + MARGIN, freeSpace()))
                requireSpace(manifest.bytes)
                var done = 0L
                for (file in expected) {
                    checkCancelled(cancelled)
                    val target = outputPath(payload, file.name)
                    extract(zip, entries.getValue(file.name), target, file.sha256, cancelled) {
                        progress(ImportProgress("Verifying and importing", done + it, manifest.bytes, freeSpace()))
                    }
                    done += file.size
                }
                for (file in manifest.files.values) {
                    val link = file.link ?: continue
                    checkCancelled(cancelled)
                    val target = outputPath(payload, file.name, reserve = false)
                    val source = File(payload, link)
                    val linked = target.isFile && Files.isSameFile(target.toPath(), source.toPath()) ||
                        file.hardlink && runCatching { Files.createLink(target.toPath(), source.toPath()) }.isSuccess
                    if (!linked) source.inputStream().use { input ->
                        Files.newOutputStream(target.toPath(), StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE).use { output ->
                            val count = transfer(input, output, file.size, cancelled) {
                                progress(ImportProgress("Restoring shared files", done + it, manifest.bytes, freeSpace()))
                            }
                            if (count != file.size) throw PackError("A shared content file was truncated.")
                        }
                    }
                    done += file.size
                    progress(ImportProgress("Restoring shared files", done, manifest.bytes, freeSpace()))
                }
                verifyPreparation(payload, version)
            }
            checkCancelled(cancelled)
            Files.move(payload.toPath(), destination.toPath(), StandardCopyOption.ATOMIC_MOVE)
            val pending = File(root, ".active-next")
            FileOutputStream(pending).use {
                it.write(destination.name.toByteArray(Charsets.US_ASCII))
                it.fd.sync()
            }
            checkCancelled(cancelled)
            Files.move(pending.toPath(), marker.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
            return destination
        } finally {
            remove(staging)
            if (destination.name != active()?.name) remove(destination)
        }
    }

    private fun requireSpace(needed: Long) {
        val free = freeSpace()
        if (free < needed + MARGIN) {
            val mib = 1024 * 1024L
            throw PackError("Free space is too low. Need " + ((needed + MARGIN + mib - 1) / mib) +
                " MiB free for this step. Available: " + (free / mib) + " MiB.")
        }
    }
}

private fun readDirectory(zip: ZipFile, cancelled: () -> Boolean): MutableMap<String, ZipArchiveEntry> {
    val entries = HashMap<String, ZipArchiveEntry>()
    for (entry in zip.entries.asSequence()) {
        checkCancelled(cancelled)
        val name = entry.name
        val type = (entry.externalAttributes ushr 16).toInt() and 0xf000
        if (entry.isDirectory || type != 0 && type != 0x8000 || entry.generalPurposeBit.usesEncryption() ||
            !zip.canReadEntryData(entry) || entry.size < 0 || entry.compressedSize < 0 ||
            name != MANIFEST && !contentName(name)) {
            throw PackError("The export contains an unsafe, encrypted or unsupported ZIP entry.")
        }
        if (entries.put(name, entry) != null || entries.size > MAX_FILES + 1) {
            throw PackError("The export has duplicate entries or exceeds its file limit.")
        }
    }
    return entries
}

private fun parseManifest(receipt: File, cancelled: () -> Boolean): Manifest {
    val json = JSONObject(receipt.readText(Charsets.UTF_8))
    val version = json.opt("version")
    if (json.opt("format") != "battlefront-eternal-content" || version !is Number || version.toDouble() != 1.0) {
        throw PackError("Unsupported content export version. Re-export a version 1 .bfepack with a compatible desktop build.")
    }
    val list = json.optJSONArray("files") ?: throw PackError("The export manifest is missing its file list.")
    if (list.length() !in 1..MAX_FILES) throw PackError("The export manifest has an invalid file count.")
    val files = LinkedHashMap<String, PackFile>()
    val folded = HashMap<String, PackFile>()
    var total = 0L
    for (index in 0 until list.length()) {
        checkCancelled(cancelled)
        val record = list.getJSONObject(index)
        val (name, size, digest) = checksumRecord(record)
        val rawLink = record.opt("linkTo")
        if (rawLink != null && rawLink != JSONObject.NULL && rawLink !is String) throw PackError("Invalid alias in the export.")
        val link = (rawLink as? String)?.takeIf { it.isNotEmpty() }
        if (!contentName(name) || link != null && !contentName(link)) throw PackError("The export manifest contains an unsafe path.")
        val file = PackFile(name, size, digest, link, record.opt("hardlink") == true)
        if (files.put(name, file) != null) throw PackError("The export manifest repeats a path.")
        val previous = folded.putIfAbsent(foldName(name), file)
        if (previous != null && (link != previous.name || size != previous.size || digest != previous.sha256)) {
            throw PackError("The export manifest has conflicting case variants.")
        }
        total += size
        if (total > MAX_BYTES) throw PackError("The extracted pack exceeds its size limit.")
    }
    for (file in files.values) {
        checkCancelled(cancelled)
        if (file.link != null) {
            val original = files[file.link]
            if (original == null || original.link != null || original.size != file.size || original.sha256 != file.sha256) {
                throw PackError("The export manifest has an invalid alias target.")
            }
        }
        var parent = file.name.substringBeforeLast('/', "")
        while (parent.isNotEmpty()) {
            if (foldName(parent) in folded) throw PackError("A content file conflicts with a directory.")
            parent = parent.substringBeforeLast('/', "")
        }
    }
    if ("common/common.json" !in files || files.keys.none(playableMap::matches)) {
        throw PackError("The export lacks shared assets or a prepared map.")
    }
    if (json.has("source") && !json.isNull("source")) {
        val source = json.getJSONObject("source")
        val originalFiles = source.getJSONArray("files")
        if (source.opt("base") != "GameData" || originalFiles.length() > MAX_FILES) throw PackError("Invalid source fingerprint.")
        for (index in 0 until originalFiles.length()) {
            checkCancelled(cancelled)
            if (!safeName(checksumRecord(originalFiles.getJSONObject(index)).first)) throw PackError("Invalid source fingerprint path.")
        }
    }
    return Manifest(files, total)
}

private fun checksumRecord(record: JSONObject): Triple<String, Long, String> {
    val name = record.opt("path") as? String ?: throw PackError("Missing file path in the export manifest.")
    val number = record.opt("size") as? Number ?: throw PackError("Invalid file size in the export manifest.")
    val size = number.toLong()
    val sha = record.opt("sha256") as? String ?: ""
    if (size !in 0..MAX_BYTES || number.toDouble() != size.toDouble() || !hex.matches(sha)) {
        throw PackError("Invalid checksum record in the export manifest.")
    }
    return Triple(name, size, sha)
}

private fun verifyPreparation(root: File, version: JSONObject) {
    val state = File(root, ".prepare.json")
    if (!state.exists()) return // Version 1 also permits developer exports without checkpoints.
    if (state.length() > MAX_MANIFEST) throw PackError("The preparation record is too large.")
    val data = JSONObject(state.readText(Charsets.UTF_8))
    val fields = mapOf("version" to "state", "mapImportVersion" to "maps", "muzzleVersion" to "sides", "commonVersion" to "common")
    if (fields.any { (key, value) -> data.optInt(key, -1) != version.getInt(value) }) {
        throw PackError("The prepared data is from a different engine revision. Prepare and re-export it with this revision on desktop.")
    }
}

private fun outputPath(root: File, path: String, reserve: Boolean = true): File {
    val file = fileBelow(root, path) ?: throw PackError("Invalid path in the content export.")
    Files.createDirectories(file.parentFile!!.toPath())
    if (reserve && !file.createNewFile()) throw PackError("Two files in the export have the same destination.")
    return file
}

private fun extract(
    zip: ZipFile, entry: ZipArchiveEntry, target: File, sha: String?, cancelled: () -> Boolean, progress: (Long) -> Unit,
) {
    val crc = CRC32()
    val digest = sha?.let { MessageDigest.getInstance("SHA-256") }
    val count = zip.getInputStream(entry).use { input ->
        FileOutputStream(target).use { output ->
            transfer(input, output, entry.size, cancelled, checked = { buffer, size ->
                crc.update(buffer, 0, size)
                digest?.update(buffer, 0, size)
            }, progress = progress)
        }
    }
    val actual = digest?.digest()?.let { bytes ->
        val digits = "0123456789abcdef"
        buildString(64) {
            for (byte in bytes) {
                val value = byte.toInt() and 255
                append(digits[value ushr 4])
                append(digits[value and 15])
            }
        }
    }
    if (count != entry.size || crc.value != entry.crc || actual != sha) {
        throw PackError("A file failed size or checksum verification. The export is damaged or incomplete.")
    }
}

private fun transfer(
    input: InputStream, output: OutputStream, limit: Long, cancelled: () -> Boolean,
    checked: (ByteArray, Int) -> Unit = { _, _ -> }, progress: (Long) -> Unit,
): Long {
    val buffer = ByteArray(128 * 1024)
    var count = 0L
    while (true) {
        checkCancelled(cancelled)
        val size = input.read(buffer)
        if (size < 0) return count
        count += size
        if (count > limit) throw PackError("A file expanded beyond its declared size or the archive limit.")
        checked(buffer, size)
        output.write(buffer, 0, size)
        progress(count)
    }
}


private fun checkCancelled(cancelled: () -> Boolean) {
    if (cancelled()) throw CancellationException()
}

private fun remove(file: File) {
    if (file.isDirectory && !Files.isSymbolicLink(file.toPath())) file.listFiles()?.forEach(::remove)
    file.delete()
}
