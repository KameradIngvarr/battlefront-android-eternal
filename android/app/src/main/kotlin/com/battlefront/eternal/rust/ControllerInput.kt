package com.battlefront.eternal.rust

import android.hardware.input.InputManager
import android.os.Handler
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent

/** Normalizes Android's standard game controller events for the game's single local seat. */
internal class ControllerInput(
    private val manager: InputManager,
    private val handler: Handler,
) : InputManager.InputDeviceListener {
    private var deviceId: Int? = null
    private val keys = BooleanArray(16)
    private val axesAsKeys = BooleanArray(16)
    private val sent = BooleanArray(16)
    private val sticks = FloatArray(4)
    private val previousSticks = FloatArray(4)

    fun isConnected(): Boolean = deviceId != null || manager.inputDeviceIds.any { id ->
        val device = manager.getInputDevice(id)
        device != null && !device.isVirtual &&
            (device.supportsSource(InputDevice.SOURCE_GAMEPAD) ||
             device.supportsSource(InputDevice.SOURCE_JOYSTICK))
    }

    fun resume() {
        manager.registerInputDeviceListener(this, handler)
    }

    fun pause() {
        manager.unregisterInputDeviceListener(this)
        reset()
    }

    fun reset() {
        if (deviceId != null) BfeNative.nativeControllerDetached()
        deviceId = null
        keys.fill(false)
        axesAsKeys.fill(false)
        sent.fill(false)
        previousSticks.fill(0f)
    }

    override fun onInputDeviceAdded(deviceId: Int) = Unit

    override fun onInputDeviceChanged(deviceId: Int) {
        if (this.deviceId == deviceId) reset()
    }

    override fun onInputDeviceRemoved(deviceId: Int) {
        if (this.deviceId == deviceId) reset()
    }

    fun key(event: KeyEvent): Boolean {
        val device = event.device
        if (!event.isFromSource(InputDevice.SOURCE_GAMEPAD) &&
            !(event.isFromSource(InputDevice.SOURCE_DPAD) &&
              (device?.supportsSource(InputDevice.SOURCE_GAMEPAD) == true ||
               device?.supportsSource(InputDevice.SOURCE_JOYSTICK) == true))
        ) return false
        val button = button(event.keyCode) ?: return false
        val down = event.action == KeyEvent.ACTION_DOWN
        if (!down && event.action != KeyEvent.ACTION_UP) return false
        if (event.isCanceled) {
            if (deviceId == event.deviceId) reset()
            return true
        }
        if (down && event.repeatCount == 0 && deviceId == null) attach(event.deviceId, device)
        if (deviceId == event.deviceId && (!down || event.repeatCount == 0)) {
            keys[button] = down
            emit(button)
        }
        return true
    }

    fun motion(event: MotionEvent): Boolean {
        if (!event.isFromSource(InputDevice.SOURCE_JOYSTICK) || event.actionMasked != MotionEvent.ACTION_MOVE) {
            return false
        }
        if (deviceId != null && deviceId != event.deviceId) return true

        val device = event.device
        val source = event.source
        fun range(axis: Int) = device?.getMotionRange(axis, source)
        val rightX = if (range(MotionEvent.AXIS_Z) != null && range(MotionEvent.AXIS_RZ) != null) {
            MotionEvent.AXIS_Z
        } else {
            MotionEvent.AXIS_RX
        }
        val rightY = if (rightX == MotionEvent.AXIS_Z) MotionEvent.AXIS_RZ else MotionEvent.AXIS_RY
        for (sample in 0..event.historySize) {
            fun value(axis: Int): Float = if (sample == event.historySize) {
                event.getAxisValue(axis)
            } else {
                event.getHistoricalAxisValue(axis, sample)
            }
            fun stick(axis: Int): Float {
                val motionRange = range(axis) ?: return 0f
                val raw = value(axis)
                if (!raw.isFinite() || kotlin.math.abs(raw) <= motionRange.flat) return 0f
                val extent = if (raw < 0f) -motionRange.min else motionRange.max
                return if (extent > 0f) (raw / extent).coerceIn(-1f, 1f) else 0f
            }
            fun trigger(axis: Int, alternate: Int): Float {
                val chosen = if (range(axis) != null) axis else alternate
                val motionRange = range(chosen) ?: return 0f
                val raw = value(chosen)
                return if (raw.isFinite() && motionRange.range > 0f) {
                    ((raw - motionRange.min) / motionRange.range).coerceIn(0f, 1f)
                } else 0f
            }

            sticks[0] = stick(MotionEvent.AXIS_X)
            sticks[1] = stick(MotionEvent.AXIS_Y)
            sticks[2] = stick(rightX)
            sticks[3] = stick(rightY)
            val hatX = stick(MotionEvent.AXIS_HAT_X)
            val hatY = stick(MotionEvent.AXIS_HAT_Y)
            val lt = trigger(MotionEvent.AXIS_LTRIGGER, MotionEvent.AXIS_BRAKE)
            val rt = trigger(MotionEvent.AXIS_RTRIGGER, MotionEvent.AXIS_GAS)
            if (deviceId == null) {
                if (sticks.none { kotlin.math.abs(it) > 0.25f } &&
                    kotlin.math.abs(hatX) < 0.5f && kotlin.math.abs(hatY) < 0.5f &&
                    lt < 0.55f && rt < 0.55f
                ) continue
                attach(event.deviceId, device)
            }
            if (!sticks.contentEquals(previousSticks)) {
                sticks.copyInto(previousSticks)
                BfeNative.nativeControllerAxes(sticks[0], sticks[1], sticks[2], sticks[3])
            }
            axisKey(LT, lt >= if (axesAsKeys[LT]) 0.40f else 0.55f)
            axisKey(RT, rt >= if (axesAsKeys[RT]) 0.40f else 0.55f)
            axisKey(UP, hatY <= -0.5f)
            axisKey(DOWN, hatY >= 0.5f)
            axisKey(LEFT, hatX <= -0.5f)
            axisKey(RIGHT, hatX >= 0.5f)
        }
        return true
    }

    private fun attach(id: Int, device: InputDevice?) {
        deviceId = id
        BfeNative.nativeControllerAttached(device?.name ?: "Android controller", device?.vendorId ?: 0)
    }

    private fun axisKey(button: Int, down: Boolean) {
        axesAsKeys[button] = down
        emit(button)
    }

    private fun emit(button: Int) {
        val down = keys[button] || axesAsKeys[button]
        if (sent[button] != down) {
            sent[button] = down
            BfeNative.nativeControllerButton(button, down)
        }
    }

    private fun button(code: Int): Int? = when (code) {
        KeyEvent.KEYCODE_BUTTON_A, KeyEvent.KEYCODE_DPAD_CENTER -> 0
        KeyEvent.KEYCODE_BUTTON_B -> 1
        KeyEvent.KEYCODE_BUTTON_X -> 2
        KeyEvent.KEYCODE_BUTTON_Y -> 3
        KeyEvent.KEYCODE_BUTTON_SELECT, KeyEvent.KEYCODE_BACK -> 4
        KeyEvent.KEYCODE_BUTTON_START, KeyEvent.KEYCODE_MENU -> 5
        KeyEvent.KEYCODE_BUTTON_L1 -> 6
        KeyEvent.KEYCODE_BUTTON_R1 -> 7
        KeyEvent.KEYCODE_BUTTON_L2 -> LT
        KeyEvent.KEYCODE_BUTTON_R2 -> RT
        KeyEvent.KEYCODE_BUTTON_THUMBL -> 10
        KeyEvent.KEYCODE_BUTTON_THUMBR -> 11
        KeyEvent.KEYCODE_DPAD_UP -> UP
        KeyEvent.KEYCODE_DPAD_DOWN -> DOWN
        KeyEvent.KEYCODE_DPAD_LEFT -> LEFT
        KeyEvent.KEYCODE_DPAD_RIGHT -> RIGHT
        else -> null
    }

    companion object {
        // The JNI button IDs follow CONTROLLER_KEYS in the Rust Android host.
        private const val LT = 8
        private const val RT = 9
        private const val UP = 12
        private const val DOWN = 13
        private const val LEFT = 14
        private const val RIGHT = 15
    }
}
