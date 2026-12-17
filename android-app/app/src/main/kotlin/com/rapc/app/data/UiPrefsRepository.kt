package com.rapc.app.data

import android.content.Context
import com.rapc.app.model.AppUiPrefs
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

class UiPrefsRepository(context: Context) {
    private val prefs = context.getSharedPreferences("rapc_ui_prefs_v1", Context.MODE_PRIVATE)
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }

    fun load(): AppUiPrefs {
        val raw = prefs.getString(KEY_UI_PREFS, null) ?: return AppUiPrefs()
        return runCatching { json.decodeFromString<AppUiPrefs>(raw) }.getOrDefault(AppUiPrefs())
    }

    fun save(uiPrefs: AppUiPrefs) {
        prefs.edit().putString(KEY_UI_PREFS, json.encodeToString(uiPrefs)).apply()
    }

    companion object {
        private const val KEY_UI_PREFS = "ui_prefs_json"
    }
}
