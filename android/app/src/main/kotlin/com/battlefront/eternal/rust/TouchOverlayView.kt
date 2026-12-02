package com.battlefront.eternal.rust

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.view.MotionEvent
import android.view.View
import kotlin.math.hypot

/**
 * Multi-touch gameplay HUD overlay modeled after the JS Android touch interface (`touch.css`/`touch.js`),
 * and transparent UI pointer forwarder (`BfeNative.nativeTouchUi`) in menus and battle overlays.
 */
class TouchOverlayView(context: Context) : View(context) {

    private enum class Shape { ROUND_RECT, CIRCLE }

    private data class HudButton(
        var actionCode: Int,
        var label: String,
        val shape: Shape,
        val isFire: Boolean = false,
        val isFloatingAimFire: Boolean = false,
        var anchorCx: Float = 0f,
        var anchorCy: Float = 0f,
        var drawCx: Float = 0f,
        var drawCy: Float = 0f,
        var halfW: Float = 0f,
        var halfH: Float = 0f,
        var cornerR: Float = 0f,
        var activePointerId: Int = -1
    ) {
        fun hitTest(x: Float, y: Float, slop: Float): Boolean = when (shape) {
            Shape.CIRCLE -> hypot((x - anchorCx).toDouble(), (y - anchorCy).toDouble()) <= halfW * 1.2 + slop
            Shape.ROUND_RECT ->
                x >= anchorCx - halfW - slop &&
                    x <= anchorCx + halfW + slop &&
                    y >= anchorCy - halfH - slop &&
                    y <= anchorCy + halfH + slop
        }
    }

    private val density = resources.displayMetrics.density.coerceAtLeast(1f)
    private var inGameplay = false

    // Left virtual movement thumbstick
    private var stickCenterX = 0f
    private var stickCenterY = 0f
    private var stickRadius = 0f
    private var stickKnobX = 0f
    private var stickKnobY = 0f
    private var stickPointerId = -1

    // Right look surface & floating drag-to-aim fire
    private var lookPointerId = -1
    private var lastLookX = 0f
    private var lastLookY = 0f
    private var lookMinX = 0f
    private var lookMinY = 0f

    private var fireAimStartX = 0f
    private var fireAimStartY = 0f
    private var lastFireX = 0f
    private var lastFireY = 0f

    // Track UI pointer when outside active gameplay
    private var uiPointerId = -1

    private val scratchRect = RectF()

    private val buttons = listOf(
        // Bottom-left 2x2 utilities beside MOVE stick
        HudButton(BfeNative.ACTION_PRONE, "PRONE", Shape.ROUND_RECT),
        HudButton(BfeNative.ACTION_NEXT_WEAPON, "WEP", Shape.ROUND_RECT),
        HudButton(BfeNative.ACTION_NEXT_SECONDARY, "2ND", Shape.ROUND_RECT),
        HudButton(BfeNative.ACTION_PERSPECTIVE, "VIEW", Shape.ROUND_RECT),
        // Bottom-right 3x2 combat actions (row 1: USE ZOOM ALT, row 2: CROUCH RELOAD JUMP)
        HudButton(BfeNative.ACTION_USE, "USE", Shape.ROUND_RECT),
        HudButton(BfeNative.ACTION_ZOOM, "ZOOM", Shape.ROUND_RECT),
        HudButton(BfeNative.ACTION_FIRE_SECONDARY, "ALT", Shape.ROUND_RECT),
        HudButton(BfeNative.ACTION_CROUCH, "CROUCH", Shape.ROUND_RECT),
        HudButton(BfeNative.ACTION_RELOAD, "RELOAD", Shape.ROUND_RECT),
        HudButton(BfeNative.ACTION_JUMP, "JUMP", Shape.ROUND_RECT),
        // Floating drag-to-aim FIRE & fixed FIRE
        HudButton(
            BfeNative.ACTION_FIRE_PRIMARY,
            "FIRE",
            Shape.CIRCLE,
            isFire = true,
            isFloatingAimFire = true
        ),
        HudButton(BfeNative.ACTION_FIRE_PRIMARY, "FIRE", Shape.CIRCLE, isFire = true),
        // Top pause button (`II`)
        HudButton(BfeNative.ACTION_PAUSE, "II", Shape.CIRCLE)
    )

