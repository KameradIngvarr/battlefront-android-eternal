package org.battlefronteternal.android

import android.content.Context
import android.net.Uri
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import androidx.webkit.WebViewAssetLoader
import java.io.ByteArrayInputStream
import java.io.File
import java.io.InputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

internal const val HOST = "appassets.androidplatform.net"
internal const val ORIGIN = "https://$HOST"
internal fun Uri.isLocal() = scheme == "https" && encodedAuthority == HOST

// Basis uses new Function in its Emscripten worker, in addition to WASM.
private const val CSP = "default-src 'none'; script-src 'self' 'unsafe-eval' 'wasm-unsafe-eval'; " +
    "style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; " +
    "media-src 'self' blob:; worker-src 'self' blob:; connect-src 'self' data: blob:; " +
    "base-uri 'none'; frame-ancestors 'none'; form-action 'none'"

internal class LocalOrigin(context: Context) {
    @Volatile var mounted: File? = null

    private val assets = WebViewAssetLoader.Builder().setDomain(HOST).addPathHandler("/") { path ->
        val name = if (path.isEmpty()) "index.html" else path
        if (!safeName(name) || name != "index.html" && !name.startsWith("assets/") && !name.startsWith("licenses/")) {
            return@addPathHandler null
        }
        try {
            val stream = context.assets.open(name)
            response(200, "OK", mimeType(name, engine = true), stream, mapOf("Content-Length" to stream.available().toString()))
        } catch (_: java.io.IOException) {
            null
        }
    }.build()

    fun intercept(request: WebResourceRequest): WebResourceResponse {
        val url = request.url
        if (!url.isLocal()) return response(403, "Forbidden")
        val name = decodePath(url.encodedPath ?: "/") ?: return response(400, "Bad Request")
        val head = request.method == "HEAD"
        if (!head && request.method != "GET") return response(405, "Method Not Allowed", extra = mapOf("Allow" to "GET, HEAD"))
        val range = request.requestHeaders.entries.firstOrNull { it.key.equals("Range", true) }?.value
        if (name.substringBefore('/') in contentRoots) {
            val root = mounted ?: return response(404, "Not Found")
            val file = runCatching { findContentFile(root, name) }.getOrNull() ?: return response(404, "Not Found")
            return try {
                ranged(file.length(), mimeType(name), head, range) { start, length -> FileSlice(file, start, length) }
            } catch (_: java.io.IOException) {
                response(404, "Not Found")
            }
        }
        if (BuildConfig.DEBUG && name == "__bfe_probe/tone.wav") {
            return ranged(testTone.size.toLong(), "audio/wav", head, range) { start, length ->
                ByteArrayInputStream(testTone, start.toInt(), length.toInt())
            }
        }
        // Give the asset loader exactly one decode of the validated path.
        val assetUrl = Uri.Builder().scheme("https").authority(HOST).path("/$name").build()
        val asset = assets.shouldInterceptRequest(assetUrl) ?: return response(404, "Not Found")
        if (head) {
            asset.data.close()
            val size = asset.responseHeaders?.get("Content-Length")?.toLongOrNull() ?: 0
            asset.data = InterceptedRangeBody(emptyBody(), size, 0)
        }
        return asset
    }

    private fun ranged(
        size: Long, mime: String, head: Boolean, header: String?, open: (Long, Long) -> InputStream,
    ): WebResourceResponse {
        val headers = mutableMapOf("Accept-Ranges" to "bytes")
        val range = header?.let { byteRange(it, size) }
        if (header != null && range == null) {
            headers["Content-Range"] = "bytes */$size"
            // A WebView seek on an error response still must complete so
            // Chromium can deliver the 416 headers to fetch/media clients.
            return response(416, "Range Not Satisfiable", mime,
                InterceptedRangeBody(emptyBody(), 0, Long.MAX_VALUE), headers)
        }
        val length = range?.length ?: size
        val body = if (head || length == 0L) emptyBody() else open(range?.start ?: 0L, length)
        headers["Content-Length"] = length.toString()
        if (range == null) {
            val data = if (head) InterceptedRangeBody(body, size, 0) else body
            return response(200, "OK", mime, data, headers)
        }
        headers["Content-Range"] = "bytes " + range.start + "-" + range.end + "/$size"
        return response(206, "Partial Content", mime, InterceptedRangeBody(body, size, range.start), headers)
    }

    private fun response(
        status: Int, reason: String, mime: String = "text/plain", body: InputStream = emptyBody(),
        extra: Map<String, String> = emptyMap(),
    ) = WebResourceResponse(mime, if (mime.startsWith("text/") || mime == "application/json") "UTF-8" else null,
        status, reason, mapOf(
            "Content-Security-Policy" to CSP,
            "X-Content-Type-Options" to "nosniff",
            "Cache-Control" to "no-store",
            "Content-Length" to "0",
        ) + extra, body)

    private fun emptyBody() = ByteArrayInputStream(ByteArray(0))

    // One second of PCM silence for debug fetch and media seeks.
    private val testTone by lazy {
        val size = 16000
        ByteBuffer.allocate(44 + size).order(ByteOrder.LITTLE_ENDIAN).apply {
            put("RIFF".toByteArray())
            putInt(36 + size)
            put("WAVEfmt ".toByteArray())
            putInt(16)
            putShort(1)
            putShort(1)
            putInt(8000)
            putInt(16000)
            putShort(2)
            putShort(16)
            put("data".toByteArray())
            putInt(size)
        }.array().also {
            it[it.size - 4] = 1
            it[it.size - 2] = 2
        }
    }
}
