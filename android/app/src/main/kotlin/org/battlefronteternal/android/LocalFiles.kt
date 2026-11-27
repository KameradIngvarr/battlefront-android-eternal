package org.battlefronteternal.android

import java.io.File
import java.io.FilterInputStream
import java.io.InputStream
import java.io.RandomAccessFile
import java.net.URI
import java.text.Normalizer
import java.util.Locale

internal val contentRoots = setOf("maps", "sides", "common", "audio")
private val reservedName = Regex("(?i)^(con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\\.|$)")
private val encodedSeparator = Regex("(?i)%(2f|5c)")

internal fun safeName(path: String): Boolean =
    path.length <= 1024 && path.none { it < ' ' || it == '\\' || it == ':' } &&
        path.split('/').all { it.isNotEmpty() && !it.endsWith('.') && !it.endsWith(' ') && !reservedName.containsMatchIn(it) }

internal fun contentName(path: String): Boolean =
    safeName(path) && (path == ".prepare.json" || (path.contains('/') && path.substringBefore('/') in contentRoots))

internal fun decodePath(encoded: String): String? {
    if (!encoded.startsWith('/') || encodedSeparator.containsMatchIn(encoded)) return null
    if (encoded == "/") return ""
    val path = runCatching { URI("https://localhost$encoded").path.substring(1) }.getOrNull() ?: return null
    return path.takeIf { '\uFFFD' !in it && !encodedSeparator.containsMatchIn(it) && safeName(it) }
}

internal fun fileBelow(root: File, path: String): File? {
    if (!safeName(path)) return null
    val base = root.canonicalFile
    val file = File(base, path).canonicalFile
    return file.takeIf { it.path.startsWith(base.path + File.separator) }
}

internal fun foldName(name: String) =
    Normalizer.normalize(name, Normalizer.Form.NFC).lowercase(Locale.ROOT)

internal fun findContentFile(root: File, path: String): File? {
    val namespace = path.substringBefore('/')
    if (namespace !in contentRoots || !path.contains('/')) return null
    val exact = fileBelow(root, path) ?: return null
    if (exact.isFile) return exact

    // A Windows export can store only one spelling of a texture referenced
    // with different casing in the prepared metadata. Keep exact paths first.
    var resolved = namespace
    var directory = fileBelow(root, resolved) ?: return null
    for (part in path.substringAfter('/').split('/')) {
        val folded = foldName(part)
        val spelling = if (File(directory, part).exists()) part else
            directory.list()?.singleOrNull { foldName(it) == folded } ?: return null
        resolved += "/$spelling"
        directory = fileBelow(root, resolved) ?: return null
    }
    return directory.takeIf { it.isFile }
}

internal data class ByteRange(val start: Long, val end: Long) {
    val length get() = end - start + 1
}

private val rangePattern = Regex("bytes=([0-9]*)-([0-9]*)")

internal fun byteRange(header: String, size: Long): ByteRange? {
    val (first, last) = rangePattern.matchEntire(header.trim())?.destructured ?: return null
    if (size <= 0 || first.isEmpty() && last.isEmpty()) return null
    fun offset(text: String) = text.trimStart('0').ifEmpty { "0" }.toLongOrNull() ?: Long.MAX_VALUE
    val start = if (first.isEmpty()) (size - offset(last)).coerceAtLeast(0) else offset(first)
    val end = if (first.isEmpty() || last.isEmpty()) size - 1 else offset(last).coerceAtMost(size - 1)
    return if (start <= end) ByteRange(start, end) else null
}

internal class FileSlice(file: File, start: Long, private var remaining: Long) : InputStream() {
    private val source = RandomAccessFile(file, "r").apply { seek(start) }

    override fun read(): Int {
        if (remaining == 0L) return -1
        return source.read().also { if (it >= 0) remaining-- }
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        if (length == 0) return 0
        if (remaining == 0L) return -1
        return source.read(buffer, offset, minOf(length.toLong(), remaining).toInt())
            .also { if (it > 0) remaining -= it }
    }

    override fun available() = remaining.coerceAtMost(Int.MAX_VALUE.toLong()).toInt()

    override fun close() = source.close()
}

// WebView seeks the Java stream using the original Range header before it
// delivers the WebResourceResponse. Expose the logical file size and satisfy
// that seek without reading the prefix of our already bounded response body.
internal class InterceptedRangeBody(
    body: InputStream, private val size: Long, private var prefix: Long,
) : FilterInputStream(body) {
    override fun available(): Int = if (size <= Int.MAX_VALUE) size.toInt() else 0

    override fun skip(count: Long): Long {
        val skipped = minOf(count.coerceAtLeast(0L), prefix)
        prefix -= skipped
        return skipped
    }
}

private val mediaTypes = mapOf(
    "json" to "application/json", "wasm" to "application/wasm", "css" to "text/css",
    "png" to "image/png", "jpeg" to "image/jpeg", "jpg" to "image/jpeg",
    "webp" to "image/webp", "gif" to "image/gif", "ktx2" to "image/ktx2",
    "wav" to "audio/wav", "ogg" to "audio/ogg", "opus" to "audio/ogg",
    "mp3" to "audio/mpeg", "flac" to "audio/flac", "m4a" to "audio/mp4",
    "webm" to "video/webm", "mp4" to "video/mp4",
    "ttf" to "font/ttf", "woff" to "font/woff", "woff2" to "font/woff2",
    "txt" to "text/plain", "md" to "text/plain",
)
private val engineTypes = mapOf("html" to "text/html", "js" to "text/javascript", "mjs" to "text/javascript", "svg" to "image/svg+xml")

internal fun mimeType(path: String, engine: Boolean = false): String {
    val ext = path.substringAfterLast('.', "").lowercase(Locale.ROOT)
    return (if (engine) engineTypes[ext] else null) ?: mediaTypes[ext] ?: "application/octet-stream"
}
