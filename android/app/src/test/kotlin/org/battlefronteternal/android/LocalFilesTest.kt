package org.battlefronteternal.android

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class LocalFilesTest {
    @get:Rule val temp = TemporaryFolder()

    @Test fun rangesAndBoundedReads() {
        assertEquals(ByteRange(2, 4), byteRange("bytes=2-4", 10))
        assertEquals(ByteRange(2, 9), byteRange("bytes=2-999", 10))
        assertEquals(ByteRange(2, 9), byteRange("bytes=2-", 10))
        assertEquals(ByteRange(7, 9), byteRange("bytes=-3", 10))
        assertEquals(ByteRange(0, 9), byteRange("bytes=-999999999999999999999", 10))
        for (range in listOf("bytes=10-", "bytes=-0", "bytes=-", "bytes=8-2", "bytes=0-1,4-6", "items=0-3")) {
            assertNull(range, byteRange(range, 10))
        }
        assertNull(byteRange("bytes=0-0", 0))
        assertNull(byteRange("bytes=9223372036854775808-", 10))
        val file = temp.newFile().apply { writeText("0123456789") }
        FileSlice(file, 2, 3).use {
            assertEquals("234", it.readBytes().toString(Charsets.UTF_8))
            assertEquals(-1, it.read())
        }
        InterceptedRangeBody(FileSlice(file, 7, 3), 10, 7).use {
            assertEquals(10, it.available())
            assertEquals(7L, it.skip(7))
            assertEquals("789", it.readBytes().toString(Charsets.UTF_8))
        }
    }

    @Test fun decodeAndContainment() {
        assertEquals("audio/A B+c.ogg", decodePath("/audio/A%20B+c.ogg"))
        assertEquals("maps/Map/file%20.png", decodePath("/maps/Map/file%2520.png"))
        for (path in listOf("/maps/../x", "/maps/%2e%2e/x", "/maps%2Fbes2/x", "/maps/%5C/x",
            "/maps/%252f/x", "/maps//x", "/maps/%00", "/maps/%ff", "/maps/NUL.txt", "/maps/%")) {
            assertNull(path, decodePath(path))
        }
        assertNotNull(fileBelow(temp.root, "maps/Map/file.png"))
        assertNull(fileBelow(temp.root, "maps/../../file.png"))
        assertEquals("application/octet-stream", mimeType("maps/test/injected.js"))
        assertEquals("text/javascript", mimeType("assets/worker.js", engine = true))
    }

    @Test fun contentRequestsResolveCaseVariantsWithinTheMount() {
        val sky = temp.newFolder("maps", "Bespin", "textures")
            .resolve("SKY_clouds.png").apply { writeText("sky") }
        val pilot = temp.newFolder("sides", "cis", "textures")
            .resolve("CIS_pilot.png").apply { writeText("pilot") }
        val normalized = sky.resolveSibling("caf\u00e9.png").apply { writeText("accent") }
        temp.newFile(".prepare.json")
        assertEquals(sky.canonicalFile, findContentFile(temp.root, "maps/bespin/textures/sky_clouds.png"))
        assertEquals(pilot.canonicalFile, findContentFile(temp.root, "sides/cis/textures/cis_pilot.png"))
        assertEquals(sky.canonicalFile, findContentFile(temp.root, "maps/Bespin/textures/SKY_clouds.png"))
        assertEquals(normalized.canonicalFile, findContentFile(temp.root, "maps/Bespin/textures/cafe\u0301.png"))
        assertNull(findContentFile(temp.root, "maps/Bespin/textures/missing.png"))
        assertNull(findContentFile(temp.root, "maps/Bespin/textures"))
        assertNull(findContentFile(temp.root, "maps/../.prepare.json"))
        assertNull(findContentFile(temp.root, ".prepare.json"))
    }
}
