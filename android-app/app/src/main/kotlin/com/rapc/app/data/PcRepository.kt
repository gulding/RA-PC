package com.rapc.app.data

import android.content.Context
import com.rapc.app.model.PcProfile
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

class PcRepository(context: Context) {
    private val prefs = context.getSharedPreferences("rapc_profiles_v1", Context.MODE_PRIVATE)
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }

    fun loadAll(): List<PcProfile> {
        val raw = prefs.getString(KEY_PROFILES, null) ?: return emptyList()
        return runCatching { json.decodeFromString<List<PcProfile>>(raw) }.getOrDefault(emptyList())
    }

    fun saveAll(profiles: List<PcProfile>) {
        prefs.edit().putString(KEY_PROFILES, json.encodeToString(profiles)).apply()
    }

    fun upsert(profile: PcProfile): List<PcProfile> {
        val current = loadAll().toMutableList()
        val idx = current.indexOfFirst { it.id == profile.id }
        if (idx >= 0) current[idx] = profile else current.add(0, profile)
        saveAll(current)
        return current
    }

    fun delete(profileId: String): List<PcProfile> {
        val next = loadAll().filterNot { it.id == profileId }
        saveAll(next)
        return next
    }

    companion object {
        private const val KEY_PROFILES = "profiles_json"
    }
}
