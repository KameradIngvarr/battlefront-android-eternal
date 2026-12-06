package com.battlefront.eternal.rust

import android.content.Context
import org.json.JSONObject

internal enum class TouchSeat(val key: String, val title: String) {
    INFANTRY("infantry", "Infantry"),
    JEDI("jedi", "Lightsaber heroes"),
    VEHICLE("vehicle", "Vehicles"),
    STARFIGHTER("starfighter", "Starfighters"),
}

internal data class TouchPlacement(val x: Float, val y: Float, val scale: Float) {
    companion object {
        const val MIN_SCALE = 0.5f
        const val MAX_SCALE = 2f
    }
}

internal class TouchLayouts(context: Context) {
    private val preferences = context.getSharedPreferences("touch_layouts", Context.MODE_PRIVATE)

    fun load(seat: TouchSeat): Map<String, TouchPlacement> {
        val data = preferences.getString(seat.key, null) ?: return emptyMap()
        val json = runCatching { JSONObject(data) }.getOrNull() ?: return emptyMap()
        return buildMap {
            for (id in json.keys()) {
                val item = json.optJSONObject(id) ?: continue
                val x = item.optDouble("x").toFloat()
                val y = item.optDouble("y").toFloat()
                val scale = item.optDouble("scale").toFloat()
                if (x.isFinite() && y.isFinite() && scale.isFinite()) {
                    put(id, TouchPlacement(
                        x.coerceIn(0f, 1f), y.coerceIn(0f, 1f),
                        scale.coerceIn(TouchPlacement.MIN_SCALE, TouchPlacement.MAX_SCALE),
                    ))
                }
            }
        }
    }

    fun save(layouts: Map<TouchSeat, Map<String, TouchPlacement>>) {
        val edit = preferences.edit()
        for ((seat, layout) in layouts) {
            if (layout.isEmpty()) {
                edit.remove(seat.key)
                continue
            }
            val json = JSONObject()
            for ((id, placement) in layout) {
                json.put(id, JSONObject()
                    .put("x", placement.x.toDouble())
                    .put("y", placement.y.toDouble())
                    .put("scale", placement.scale.toDouble()))
            }
            edit.putString(seat.key, json.toString())
        }
        edit.apply()
    }
}
