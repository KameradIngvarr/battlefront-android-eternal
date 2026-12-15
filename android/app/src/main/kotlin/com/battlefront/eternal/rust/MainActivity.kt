package com.battlefront.eternal.rust

import android.app.AlertDialog
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.hardware.input.InputManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.OpenableColumns
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import java.io.File
import java.io.FileOutputStream
import java.time.Instant
import java.util.concurrent.Executors

class MainActivity : ComponentActivity(), SurfaceHolder.Callback {

    private lateinit var surfaceView: SurfaceView
    private lateinit var touchOverlay: TouchOverlayView
    private lateinit var root: FrameLayout
    private val touchLayouts by lazy { TouchLayouts(this) }
    private var savedTouchLayouts: Map<TouchSeat, Map<String, TouchPlacement>> = emptyMap()
    private var touchEditor: TouchLayoutEditor? = null
    private val inputPreferences by lazy { getSharedPreferences("android_input", MODE_PRIVATE) }
    private var explicitExit = false
    private lateinit var statusView: TextView
    private lateinit var importButton: Button
    private lateinit var importLogButton: Button
    private lateinit var heroCard: android.widget.LinearLayout
    private lateinit var heroText: TextView
    private lateinit var heroTimerView: TextView

    private val uiHandler = Handler(Looper.getMainLooper())
    private val ioExecutor = Executors.newSingleThreadExecutor()
    private var activeHolder: SurfaceHolder? = null
    private var initSummary = ""
    private var lastImportResult = ""
    private var importing = false
    private var importLogAvailable = false
    private var importLogNeedsAttention = false
    private var tickerRunning = false
    private var heroDismissedUntilMs = 0L

