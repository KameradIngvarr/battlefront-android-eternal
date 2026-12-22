package com.battlefront.eternal.rust

import android.view.Surface

object BfeNative {
    init {
        System.loadLibrary("bfe_android")
    }

    const val ACTION_FIRE_PRIMARY = 0
    const val ACTION_FIRE_SECONDARY = 1
    const val ACTION_JUMP = 2
    const val ACTION_CROUCH = 3
    const val ACTION_RELOAD = 4
    const val ACTION_USE = 5
    const val ACTION_NEXT_WEAPON = 6
    const val ACTION_ZOOM = 7
    const val ACTION_PAUSE = 8
    const val ACTION_SCOREBOARD = 9
    const val ACTION_PERSPECTIVE = 10
    const val ACTION_PRONE = 11
    const val ACTION_NEXT_SECONDARY = 12
    const val ACTION_BLOCK = 13
    const val ACTION_HERO_ACCEPT = 14
    const val ACTION_HERO_DECLINE = 15
    const val ACTION_MAP = 16

    const val UI_REQ_NONE = 0
    const val UI_REQ_IMPORT_PACK = 1
    const val UI_REQ_QUIT = 2
    const val UI_REQ_TOUCH_LAYOUT = 3
    const val UI_REQ_TOUCH_AIM = 4

    external fun nativeInit(filesDir: String): String
    external fun nativeImportPack(packPath: String, destDir: String): String
    external fun nativeSurfaceCreated(surface: Surface, width: Int, height: Int, density: Float)
    external fun nativeSurfaceChanged(width: Int, height: Int, density: Float)
    external fun nativeSurfaceDestroyed()
    external fun nativeOnPause()
    external fun nativeOnResume()
    external fun nativeControllerAttached(name: String, vendor: Int)
    external fun nativeControllerDetached()
    external fun nativeControllerAxes(lx: Float, ly: Float, rx: Float, ry: Float)
    external fun nativeControllerButton(button: Int, down: Boolean)
    external fun nativeTouchUi(action: Int, x: Float, y: Float)
    external fun nativeBackPressed(): Boolean
    external fun nativeGameplayMove(moveX: Float, moveY: Float, stickHeld: Boolean, outside: Boolean)
    external fun nativeIsTouchSprinting(): Boolean
    external fun nativeSetTouchAimAssist(enabled: Boolean)
    external fun nativeGameplayLook(dx: Float, dy: Float)
    external fun nativeGameplayAction(actionCode: Int, down: Boolean)
    external fun nativeIsMapTouch(x: Float, y: Float): Boolean
    external fun nativeIsInGameplay(): Boolean
    external fun nativeTouchContext(): Int
    external fun nativeGetHeroOffer(): String
    external fun nativeIsContentReady(): Boolean
    external fun nativePollUiRequest(): Int
    external fun nativeGetStatus(): String
}
