package com.battlefront.eternal.rust

import android.app.AlertDialog
import android.content.Context
import android.graphics.Color
import android.view.Gravity
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.SeekBar
import android.widget.TextView
import kotlin.math.roundToInt

internal class TouchLayoutEditor(
    context: Context,
    private val storage: TouchLayouts,
    initialSeat: TouchSeat,
    gameWidth: Int,
    gameHeight: Int,
    private val close: (saved: Boolean) -> Unit,
) : LinearLayout(context) {
    private val drafts = TouchSeat.entries.associateWith { storage.load(it).toMutableMap() }
    private var seat = initialSeat
    private val preview = TouchOverlayView(context, editing = true, referenceWidth = gameWidth)

    init {
        orientation = VERTICAL
        setBackgroundColor(Color.rgb(13, 18, 26))
        isClickable = true

        val tabs = LinearLayout(context)
        val seats = TouchSeat.entries.associateWith { option ->
            Button(context).apply {
                text = option.title
                isAllCaps = false
                tabs.addView(this, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
            }
        }
        addView(tabs, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        val aspect = gameWidth.toFloat() / gameHeight
        val stage = object : FrameLayout(context) {
            override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
                val availableWidth = MeasureSpec.getSize(widthMeasureSpec)
                val availableHeight = MeasureSpec.getSize(heightMeasureSpec)
                val width = availableWidth.coerceAtMost((availableHeight * aspect).roundToInt())
                val height = availableHeight.coerceAtMost((width / aspect).roundToInt())
                preview.measure(
                    MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(height, MeasureSpec.EXACTLY),
                )
                setMeasuredDimension(availableWidth, availableHeight)
            }
        }
        preview.setBackgroundColor(Color.rgb(35, 45, 59))
        stage.addView(preview, FrameLayout.LayoutParams(0, 0, Gravity.CENTER))
        addView(stage, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))

        val toolbar = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        val select = Button(context).apply {
            text = "Select control"
            isAllCaps = false
            setOnClickListener {
                val elements = preview.editorElements()
                AlertDialog.Builder(context)
                    .setTitle("Select control")
                    .setItems(elements.map { it.second }.toTypedArray()) { _, index ->
                        preview.selectElement(elements[index].first)
                    }
                    .show()
            }
        }
        toolbar.addView(select)
        val value = TextView(context).apply {
            setTextColor(Color.WHITE)
            text = "Size"
            gravity = Gravity.CENTER
            minWidth = (resources.displayMetrics.density * 46).roundToInt()
        }
        val scale = SeekBar(context).apply {
            max = ((TouchPlacement.MAX_SCALE - TouchPlacement.MIN_SCALE) * 100).roundToInt()
            isEnabled = false
            contentDescription = "Control size"
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(bar: SeekBar, progress: Int, fromUser: Boolean) {
                    val percent = progress + (TouchPlacement.MIN_SCALE * 100).roundToInt()
                    if (fromUser) {
                        value.text = "$percent%"
                        preview.scaleSelection(percent / 100f)
                    }
                }
                override fun onStartTrackingTouch(bar: SeekBar) = Unit
                override fun onStopTrackingTouch(bar: SeekBar) = Unit
            })
        }
        toolbar.addView(scale, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        toolbar.addView(value)

        fun showSeat() {
            for ((mode, tab) in seats) tab.isEnabled = mode != seat
            preview.clearSelection()
            preview.applyLayout(seat, drafts.getValue(seat))
            select.text = "Select control"
            scale.isEnabled = false
            value.text = "Size"
        }
        fun addAction(label: String, action: () -> Unit) {
            toolbar.addView(Button(context).apply {
                text = label
                isAllCaps = false
                setOnClickListener { action() }
            })
        }
        addAction("Reset") {
            drafts.getValue(seat).clear()
            showSeat()
        }
        addAction("Cancel") { close(false) }
        addAction("Save") {
            storage.save(drafts)
            close(true)
        }
        addView(toolbar, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        preview.onSelection = { label, factor ->
            val percent = (factor * 100).roundToInt()
            select.text = label
            scale.progress = percent - (TouchPlacement.MIN_SCALE * 100).roundToInt()
            scale.isEnabled = true
            value.text = "$percent%"
        }
        preview.onPlacement = { id, placement -> drafts.getValue(seat)[id] = placement }
        for ((mode, tab) in seats) tab.setOnClickListener {
            seat = mode
            showSeat()
        }
        showSeat()
    }
}