    // JS Android palette (`touch.css`):
    // text #fff2d8, button #151b24a8 / #e7c98e9c, move #151b2466 / #e7c98e99 / knob #273342b8,
    // fire #4c3025c7 / #ffc785dc, active #8d6036.
    private val moveRingFillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(0x66, 0x15, 0x1b, 0x24)
        style = Paint.Style.FILL
    }
    private val moveRingStrokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(0x99, 0xe7, 0xc9, 0x8e)
        style = Paint.Style.STROKE
        strokeWidth = 2f * density
    }
    private val moveKnobFillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(0xb8, 0x27, 0x33, 0x42)
        style = Paint.Style.FILL
    }
    private val moveKnobStrokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(0x9c, 0xe7, 0xc9, 0x8e)
        style = Paint.Style.STROKE
        strokeWidth = 1.5f * density
    }
    private val btnFillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(0xa8, 0x15, 0x1b, 0x24)
        style = Paint.Style.FILL
    }
    private val btnStrokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(0x9c, 0xe7, 0xc9, 0x8e)
        style = Paint.Style.STROKE
        strokeWidth = 1.5f * density
    }
    private val fireFillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(0xc7, 0x4c, 0x30, 0x25)
        style = Paint.Style.FILL
    }
    private val fireStrokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(0xdc, 0xff, 0xc7, 0x85)
        style = Paint.Style.STROKE
        strokeWidth = 1.8f * density
    }
    private val activeFillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(0xd8, 0x8d, 0x60, 0x36)
        style = Paint.Style.FILL
    }
    private val labelPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(0xff, 0xff, 0xf2, 0xd8)
        textAlign = Paint.Align.CENTER
        textSize = 11f * density
        isFakeBoldText = true
    }

    private val zoomButton get() = buttons[5]
    private var inJedi = false

    /** A lightsaber hero has no scope: its ZOOM slot becomes the BLOCK hold. */
    fun setJediMode(jedi: Boolean) {
        if (jedi == inJedi) return
        val b = zoomButton
        if (b.activePointerId != -1) {
            BfeNative.nativeGameplayAction(b.actionCode, false)
            b.activePointerId = -1
        }
        inJedi = jedi
        b.actionCode = if (jedi) BfeNative.ACTION_BLOCK else BfeNative.ACTION_ZOOM
        b.label = if (jedi) "BLOCK" else "ZOOM"
        invalidate()
    }

    fun refreshGameplayState(active: Boolean) {
        if (inGameplay != active) {
            inGameplay = active
            if (!active) {
                resetGameplayControls()
            } else {
                uiPointerId = -1
            }
            invalidate()
        }
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        if (w <= 0 || h <= 0) return

        val fw = w.toFloat()
        val fh = h.toFloat()
        val dp = density

        val leftMargin = (8f * dp).coerceAtLeast(fw * 0.015f)
        val rightMargin = (20f * dp).coerceAtLeast(fw * 0.025f)
        val bottomMargin = (18f * dp).coerceAtLeast(fh * 0.025f)
        val gap = 5f * dp

        val row = (fh * 0.12f).coerceIn(44f * dp, 54f * dp)
        val key = (fw * 0.07f).coerceIn(44f * dp, 57f * dp)
        val baseBottom = fh - (bottomMargin + 14f * dp)

        // Left MOVE stick (`diameter = 2 * row + gap`)
        val stickDiameter = 2f * row + gap
        stickRadius = stickDiameter * 0.5f
        stickCenterX = leftMargin + stickRadius
        stickCenterY = baseBottom - stickRadius
        if (stickPointerId == -1) {
            stickKnobX = stickCenterX
            stickKnobY = stickCenterY
        }

        // Right look zone (`x >= 43%`, `y >= max(54dp, 8vh)`)
        lookMinX = fw * 0.43f
        lookMinY = (54f * dp).coerceAtLeast(fh * 0.08f)

        val utilCorner = 10f * dp
        val utilHalfW = row * 0.5f
        val utilHalfH = row * 0.5f
        val utilLeft = leftMargin + stickDiameter + gap * 2f

        fun placeGridBtn(
            label: String,
            cx: Float,
            cy: Float,
            hw: Float,
            hh: Float,
            corner: Float
        ) {
            buttons.firstOrNull { it.label == label }?.let {
                it.anchorCx = cx
                it.anchorCy = cy
                it.drawCx = cx
                it.drawCy = cy
                it.halfW = hw
                it.halfH = hh
                it.cornerR = corner
            }
        }

        val row1Cy = baseBottom - row * 1.5f - gap
        val row2Cy = baseBottom - row * 0.5f

        // Bottom-left 2x2 utilities: [PRONE, WEP] / [2ND, VIEW]
        placeGridBtn("PRONE", utilLeft + utilHalfW, row1Cy, utilHalfW, utilHalfH, utilCorner)
        placeGridBtn("WEP", utilLeft + row + gap + utilHalfW, row1Cy, utilHalfW, utilHalfH, utilCorner)
        placeGridBtn("2ND", utilLeft + utilHalfW, row2Cy, utilHalfW, utilHalfH, utilCorner)
        placeGridBtn("VIEW", utilLeft + row + gap + utilHalfW, row2Cy, utilHalfW, utilHalfH, utilCorner)

        // Bottom-right 3x2 combat actions: [USE, ZOOM, ALT] / [CROUCH, RELOAD, JUMP]
        val actionHalfW = key * 0.5f
        val actionHalfH = row * 0.5f
        val gridRight = fw - rightMargin
        val col2Cx = gridRight - actionHalfW
        val col1Cx = col2Cx - key - gap
        val col0Cx = col1Cx - key - gap

        placeGridBtn("USE", col0Cx, row1Cy, actionHalfW, actionHalfH, utilCorner)
        placeGridBtn(zoomButton.label, col1Cx, row1Cy, actionHalfW, actionHalfH, utilCorner)
        placeGridBtn("ALT", col2Cx, row1Cy, actionHalfW, actionHalfH, utilCorner)
        placeGridBtn("CROUCH", col0Cx, row2Cy, actionHalfW, actionHalfH, utilCorner)
        placeGridBtn("RELOAD", col1Cx, row2Cy, actionHalfW, actionHalfH, utilCorner)
        placeGridBtn("JUMP", col2Cx, row2Cy, actionHalfW, actionHalfH, utilCorner)

        // Floating drag-to-aim FIRE at `(66%, 47%)`
        val floatFireR = (fw * 0.055f).coerceIn(29f * dp, 35f * dp)
        buttons.firstOrNull { it.isFloatingAimFire }?.let {
            it.anchorCx = fw * 0.66f
            it.anchorCy = fh * 0.47f
            if (it.activePointerId == -1) {
                it.drawCx = it.anchorCx
                it.drawCy = it.anchorCy
            }
            it.halfW = floatFireR
            it.halfH = floatFireR
            it.cornerR = floatFireR
        }

        // Fixed FIRE at `(right, 34%)`, staying clear of the 3x2 action grid
        val fixedFireR = (key * 0.5f).coerceAtLeast(22f * dp)
        val maxFixedFireCy = (baseBottom - row * 2f - gap) - fixedFireR - 12f * dp
        val fixedFireCy = (fh * 0.34f).coerceAtMost(maxFixedFireCy)
        buttons.firstOrNull { it.isFire && !it.isFloatingAimFire }?.let {
            it.anchorCx = fw - rightMargin - fixedFireR
            it.anchorCy = fixedFireCy
            it.drawCx = it.anchorCx
            it.drawCy = it.anchorCy
            it.halfW = fixedFireR
            it.halfH = fixedFireR
            it.cornerR = fixedFireR
        }

        // Top Pause button `II` at `(72%, 8dp)`
        val pauseR = 22f * dp
        placeGridBtn("II", fw * 0.72f, 8f * dp + pauseR, pauseR, pauseR, pauseR)
    }

    override fun onDraw(canvas: Canvas) {
        if (!inGameplay || width <= 0 || height <= 0) return

        // Virtual MOVE stick
        canvas.drawCircle(stickCenterX, stickCenterY, stickRadius, moveRingFillPaint)
        canvas.drawCircle(stickCenterX, stickCenterY, stickRadius, moveRingStrokePaint)
        val knobR = stickRadius * 0.36f
        canvas.drawCircle(stickKnobX, stickKnobY, knobR, moveKnobFillPaint)
        canvas.drawCircle(stickKnobX, stickKnobY, knobR, moveKnobStrokePaint)

        labelPaint.textSize = (11f * density).coerceAtLeast(11f)
        val textOffset = (labelPaint.descent() + labelPaint.ascent()) * 0.5f
        for (btn in buttons) {
            val active = btn.activePointerId != -1
            val fill = when {
                active -> activeFillPaint
                btn.isFire -> fireFillPaint
                else -> btnFillPaint
            }
            val stroke = if (btn.isFire) fireStrokePaint else btnStrokePaint
            when (btn.shape) {
                Shape.CIRCLE -> {
                    canvas.drawCircle(btn.drawCx, btn.drawCy, btn.halfW, fill)
                    canvas.drawCircle(btn.drawCx, btn.drawCy, btn.halfW, stroke)
                }
                Shape.ROUND_RECT -> {
                    scratchRect.set(
                        btn.drawCx - btn.halfW,
                        btn.drawCy - btn.halfH,
                        btn.drawCx + btn.halfW,
                        btn.drawCy + btn.halfH
                    )
                    canvas.drawRoundRect(scratchRect, btn.cornerR, btn.cornerR, fill)
                    canvas.drawRoundRect(scratchRect, btn.cornerR, btn.cornerR, stroke)
                }
            }
            canvas.drawText(btn.label, btn.drawCx, btn.drawCy - textOffset, labelPaint)
        }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        val gameplayNow = BfeNative.nativeIsInGameplay()
        if (gameplayNow != inGameplay) {
            refreshGameplayState(gameplayNow)
        }

        if (!inGameplay) {
            handleUiTouch(event)
            return true
        }

        handleGameplayTouch(event)
        return true
    }

    private fun handleUiTouch(event: MotionEvent) {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                uiPointerId = event.getPointerId(0)
                BfeNative.nativeTouchUi(0, event.x, event.y)
            }
            MotionEvent.ACTION_MOVE -> {
                val idx = event.findPointerIndex(uiPointerId)
                if (idx >= 0) {
                    BfeNative.nativeTouchUi(2, event.getX(idx), event.getY(idx))
                }
            }
            MotionEvent.ACTION_UP -> {
                val idx = event.findPointerIndex(uiPointerId)
                val x = if (idx >= 0) event.getX(idx) else event.x
                val y = if (idx >= 0) event.getY(idx) else event.y
                uiPointerId = -1
                BfeNative.nativeTouchUi(1, x, y)
            }
            MotionEvent.ACTION_POINTER_UP -> {
                val pIdx = event.actionIndex
                if (event.getPointerId(pIdx) == uiPointerId) {
                    uiPointerId = -1
                    BfeNative.nativeTouchUi(1, event.getX(pIdx), event.getY(pIdx))
                }
            }
            MotionEvent.ACTION_CANCEL -> {
                uiPointerId = -1
                BfeNative.nativeTouchUi(3, event.x, event.y)
            }
        }
    }

    private fun anyFireHeld(): Boolean =
        buttons.any { it.actionCode == BfeNative.ACTION_FIRE_PRIMARY && it.activePointerId != -1 }

    private fun handleGameplayTouch(event: MotionEvent) {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val pIdx = event.actionIndex
                val pid = event.getPointerId(pIdx)
                val x = event.getX(pIdx)
                val y = event.getY(pIdx)
                val slop = 6f * density

                val hitBtn = buttons.firstOrNull { btn ->
                    btn.activePointerId == -1 && btn.hitTest(x, y, slop)
                }
                if (hitBtn != null) {
                    val wasFireHeld = anyFireHeld()
                    hitBtn.activePointerId = pid
                    if (hitBtn.isFloatingAimFire) {
                        fireAimStartX = x
                        fireAimStartY = y
                        lastFireX = x
                        lastFireY = y
                        hitBtn.drawCx = hitBtn.anchorCx
                        hitBtn.drawCy = hitBtn.anchorCy
                    }
                    if (hitBtn.actionCode != BfeNative.ACTION_FIRE_PRIMARY || !wasFireHeld) {
                        BfeNative.nativeGameplayAction(hitBtn.actionCode, true)
                    }
                    invalidate()
                    return
                }

                if (stickPointerId == -1 &&
                    hypot((x - stickCenterX).toDouble(), (y - stickCenterY).toDouble()) <= stickRadius * 1.55
                ) {
                    stickPointerId = pid
                    updateStick(x, y)
                    invalidate()
                    return
                }

                if (lookPointerId == -1 && x >= lookMinX && y >= lookMinY) {
                    lookPointerId = pid
                    lastLookX = x
                    lastLookY = y
                }
            }

            MotionEvent.ACTION_MOVE -> {
                var redraw = false
                val lookScale = 2.6f / density
                for (i in 0 until event.pointerCount) {
                    val pid = event.getPointerId(i)
                    val x = event.getX(i)
                    val y = event.getY(i)
                    if (pid == stickPointerId) {
                        updateStick(x, y)
                        redraw = true
                    } else if (pid == lookPointerId) {
                        val dx = (x - lastLookX) * lookScale
                        val dy = (y - lastLookY) * lookScale
                        lastLookX = x
                        lastLookY = y
                        BfeNative.nativeGameplayLook(dx, dy)
                    } else {
                        val aimFire = buttons.firstOrNull { it.isFloatingAimFire && it.activePointerId == pid }
                        if (aimFire != null) {
                            val dx = (x - lastFireX) * lookScale
                            val dy = (y - lastFireY) * lookScale
                            lastFireX = x
                            lastFireY = y
                            BfeNative.nativeGameplayLook(dx, dy)
                            val r = aimFire.halfW
                            aimFire.drawCx = (aimFire.anchorCx + (x - fireAimStartX)).coerceIn(r, width - r)
                            aimFire.drawCy = (aimFire.anchorCy + (y - fireAimStartY)).coerceIn(r, height - r)
                            redraw = true
                        }
                    }
                }
                if (redraw) {
                    invalidate()
                }
            }

            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val pIdx = event.actionIndex
                val pid = event.getPointerId(pIdx)
                releasePointer(pid)
            }

            MotionEvent.ACTION_CANCEL -> {
                resetGameplayControls()
                invalidate()
            }
        }
    }

    private fun releasePointer(pid: Int) {
        var changed = false
        for (btn in buttons) {
            if (btn.activePointerId == pid) {
                btn.activePointerId = -1
                if (btn.isFloatingAimFire) {
                    btn.drawCx = btn.anchorCx
                    btn.drawCy = btn.anchorCy
                }
                if (btn.actionCode != BfeNative.ACTION_FIRE_PRIMARY || !anyFireHeld()) {
                    BfeNative.nativeGameplayAction(btn.actionCode, false)
                }
                changed = true
            }
        }
        if (stickPointerId == pid) {
            stickPointerId = -1
            stickKnobX = stickCenterX
            stickKnobY = stickCenterY
            BfeNative.nativeGameplayMove(0f, 0f)
            changed = true
        }
        if (lookPointerId == pid) {
            lookPointerId = -1
        }
        if (changed) {
            invalidate()
        }
    }

    private fun updateStick(x: Float, y: Float) {
        val dx = x - stickCenterX
        val dy = y - stickCenterY
        val dist = hypot(dx.toDouble(), dy.toDouble()).toFloat().coerceAtLeast(1e-4f)
        val clamped = dist.coerceAtMost(stickRadius)
        val nx = dx / dist
        val ny = dy / dist
        stickKnobX = stickCenterX + nx * clamped
        stickKnobY = stickCenterY + ny * clamped
        val mag = clamped / stickRadius
        val moveX = nx * mag
        val moveY = -ny * mag
        BfeNative.nativeGameplayMove(moveX, moveY)
    }

    private fun resetGameplayControls() {
        var releasedFire = false
        for (btn in buttons) {
            if (btn.activePointerId != -1) {
                btn.activePointerId = -1
                btn.drawCx = btn.anchorCx
                btn.drawCy = btn.anchorCy
                if (btn.actionCode == BfeNative.ACTION_FIRE_PRIMARY) {
                    if (!releasedFire) {
                        BfeNative.nativeGameplayAction(btn.actionCode, false)
                        releasedFire = true
                    }
                } else {
                    BfeNative.nativeGameplayAction(btn.actionCode, false)
                }
            }
        }
        if (stickPointerId != -1) {
            stickPointerId = -1
            stickKnobX = stickCenterX
            stickKnobY = stickCenterY
            BfeNative.nativeGameplayMove(0f, 0f)
        }
        lookPointerId = -1
    }
}