    private val openPackPicker =
        registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris: List<Uri> ->
            if (uris.isNotEmpty()) {
                startImport(uris)
            }
        }

    private val importLogFile: File get() = File(filesDir, "import.log")

    private val saveImportLog =
        registerForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri: Uri? ->
            if (uri != null) {
                ioExecutor.execute {
                    val saved = runCatching {
                        val output = contentResolver.openOutputStream(uri, "wt")
                            ?: error("Cannot open the selected log destination")
                        output.use { destination -> importLogFile.inputStream().use { it.copyTo(destination) } }
                    }.isSuccess
                    runOnUiThread {
                        Toast.makeText(this, if (saved) "Import log saved" else "Could not save import log", Toast.LENGTH_SHORT).show()
                    }
                }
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
        BfeNative.nativeSetTouchAimAssist(inputPreferences.getBoolean("touch_aim_assist", false))
        importLogAvailable = importLogFile.isFile
        importLogNeedsAttention = importLogAvailable && runCatching {
            importLogFile.useLines { it.lastOrNull()?.endsWith(" Import finished") != true }
        }.getOrDefault(false)

        root = FrameLayout(this)
        reloadTouchLayouts()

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
            setTextColor(Color.argb(0xFF, 0xFF, 0xF2, 0xD8))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12.5f)
            typeface = Typeface.DEFAULT_BOLD
            setSingleLine(true)
            ellipsize = TextUtils.TruncateAt.END
            maxWidth = dp(240)
        }
        heroTimerView = TextView(this).apply {
            setTextColor(Color.argb(0xFF, 0xE7, 0xC9, 0x8E))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11.5f)
            typeface = Typeface.DEFAULT_BOLD
            setPadding(dp(7), dp(2), dp(7), dp(2))
            background = GradientDrawable().apply {
                shape = GradientDrawable.RECTANGLE
                cornerRadius = dp(6).toFloat()
                setColor(Color.argb(0x88, 0x27, 0x33, 0x42))
                setStroke(dp(1), Color.argb(0x70, 0xE7, 0xC9, 0x8E))
            }
        }
        fun heroButton(title: String, fillColor: Int, strokeColor: Int, action: Int) = Button(this).apply {
            text = title
            isAllCaps = true
            setTextColor(Color.argb(0xFF, 0xFF, 0xF2, 0xD8))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
            typeface = Typeface.DEFAULT_BOLD
            minHeight = 0
            minimumHeight = 0
            minWidth = 0
            minimumWidth = 0
            setPadding(dp(11), 0, dp(11), 0)
            background = GradientDrawable().apply {
                shape = GradientDrawable.RECTANGLE
                cornerRadius = dp(7).toFloat()
                setColor(fillColor)
                setStroke(dp(1), strokeColor)
            }
            setOnClickListener {
                heroDismissedUntilMs = SystemClock.uptimeMillis() + 600L
                BfeNative.nativeGameplayAction(action, true)
                BfeNative.nativeGameplayAction(action, false)
                heroCard.visibility = View.GONE
            }
        }
        heroCard = android.widget.LinearLayout(this).apply {
            orientation = android.widget.LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = GradientDrawable().apply {
                shape = GradientDrawable.RECTANGLE
                cornerRadius = dp(10).toFloat()
                setColor(Color.argb(0xD9, 0x15, 0x1B, 0x24))
                setStroke(dp(1), Color.argb(0xA8, 0xE7, 0xC9, 0x8E))
            }
            setPadding(dp(10), dp(5), dp(10), dp(5))
            addView(heroText)
            addView(
                heroTimerView,
                android.widget.LinearLayout.LayoutParams(
                    android.widget.LinearLayout.LayoutParams.WRAP_CONTENT,
                    android.widget.LinearLayout.LayoutParams.WRAP_CONTENT
                ).apply { setMargins(dp(8), 0, dp(10), 0) }
            )
            addView(
                heroButton(
                    "ACCEPT",
                    Color.argb(0xE6, 0x1E, 0x7E, 0x4A),
                    Color.argb(0xC0, 0x7E, 0xE7, 0xAA),
                    BfeNative.ACTION_HERO_ACCEPT
                ),
                android.widget.LinearLayout.LayoutParams(
                    android.widget.LinearLayout.LayoutParams.WRAP_CONTENT,
                    dp(30)
                ).apply { setMargins(0, 0, dp(6), 0) }
            )
            addView(
                heroButton(
                    "DECLINE",
                    Color.argb(0xE6, 0x8C, 0x2D, 0x2D),
                    Color.argb(0xC0, 0xF5, 0x9C, 0x9C),
                    BfeNative.ACTION_HERO_DECLINE
                ),
                android.widget.LinearLayout.LayoutParams(
                    android.widget.LinearLayout.LayoutParams.WRAP_CONTENT,
                    dp(30)
                )
            )
            visibility = View.GONE
        }
        root.addView(
            heroCard,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.TOP or Gravity.CENTER_HORIZONTAL
            ).apply { setMargins(dp(12), dp(8), dp(12), 0) }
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
            text = "Import .bfepack (1–2 games)"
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

        importLogButton = Button(this).apply {
            text = "Save import log"
            setOnClickListener { saveImportLog.launch("battlefront-import.log") }
        }
        root.addView(
            importLogButton,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM or Gravity.END
            ).apply { setMargins(dp(16), dp(16), dp(28), dp(28)) }
        )

        setContentView(root)
        immersive()

        onBackPressedDispatcher.addCallback(
            this,
            object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    if (touchEditor != null) {
                        closeTouchEditor(saved = false)
                        return
                    }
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

    private fun reloadTouchLayouts() {
        savedTouchLayouts = TouchSeat.entries.associateWith(touchLayouts::load)
    }

    private fun showTouchEditor(seat: TouchSeat) {
        if (touchEditor != null || touchOverlay.width <= 0 || touchOverlay.height <= 0) return
        controllerInput.reset()
        val editor = TouchLayoutEditor(
            this, touchLayouts, seat, touchOverlay.width, touchOverlay.height, ::closeTouchEditor,
        )
        touchEditor = editor
        root.addView(editor, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT,
        ))
    }

    private fun closeTouchEditor(saved: Boolean) {
        touchEditor?.let(root::removeView)
        touchEditor = null
        if (saved) reloadTouchLayouts()
        immersive()
    }

    private fun positionHeroCard() {
        val placement = touchOverlay.heroPlacement()
        if (placement == null) {
            heroCard.scaleX = 1f
            heroCard.scaleY = 1f
            heroCard.translationX = 0f
            heroCard.translationY = 0f
            return
        }
        if (heroCard.width <= 0 || heroCard.height <= 0 || root.width <= 0 || root.height <= 0) return
        val bounds = TouchOverlayView.placedBounds(
            placement, heroCard.width / 2f, heroCard.height / 2f, root.width.toFloat(), root.height.toFloat(),
        )
        val scale = minOf(bounds.width() / heroCard.width, bounds.height() / heroCard.height)
        heroCard.scaleX = scale
        heroCard.scaleY = scale
        heroCard.translationX = bounds.centerX() - (heroCard.left + heroCard.width / 2f)
        heroCard.translationY = bounds.centerY() - (heroCard.top + heroCard.height / 2f)
    }

    private fun updateHudAndPoll() {
        val inGameplay = BfeNative.nativeIsInGameplay()
        val seat = TouchSeat.entries.getOrElse(BfeNative.nativeTouchContext()) { TouchSeat.INFANTRY }
        val contentReady = BfeNative.nativeIsContentReady()
        val controllerConnected = controllerInput.isConnected()
        touchOverlay.setControllerConnected(controllerConnected)
        touchOverlay.refreshGameplayState(inGameplay)
        touchOverlay.applyLayout(seat, savedTouchLayouts.getValue(seat))
        touchOverlay.setSprintActive(inGameplay && BfeNative.nativeIsTouchSprinting())
        val rawOffer = if (inGameplay) BfeNative.nativeGetHeroOffer() else ""
        val nowMs = SystemClock.uptimeMillis()
        if (controllerConnected || rawOffer.isEmpty() || nowMs < heroDismissedUntilMs) {
            heroCard.visibility = View.GONE
        } else {
            val sep = rawOffer.lastIndexOf('|')
            val heroName = if (sep > 0) rawOffer.substring(0, sep) else rawOffer
            val secs = if (sep > 0) rawOffer.substring(sep + 1) else ""
            heroText.text = "HERO: $heroName"
            heroTimerView.visibility = if (secs.isNotEmpty()) View.VISIBLE else View.GONE
            if (secs.isNotEmpty()) {
                heroTimerView.text = "${secs}s"
            }
            heroCard.visibility = View.VISIBLE
            positionHeroCard()
        }

        // Hide the landing .bfepack prompt once prepared content is loaded into ShellHost.
        importButton.visibility = if (contentReady && !importing) View.GONE else View.VISIBLE

        // Keep menus and battle overlays clean once content is loaded; show status during setup, import, or errors.
        val status = BfeNative.nativeGetStatus()
        val showStatus = !contentReady || importing || status.contains("ERR:") || lastImportResult.startsWith("ERR:")
        val showImportLog = importLogAvailable && !importing && !inGameplay && (showStatus || importLogNeedsAttention)
        importLogButton.visibility = if (showImportLog) View.VISIBLE else View.GONE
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
            BfeNative.UI_REQ_QUIT -> {
                explicitExit = true
                finishAndRemoveTask()
            }
            BfeNative.UI_REQ_TOUCH_LAYOUT -> showTouchEditor(seat)
            BfeNative.UI_REQ_TOUCH_AIM -> showTouchAimSettings()
        }
    }

    private fun showTouchAimSettings() {
        val checked = if (inputPreferences.getBoolean("touch_aim_assist", false)) 1 else 0
        AlertDialog.Builder(this)
            .setTitle("Touch aim assist · Instant Action")
            .setSingleChoiceItems(arrayOf("Off", "On"), checked) { dialog, selected ->
                val enabled = selected == 1
                inputPreferences.edit().putBoolean("touch_aim_assist", enabled).apply()
                BfeNative.nativeSetTouchAimAssist(enabled)
                dialog.dismiss()
            }
            .setNegativeButton("Cancel", null)
            .setOnDismissListener { immersive() }
            .show()
    }
    private fun startImport(uris: List<Uri>) {
        if (importing || uris.isEmpty()) return
        importing = true
        importButton.isEnabled = false
        importButton.text = "Importing .bfepack..."
        lastImportResult = "Preparing import (${uris.size})..."
        updateHudAndPoll()

        ioExecutor.execute {
            val destDir = File(filesDir, "content")
            val importLog = importLogFile
            runCatching {
                importLog.writeText("${Instant.now()} Import started (${uris.size} file(s)), Android API ${Build.VERSION.SDK_INT}\n")
            }
            fun logImport(text: String) {
                runCatching { importLog.appendText("${Instant.now()} $text\n") }
            }
            val results = mutableListOf<String>()
            var errorResult: String? = null
            for ((index, uri) in uris.withIndex()) {
                val prefix = if (uris.size > 1) "[${index + 1}/${uris.size}] " else ""
                val sourceName = runCatching {
                    contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                        if (it.moveToFirst()) it.getString(0) else null
                    }
                }.getOrNull()?.replace(Regex("[\\r\\n]"), " ") ?: "(name unavailable)"
                logImport("${prefix}Copying $sourceName")
                runOnUiThread {
                    lastImportResult = "${prefix}Copying .bfepack..."
                    updateHudAndPoll()
                }
                val tempFile = File(cacheDir, "import_$index.bfepack")
                val result = try {
                    contentResolver.openInputStream(uri)?.use { input ->
                        FileOutputStream(tempFile).use { output ->
                            input.copyTo(output, 1024 * 1024)
                        }
                    } ?: throw IllegalStateException("Cannot open selected .bfepack URI")
                    logImport("${prefix}Copied ${tempFile.length()} bytes. Starting verification and extraction.")
                    runOnUiThread {
                        lastImportResult = "${prefix}Extracting .bfepack..."
                        updateHudAndPoll()
                    }
                    BfeNative.nativeImportPack(tempFile.absolutePath, destDir.absolutePath)
                } catch (t: Throwable) {
                    logImport("${prefix}${t.javaClass.simpleName}: ${t.message.orEmpty()}")
                    "ERR: ${t.message ?: t.javaClass.simpleName}"
                } finally {
                    tempFile.delete()
                }
                logImport("$prefix$result")
                if (result.startsWith("ERR:")) {
                    errorResult = "$prefix$result"
                    break
                }
                results.add(result)
            }
            val finalMessage = errorResult ?: results.lastOrNull().orEmpty()
            logImport(if (errorResult == null) "Import finished" else "Import failed")

            runOnUiThread {
                importing = false
                importLogAvailable = importLog.isFile
                importLogNeedsAttention = errorResult != null
                importButton.isEnabled = true
                importButton.text = "Import .bfepack (1–2 games)"
                lastImportResult = finalMessage
                updateHudAndPoll()
            }
        }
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
            controllerInput.reset()
            BfeNative.nativeSurfaceDestroyed()
        }
    }

    private val controllerInput by lazy {
        ControllerInput(requireNotNull(getSystemService(InputManager::class.java)), uiHandler)
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean =
        (touchEditor == null && hasWindowFocus() && BfeNative.nativeIsContentReady() && controllerInput.key(event)) ||
            super.dispatchKeyEvent(event)

    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean =
        (touchEditor == null && hasWindowFocus() && BfeNative.nativeIsContentReady() && controllerInput.motion(event)) ||
            super.dispatchGenericMotionEvent(event)

    override fun onResume() {
        super.onResume()
        immersive()
        BfeNative.nativeOnResume()
        controllerInput.resume()
        tickerRunning = true
        uiHandler.removeCallbacks(uiTicker)
        uiHandler.post(uiTicker)
    }

    override fun onPause() {
        controllerInput.pause()
        tickerRunning = false
        uiHandler.removeCallbacks(uiTicker)
        BfeNative.nativeOnPause()
        super.onPause()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        immersive()
    }

    override fun onDestroy() {
        tickerRunning = false
        uiHandler.removeCallbacks(uiTicker)
        if (isFinishing) {
            BfeNative.nativeOnPause()
        }
        ioExecutor.shutdownNow()
        super.onDestroy()
        if (explicitExit) android.os.Process.killProcess(android.os.Process.myPid())
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) immersive() else controllerInput.reset()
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
