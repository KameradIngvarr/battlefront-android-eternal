package org.battlefronteternal.android

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.webkit.ConsoleMessage
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.concurrent.CancellationException
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

private const val DOCUMENT_REQUEST = 231
private const val LOG_TAG = "BattlefrontEternal"
private val importExecutor = Executors.newSingleThreadExecutor()

class GameActivity : Activity() {
    private lateinit var store: PackStore
    private var web: WebView? = null
    private var mounted: File? = null
    private var active: File? = null
    private var picker = false
    private var job: AtomicBoolean? = null
    private var progress: ImportProgress? = null
    private var error: String? = null
    private var resumed = false
    private var focused = false

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val version = assets.open("licenses/content-version.json").bufferedReader().use { JSONObject(it.readText()) }
        store = PackStore(File(noBackupFilesDir, "content"), version)
        active = store.active()
        picker = state?.getBoolean("picker") == true
        val current = active
        importExecutor.execute { store.recover(current) }
        WebView.setWebContentsDebuggingEnabled(BuildConfig.DEBUG)
        showGame(if (BuildConfig.DEBUG && intent.getBooleanExtra("bfeProbe", false)) "?androidProbe=1" else "")
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putBoolean("picker", picker)
        super.onSaveInstanceState(outState)
    }

    private fun showGame(query: String = "") {
        destroyWeb()
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
            recovery("Update Android System WebView or Chrome to a version that supports web messaging.")
            return
        }
        mounted = active
        val origin = LocalOrigin(applicationContext).apply { mounted = this@GameActivity.mounted }
        val view = WebView(this)
        web = view
        view.setBackgroundColor(0xff10141b.toInt())
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            javaScriptCanOpenWindowsAutomatically = false
            setSupportMultipleWindows(false)
            mixedContentMode = android.webkit.WebSettings.MIXED_CONTENT_NEVER_ALLOW
        }
        view.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) = origin.intercept(request)

            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val uri = request.url
                if (request.isForMainFrame && uri.isLocal() && (uri.path == "/" || uri.path == "/index.html")) return false
                if (request.isForMainFrame && request.hasGesture() && uri.scheme == "https" &&
                    uri.encodedAuthority == "battlefronteternal.com") {
                    try { startActivity(Intent(Intent.ACTION_VIEW, uri)) } catch (_: ActivityNotFoundException) { }
                }
                return true
            }

            override fun onPageFinished(view: WebView, url: String) {
                if (view == web) sendFocus()
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                if (view == web) {
                    destroyWeb()
                    recovery("The game renderer stopped. Open the main menu to start a new session.")
                }
                return true
            }
        }
        if (BuildConfig.DEBUG) view.webChromeClient = object : WebChromeClient() {
            override fun onConsoleMessage(message: ConsoleMessage): Boolean {
                val value = message.message()
                if (value.startsWith("BFE Android probe ")) Log.i(LOG_TAG, value.take(2000))
                return true
            }
        }

        WebViewCompat.addWebMessageListener(view, "bfeAndroid", setOf(ORIGIN)) { sender, message, source, mainFrame, reply ->
            if (sender != web || !mainFrame || !source.isLocal()) return@addWebMessageListener
            val raw = runCatching { message.data }.getOrNull() ?: return@addWebMessageListener
            if (raw.length > 128) return@addWebMessageListener
            val request = runCatching { JSONObject(raw) }.getOrNull() ?: return@addWebMessageListener
            val id = request.opt("id")
            if (request.length() != 2 || id !is Int || id <= 0) return@addWebMessageListener
            val result = when (request.opt("op")) {
                "status" -> status()
                "pick" -> {
                    pickArchive()
                    status()
                }
                "cancel" -> {
                    job?.set(true)
                    status()
                }
                "play" -> {
                    if (active != null && job == null && !picker) {
                        sender.post {
                            if (sender == web) {
                                showGame("?screen=main")
                                val pinned = mounted
                                importExecutor.execute { store.recover(pinned) }
                            }
                        }
                    }
                    status()
                }
                else -> return@addWebMessageListener
            }
            reply.postMessage(result.put("id", id).toString())
        }
        setContentView(view)
        immersive()
        view.loadUrl("$ORIGIN/$query")
    }

    private fun status() = JSONObject().apply {
        put("ready", active != null)
        put("mounted", active != null && mounted == active)
        put("version", if (active != null) 1 else JSONObject.NULL)
        put("busy", job != null || picker)
        put("copying", job != null)
        put("phase", progress?.phase ?: if (picker) "Waiting for a document" else "")
        put("done", progress?.done ?: 0L)
        put("total", progress?.total ?: JSONObject.NULL)
        put("free", progress?.free ?: noBackupFilesDir.usableSpace)
        put("error", error ?: "")
        if (BuildConfig.DEBUG) put("webView", WebView.getCurrentWebViewPackage()?.versionName ?: "")
    }

    private fun pickArchive() {
        if (job != null || picker) return
        error = null
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        try {
            picker = true
            startActivityForResult(intent, DOCUMENT_REQUEST)
        } catch (_: ActivityNotFoundException) {
            picker = false
            error = "No document picker is available on this device."
        }
    }

    @Deprecated("Activity result from the system document picker")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != DOCUMENT_REQUEST) return
        picker = false
        if (resultCode != RESULT_OK) return
        val uri = data?.data
        if (uri?.scheme != "content") {
            error = "The document picker did not return a readable content URI."
            return
        }
        val cancel = AtomicBoolean()
        job = cancel
        error = null
        progress = ImportProgress("Opening the export", 0, null, noBackupFilesDir.usableSpace)
        importExecutor.execute {
            var imported: File? = null
            var failure: String? = null
            var lastUpdate = 0L
            var lastPhase = ""
            try {
                val size = runCatching {
                    contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.SIZE), null, null, null)?.use { cursor ->
                        if (cursor.moveToFirst() && !cursor.isNull(0)) cursor.getLong(0) else null
                    }
                }.getOrNull()
                imported = store.importPack(size, {
                    contentResolver.openInputStream(uri) ?: throw PackError("The document provider could not open this export.")
                }, cancel::get) { update ->
                    val now = android.os.SystemClock.elapsedRealtime()
                    if (now - lastUpdate >= 200 || lastPhase != update.phase) {
                        lastUpdate = now
                        lastPhase = update.phase
                        runOnUiThread { if (job == cancel) progress = update }
                    }
                }
            } catch (_: CancellationException) {
                failure = "Import cancelled. You can select another export."
            } catch (e: PackError) {
                failure = e.message
            } catch (_: SecurityException) {
                failure = "The document provider denied access. Select the file again from local storage."
            } catch (_: JSONException) {
                failure = "The export metadata is invalid. Export the pack again on desktop."
            } catch (_: IOException) {
                failure = "Could not read or store the export. Check free space and try a local copy."
            } catch (_: RuntimeException) {
                failure = "The document provider or archive failed. Try a new local export."
            } finally {
                runOnUiThread {
                    if (job == cancel && !isDestroyed) {
                        active = imported ?: active
                        job = null
                        progress = null
                        error = failure
                    }
                }
            }
        }
    }

    private fun recovery(message: String) {
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(48, 48, 48, 48)
            addView(TextView(context).apply { text = message; textSize = 20f })
            addView(Button(context).apply {
                text = "Open Battlefront Eternal"
                setOnClickListener { showGame("?screen=main") }
            })
        }
        setContentView(panel)
        immersive()
    }

    @Suppress("DEPRECATION")
    private fun immersive() {
        if (Build.VERSION.SDK_INT >= 30) {
            window.insetsController?.apply {
                hide(WindowInsets.Type.systemBars())
                systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        } else {
            window.decorView.systemUiVisibility = 5894
        }
    }

    private fun sendFocus() {
        val suspended = !resumed || !focused
        web?.evaluateJavascript(
            "window.__bfeAndroidSuspended = $suspended; window.dispatchEvent(new Event('bfe-android-focus'))", null,
        )
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        web?.onResume()
        immersive()
        sendFocus()
    }

    override fun onPause() {
        resumed = false
        sendFocus()
        web?.onPause()
        super.onPause()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        focused = hasFocus
        if (hasFocus) immersive()
        sendFocus()
    }

    @Deprecated("Android Back is dispatched to the current game screen")
    override fun onBackPressed() {
        if (job != null) {
            job?.set(true)
            return
        }
        val view = web ?: return finish()
        view.evaluateJavascript("window.dispatchEvent(new Event('bfe-android-back', { cancelable: true }))") {
            if (it != "false" && view == web) finish()
        }
    }

    private fun destroyWeb() {
        val view = web ?: return
        web = null
        (view.parent as? ViewGroup)?.removeView(view)
        view.destroy()
    }

    override fun onDestroy() {
        job?.set(true)
        destroyWeb()
        super.onDestroy()
    }
}
