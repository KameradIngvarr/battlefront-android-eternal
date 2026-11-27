package org.battlefronteternal.android

import org.apache.commons.compress.archivers.zip.Zip64Mode
import org.apache.commons.compress.archivers.zip.ZipArchiveEntry
import org.apache.commons.compress.archivers.zip.ZipArchiveOutputStream
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import java.util.concurrent.CancellationException

class PackStoreTest {
    @get:Rule val temp = TemporaryFolder()

    private val common = "common/common.json" to "{}".toByteArray()
    private val map = "maps/bes2/map.json" to """{"id":"bes2"}""".toByteArray()
    private val stock get() = listOf(common, map)

    private fun record(file: Pair<String, ByteArray>) = JSONObject()
        .put("path", file.first).put("size", file.second.size)
        .put("sha256", MessageDigest.getInstance("SHA-256").digest(file.second).joinToString("") { "%02x".format(it) })

    private fun fixture(
        payload: List<Pair<String, ByteArray>> = stock, records: List<JSONObject> = stock.map(::record),
    ): File {
        val archive = temp.newFile()
        val manifest = JSONObject().put("format", "battlefront-eternal-content")
            .put("version", 1).put("files", JSONArray(records))
        ZipArchiveOutputStream(archive).use { zip ->
            zip.setUseZip64(Zip64Mode.Always)
            for ((name, bytes) in listOf("bfe-content-manifest.json" to manifest.toString().toByteArray()) + payload) {
                val entry = ZipArchiveEntry(name).apply { unixMode = 0x81a4 }
                zip.putArchiveEntry(entry)
                zip.write(bytes)
                zip.closeArchiveEntry()
            }
        }
        return archive
    }

    private fun open(store: PackStore, file: File, cancel: () -> Boolean = { false }) =
        store.importPack(file.length(), file::inputStream, cancel) {}

    @Test fun zip64ExactCaseAliasAndAtomicReplacement() {
        val root = temp.newFolder()
        val store = PackStore(root, JSONObject())
        val alias = record(map).put("path", "maps/bes2/Map.json").put("linkTo", map.first).put("hardlink", true)
        val original = open(store, fixture(records = stock.map(::record) + alias))
        assertEquals(original, store.active())
        assertArrayEquals(map.second, File(original, "maps/bes2/Map.json").readBytes())
        assertArrayEquals(map.second, File(original, map.first).readBytes())
        assertTrue(File(original, ".bfe-import.json").isFile)
        assertThrows(IOException::class.java) {
            open(store, fixture(payload = listOf(common, map.first to ByteArray(map.second.size))))
        }
        assertEquals(original, store.active())
        val replacement = open(store, fixture())
        store.recover(original)
        assertTrue(original.isDirectory)
        store.recover(replacement)
        assertFalse(original.exists())
        assertEquals(replacement, store.active())
    }

    @Test fun refusesUnexpectedMissingTraversalDuplicateAndAliasChains() {
        val store = PackStore(temp.newFolder(), JSONObject())
        val alias = record(map).put("path", "maps/bes2/Map.json").put("linkTo", map.first)
        val chain = record(map).put("path", "maps/bes2/other.json").put("linkTo", "maps/bes2/Map.json")
        val unexpected = "maps/bes2/other.json" to byteArrayOf(1)
        val cases = listOf(
            fixture(payload = stock + unexpected),
            fixture(payload = listOf(map)),
            fixture(payload = stock + ("maps/../outside" to byteArrayOf(1))),
            fixture(payload = stock + map),
            fixture(records = stock.map(::record) + listOf(alias, chain)),
            fixture(records = stock.map(::record) + record(map).put("path", "maps/bes2/Map.json")),
        )
        for (archive in cases) {
            assertThrows(IOException::class.java) { open(store, archive) }
            assertNull(store.active())
        }
    }

    @Test fun truncatedProviderCancellationLowSpaceAndRestartRecovery() {
        val root = temp.newFolder()
        val store = PackStore(root, JSONObject())
        val file = fixture()
        val active = open(store, file)
        assertThrows(IOException::class.java) {
            store.importPack(file.length(), { file.readBytes().copyOf(120).inputStream() }, { false }) {}
        }
        val cancelled = java.util.concurrent.atomic.AtomicBoolean()
        assertThrows(CancellationException::class.java) {
            store.importPack(null, file::inputStream, cancelled::get) { cancelled.set(true) }
        }
        val lowSpace = PackStore(root, JSONObject()) { 1024L }
        assertThrows(PackError::class.java) { open(lowSpace, file) }
        val abandoned = File(root, ".import-00000000-0000-0000-0000-000000000000").apply { mkdir() }
        val unpublished = File(root, "content-00000000-0000-0000-0000-000000000000").apply { mkdir() }
        File(root, ".active-next").writeText(unpublished.name)
        store.recover()
        assertFalse(abandoned.exists())
        assertFalse(unpublished.exists())
        assertEquals(active, store.active())
    }
}
