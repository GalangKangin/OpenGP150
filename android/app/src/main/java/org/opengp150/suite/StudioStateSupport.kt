// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite

import android.content.SharedPreferences
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.ui.SuiteTheme

/** Abstraction over key-value persistence so state restoration is testable on pure JVM. */
interface StudioPrefsStore {
    fun getString(key: String, def: String?): String?
    fun putString(key: String, value: String?)
    fun getBoolean(key: String, def: Boolean): Boolean
    fun putBoolean(key: String, value: Boolean)
    fun getInt(key: String, def: Int): Int
    fun putInt(key: String, value: Int)
}

class SharedPrefsStudioStore(private val prefs: SharedPreferences) : StudioPrefsStore {
    override fun getString(key: String, def: String?): String? = prefs.getString(key, def)
    override fun putString(key: String, value: String?) {
        prefs.edit().apply {
            if (value == null) remove(key) else putString(key, value)
        }.apply()
    }
    override fun getBoolean(key: String, def: Boolean): Boolean = prefs.getBoolean(key, def)
    override fun putBoolean(key: String, value: Boolean) {
        prefs.edit().putBoolean(key, value).apply()
    }
    override fun getInt(key: String, def: Int): Int = prefs.getInt(key, def)
    override fun putInt(key: String, value: Int) {
        prefs.edit().putInt(key, value).apply()
    }
}

class InMemoryStudioPrefsStore : StudioPrefsStore {
    private val strings = mutableMapOf<String, String?>()
    private val bools = mutableMapOf<String, Boolean>()
    private val ints = mutableMapOf<String, Int>()

    override fun getString(key: String, def: String?): String? =
        if (strings.containsKey(key)) strings[key] else def
    override fun putString(key: String, value: String?) {
        if (value == null) strings.remove(key) else strings[key] = value
    }
    override fun getBoolean(key: String, def: Boolean): Boolean = bools[key] ?: def
    override fun putBoolean(key: String, value: Boolean) {
        bools[key] = value
    }
    override fun getInt(key: String, def: Int): Int = ints[key] ?: def
    override fun putInt(key: String, value: Int) {
        ints[key] = value
    }
}

data class StudioPersistedState(
    val theme: SuiteTheme = SuiteTheme.STUDIO_GRAPHITE,
    val defaultStompVisual: Boolean = true,
    val preferredStartupView: Int = GlobalSettings.STARTUP_VIEW_SIMPLIFIED,
    val irTapsPref: Int = 0, // 0=512, 1=1024, 2=2048
    val irSampleRate: Int = 48_000, // 44_100 or 48_000
    val settingsCollapsedMask: Int = 0,
    val settingsFilterIdx: Int = 0,
    val lastFolderUri: String? = null,
) {
    fun saveAll(store: StudioPrefsStore) {
        store.putString(KEY_THEME, theme.prefKey)
        store.putBoolean(KEY_DEFAULT_STOMP_VISUAL, defaultStompVisual)
        store.putInt(KEY_STARTUP_VIEW, preferredStartupView.coerceIn(0, 2))
        store.putInt(KEY_IR_TAPS_PREF, irTapsPref.coerceIn(0, 2))
        store.putInt(KEY_IR_SAMPLE_RATE, if (irSampleRate == 44_100) 44_100 else 48_000)
        store.putInt(KEY_SETTINGS_COLLAPSED_MASK, settingsCollapsedMask and 0x3F)
        store.putInt(KEY_SETTINGS_FILTER_IDX, settingsFilterIdx.coerceIn(0, 5))
        store.putString(KEY_LAST_FOLDER_URI, lastFolderUri)
    }

    companion object {
        const val KEY_THEME = "suite_theme"
        const val KEY_DEFAULT_STOMP_VISUAL = "default_stomp_visual"
        const val KEY_STARTUP_VIEW = "preferred_startup_view"
        const val KEY_IR_TAPS_PREF = "ir_taps_pref"
        const val KEY_IR_SAMPLE_RATE = "ir_sample_rate"
        const val KEY_SETTINGS_COLLAPSED_MASK = "settings_collapsed_mask"
        const val KEY_SETTINGS_FILTER_IDX = "settings_filter_idx"
        const val KEY_LAST_FOLDER_URI = "last_folder_uri"

        fun load(store: StudioPrefsStore): StudioPersistedState {
            val sr = store.getInt(KEY_IR_SAMPLE_RATE, 48_000)
            return StudioPersistedState(
                theme = SuiteTheme.fromPrefKey(store.getString(KEY_THEME, null)),
                defaultStompVisual = store.getBoolean(KEY_DEFAULT_STOMP_VISUAL, true),
                preferredStartupView = store.getInt(KEY_STARTUP_VIEW, GlobalSettings.STARTUP_VIEW_SIMPLIFIED).coerceIn(0, 2),
                irTapsPref = store.getInt(KEY_IR_TAPS_PREF, 0).coerceIn(0, 2),
                irSampleRate = if (sr == 44_100) 44_100 else 48_000,
                settingsCollapsedMask = store.getInt(KEY_SETTINGS_COLLAPSED_MASK, 0) and 0x3F,
                settingsFilterIdx = store.getInt(KEY_SETTINGS_FILTER_IDX, 0).coerceIn(0, 5),
                lastFolderUri = store.getString(KEY_LAST_FOLDER_URI, null)?.takeIf { it.isNotBlank() },
            )
        }
    }
}

/** Prevents stale telemetry / readback polls from snapping controls back during active drags. */
class StalePollGuard(private val cooldownMs: Long = 1500L) {
    @Volatile var isDragging: Boolean = false
        private set
    @Volatile private var lastDragMs: Long = 0L
    @Volatile private var lastWhiteboxEditMs: Long = 0L
    @Volatile private var lastGlobalEditMs: Long = 0L

    fun beginDrag(nowMs: Long) {
        isDragging = true
        lastDragMs = nowMs
    }

    fun touchDrag(nowMs: Long) {
        isDragging = true
        lastDragMs = nowMs
    }

    fun endDrag(nowMs: Long) {
        isDragging = false
        lastDragMs = nowMs
    }

    fun markWhiteboxEdit(nowMs: Long) {
        lastWhiteboxEditMs = nowMs
    }

    fun markGlobalEdit(nowMs: Long) {
        lastGlobalEditMs = nowMs
    }

    fun isPresetPollBlocked(nowMs: Long): Boolean {
        if (isDragging && nowMs - lastDragMs < cooldownMs) return true
        if (isDragging && nowMs - lastDragMs >= cooldownMs) {
            isDragging = false
        }
        return lastDragMs > 0L && nowMs - lastDragMs < cooldownMs
    }

    fun isWhiteboxPollBlocked(nowMs: Long): Boolean =
        isPresetPollBlocked(nowMs) || (lastWhiteboxEditMs > 0L && nowMs - lastWhiteboxEditMs < cooldownMs)

    fun isGlobalPollBlocked(nowMs: Long): Boolean =
        isPresetPollBlocked(nowMs) || (lastGlobalEditMs > 0L && nowMs - lastGlobalEditMs < cooldownMs)
}
