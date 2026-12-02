package com.battlefront.eternal.rust

import android.graphics.Color
import android.graphics.Typeface
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.TypedValue
import android.view.Gravity
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.Executors

class MainActivity : ComponentActivity(), SurfaceHolder.Callback {

    private lateinit var surfaceView: SurfaceView
    private lateinit var touchOverlay: TouchOverlayView
    private lateinit var statusView: TextView
    private lateinit var importButton: Button
    private lateinit var heroCard: android.widget.LinearLayout
    private lateinit var heroText: TextView

    private val uiHandler = Handler(Looper.getMainLooper())
    private val ioExecutor = Executors.newSingleThreadExecutor()
    private var initSummary = ""
    private var lastImportResult = ""
    private var importing = false
    private var tickerRunning = false

    private val openPackPicker =
        registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris: List<Uri> ->
            if (uris.isNotEmpty()) {
                startImport(uris)
            }
        }

    private val uiTicker = object : Runnable {
        override fun run() {
            if (!tickerRunning) return
            updateHudAndPoll()
            uiHandler.postDelayed(this, 120L)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        configureEdgeToEdgeWindow()

        initSummary = BfeNative.nativeInit(filesDir.absolutePath)

        val root = FrameLayout(this)

        surfaceView = SurfaceView(this)
        surfaceView.holder.addCallback(this)
        root.addView(
            surfaceView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )

        touchOverlay = TouchOverlayView(this)
        root.addView(
            touchOverlay,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )

        heroText = TextView(this).apply {
            setTextColor(Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            gravity = Gravity.CENTER
        }
        fun heroButton(title: String, color: Int, action: Int) = Button(this).apply {
            text = title
            setTextColor(Color.WHITE)
            setBackgroundColor(color)
            setOnClickListener {
                BfeNative.nativeGameplayAction(action, true)
                BfeNative.nativeGameplayAction(action, false)
                heroCard.visibility = View.GONE
            }
        }
        heroCard = android.widget.LinearLayout(this).apply {
            orientation = android.widget.LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setBackgroundColor(Color.argb(210, 10, 15, 28))
            setPadding(dp(16), dp(10), dp(16), dp(10))
            addView(heroText)
            val row = android.widget.LinearLayout(context).apply {
                orientation = android.widget.LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER
                addView(heroButton("Принять", Color.argb(230, 22, 120, 70), BfeNative.ACTION_HERO_ACCEPT))
                addView(heroButton("Отклонить", Color.argb(230, 140, 40, 40), BfeNative.ACTION_HERO_DECLINE))
            }
            addView(row)
            visibility = View.GONE
        }
        root.addView(
            heroCard,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.TOP or Gravity.CENTER_HORIZONTAL
            ).apply { setMargins(dp(14), dp(40), dp(14), dp(14)) }
        )

        statusView = TextView(this).apply {
            setTextColor(Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.MONOSPACE
            setBackgroundColor(Color.argb(145, 10, 15, 28))
            setPadding(dp(12), dp(8), dp(12), dp(8))
        }
        root.addView(
            statusView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.TOP or Gravity.START
            ).apply {
                setMargins(dp(14), dp(14), dp(14), dp(14))
            }
        )

        importButton = Button(this).apply {
            text = "Импортировать .bfepack (1–2 игры)"
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            setTextColor(Color.WHITE)
            setBackgroundColor(Color.argb(220, 29, 78, 216))
            setPadding(dp(20), dp(12), dp(20), dp(12))
            setOnClickListener {
                openPackPicker.launch(arrayOf("*/*"))
            }
        }
        root.addView(
            importButton,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL
            ).apply {
                setMargins(dp(16), dp(16), dp(16), dp(28))
            }
        )

        setContentView(root)
        immersive()

        onBackPressedDispatcher.addCallback(
            this,
            object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    if (!BfeNative.nativeBackPressed()) {
                        isEnabled = false
                        onBackPressedDispatcher.onBackPressed()
                        isEnabled = true
                    }
                }
            }
        )

        updateHudAndPoll()
    }

    private fun updateHudAndPoll() {
        val inGameplay = BfeNative.nativeIsInGameplay()
        val contentReady = BfeNative.nativeIsContentReady()
        touchOverlay.refreshGameplayState(inGameplay)
        touchOverlay.setJediMode(inGameplay && BfeNative.nativeIsJedi())
        val offer = BfeNative.nativeGetHeroOffer()
        if (offer.isEmpty()) {
            heroCard.visibility = View.GONE
        } else {
            heroText.text = "Предложено играть за героя: $offer"
            heroCard.visibility = View.VISIBLE
        }

        // Hide the landing .bfepack prompt once prepared content is loaded into ShellHost.
        importButton.visibility = if (contentReady && !importing) View.GONE else View.VISIBLE

        // Keep menus and battle overlays clean once content is loaded; show status during setup, import, or errors.
        val status = BfeNative.nativeGetStatus()
        val showStatus = !contentReady || importing || status.contains("ERR:") || lastImportResult.startsWith("ERR:")
        statusView.visibility = if (showStatus) View.VISIBLE else View.GONE
        if (showStatus) {
            val extra = if (lastImportResult.isNotEmpty()) "\n$lastImportResult" else ""
            statusView.text = "$status\n$initSummary$extra"
        }

        when (BfeNative.nativePollUiRequest()) {
            BfeNative.UI_REQ_IMPORT_PACK -> {
                if (!importing) {
                    openPackPicker.launch(arrayOf("*/*"))
                }
            }
            BfeNative.UI_REQ_QUIT -> finishAndRemoveTask()
        }
    }

    private fun startImport(uris: List<Uri>) {
        if (importing || uris.isEmpty()) return
        importing = true
        importButton.isEnabled = false
        importButton.text = "Импорт .bfepack..."
        lastImportResult = "Подготовка импорта (${uris.size})..."
        updateHudAndPoll()

        ioExecutor.execute {
            val destDir = File(filesDir, "content")
            val results = mutableListOf<String>()
            var errorResult: String? = null
            for ((index, uri) in uris.withIndex()) {
                val prefix = if (uris.size > 1) "[${index + 1}/${uris.size}] " else ""
                runOnUiThread {
                    lastImportResult = "${prefix}Копирование .bfepack..."
                    updateHudAndPoll()
                }
                val tempFile = File(cacheDir, "import_$index.bfepack")
                val result = try {
                    contentResolver.openInputStream(uri)?.use { input ->
                        FileOutputStream(tempFile).use { output ->
                            input.copyTo(output, 1024 * 1024)
                        }
                    } ?: throw IllegalStateException("Cannot open selected .bfepack URI")
                    runOnUiThread {
                        lastImportResult = "${prefix}Распаковка .bfepack..."
                        updateHudAndPoll()
                    }
                    BfeNative.nativeImportPack(tempFile.absolutePath, destDir.absolutePath)
                } catch (t: Throwable) {
                    "ERR: ${t.message ?: t.javaClass.simpleName}"
                } finally {
                    tempFile.delete()
                }
                if (result.startsWith("ERR:")) {
                    errorResult = "$prefix$result"
                    break
                }
                results.add(result)
            }
            val finalMessage = errorResult ?: results.lastOrNull().orEmpty()

            runOnUiThread {
                importing = false
                importButton.isEnabled = true
                importButton.text = "Импортировать .bfepack (1–2 игры)"
                lastImportResult = finalMessage
                updateHudAndPoll()
            }
        }
    }

    companion object {
        private var activeHolder: SurfaceHolder? = null
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        activeHolder = holder
        val rect = holder.surfaceFrame
        val w = rect.width().coerceAtLeast(1)
        val h = rect.height().coerceAtLeast(1)
        BfeNative.nativeSurfaceCreated(
            holder.surface,
            w,
            h,
            resources.displayMetrics.density
        )
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        if (activeHolder === holder) {
            BfeNative.nativeSurfaceChanged(width, height, resources.displayMetrics.density)
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        if (activeHolder === holder) {
            activeHolder = null
            BfeNative.nativeSurfaceDestroyed()
        }
    }

    override fun onResume() {
        super.onResume()
        immersive()
        BfeNative.nativeOnResume()
        tickerRunning = true
        uiHandler.removeCallbacks(uiTicker)
        uiHandler.post(uiTicker)
    }

    override fun onPause() {
        tickerRunning = false
        uiHandler.removeCallbacks(uiTicker)
        BfeNative.nativeOnPause()
        super.onPause()
    }

    override fun onDestroy() {
        ioExecutor.shutdownNow()
        super.onDestroy()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) immersive()
    }

    @Suppress("DEPRECATION")
    private fun configureEdgeToEdgeWindow() {
        window.statusBarColor = Color.TRANSPARENT
        window.navigationBarColor = Color.TRANSPARENT
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            window.isStatusBarContrastEnforced = false
            window.isNavigationBarContrastEnforced = false
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode =
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                        WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                    } else {
                        WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
                    }
            }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false)
        }
    }

    @Suppress("DEPRECATION")
    private fun immersive() {
        configureEdgeToEdgeWindow()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.insetsController?.let { controller ->
                controller.hide(
                    WindowInsets.Type.statusBars() or WindowInsets.Type.navigationBars()
                )
                controller.systemBarsBehavior =
                    WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        } else {
            window.decorView.systemUiVisibility = (
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                    or View.SYSTEM_UI_FLAG_FULLSCREEN
                    or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                    or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                    or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                    or View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                )
        }
    }

    private fun dp(value: Int): Int =
        TypedValue.applyDimension(
            TypedValue.COMPLEX_UNIT_DIP,
            value.toFloat(),
            resources.displayMetrics
        ).toInt()
}
