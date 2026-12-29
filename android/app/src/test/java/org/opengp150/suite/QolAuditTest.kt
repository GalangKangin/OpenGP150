// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite

import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengp150.suite.protocol.AssetPrep
import org.opengp150.suite.protocol.BlockCatalog
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.protocol.OgpSharePayload
import org.opengp150.suite.protocol.PresetControlMap
import org.opengp150.suite.protocol.PresetMidiConfig
import org.opengp150.suite.protocol.WhiteboxSpec
import org.opengp150.suite.ui.KnobMath
import org.opengp150.suite.ui.SuiteTheme

class QolAuditTest {

    @Test
    fun malformedWavAndNamInputsFailCleanlyWithoutHangOrCrash() {
        // Truncated WAV
        assertTrue(AssetPrep.prepareIrWav(ByteArray(12)).isFailure)

        // WAV with overflowing chunk length 0xFFFFFFFF (must not infinite-loop or wrap negative)
        val badChunk = ByteArray(64)
        "RIFF".toByteArray(Charsets.US_ASCII).copyInto(badChunk, 0)
        "WAVE".toByteArray(Charsets.US_ASCII).copyInto(badChunk, 8)
        "JUNK".toByteArray(Charsets.US_ASCII).copyInto(badChunk, 12)
        val bb = ByteBuffer.wrap(badChunk).order(ByteOrder.LITTLE_ENDIAN)
        bb.putInt(16, -1) // 0xFFFFFFFF unsigned
        assertTrue(AssetPrep.prepareIrWav(badChunk).isFailure)

        // Float32 WAV containing NaN / +Inf / -Inf must sanitize to finite output
        val nanWav = ByteArray(44 + 16)
        val nbb = ByteBuffer.wrap(nanWav).order(ByteOrder.LITTLE_ENDIAN)
        "RIFF".toByteArray(Charsets.US_ASCII).copyInto(nanWav, 0)
        nbb.putInt(4, nanWav.size - 8)
        "WAVE".toByteArray(Charsets.US_ASCII).copyInto(nanWav, 8)
        "fmt ".toByteArray(Charsets.US_ASCII).copyInto(nanWav, 12)
        nbb.putInt(16, 16)
        nbb.putShort(20, 3) // IEEE float
        nbb.putShort(22, 1) // mono
        nbb.putInt(24, 48_000)
        nbb.putInt(28, 48_000 * 4)
        nbb.putShort(32, 4)
        nbb.putShort(34, 32)
        "data".toByteArray(Charsets.US_ASCII).copyInto(nanWav, 36)
        nbb.putInt(40, 16)
        nbb.putFloat(44, Float.NaN)
        nbb.putFloat(48, Float.POSITIVE_INFINITY)
        nbb.putFloat(52, Float.NEGATIVE_INFINITY)
        nbb.putFloat(56, 0.5f)
        val res = AssetPrep.prepareIrWav(nanWav, 48_000)
        assertTrue(res.isSuccess)
        val outBb = ByteBuffer.wrap(res.getOrThrow()).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(0, outBb.getInt(0))
        assertEquals(0, outBb.getInt(4))
        assertEquals(0, outBb.getInt(8))
        assertTrue(outBb.getInt(12) > 0)

        // Invalid target sample rate
        assertTrue(AssetPrep.prepareIrWav(nanWav, 0).isFailure)

        // Deeply nested malicious .nam JSON (must hit depth limit instead of StackOverflowError)
        val deepJson = "[".repeat(64) + "]".repeat(64)
        assertTrue(AssetPrep.prepareNamA2Lite(deepJson.toByteArray()).isFailure)

        // Truncated unicode escape & bad literal
        assertTrue(AssetPrep.prepareNamA2Lite("""{"a":"\u00"}""".toByteArray()).isFailure)
        assertTrue(AssetPrep.prepareNamA2Lite("""{"a":txyz}""".toByteArray()).isFailure)
        assertTrue(AssetPrep.prepareNamA2Lite(ByteArray(0)).isFailure)
    }

    @Test
    fun createImportRecordPreservesAll15NamSlotsAndClampsCabTo10() {
        val payload = ByteArray(64) { 1 }
        val namRec14 = AssetPrep.createImportRecord(true, 14, "HighGain.nam", payload)
        assertEquals(14, namRec14[4].toInt() and 0xFF)
        assertEquals(BlockCatalog.NAM_BANK - 1, 14)

        val cabRec14 = AssetPrep.createImportRecord(false, 14, "Cab.wav", payload)
        assertEquals(9, cabRec14[4].toInt() and 0xFF)
    }

    @Test
    fun ogpAndWhiteboxHandleMalformedInputsSafely() {
        val shortPayload = OgpSharePayload(
            preset = ByteArray(4),
            ctrlMap = PresetControlMap(),
            midiCfg = PresetMidiConfig(),
        )
        assertEquals("", shortPayload.presetName())
        assertEquals(emptyList<Int>() to emptyList<Int>(), shortPayload.requiredAssets())
        assertTrue(OgpSharePayload.decodeShareCode("BAD:abc").isFailure)
        assertTrue(OgpSharePayload.decodeShareCode("OGP1:!!!").isFailure)
        assertTrue(OgpSharePayload.fromBytes(ByteArray(10)).isFailure)

        // Whitebox .amp parser handles kHz decimals and clamps overflowing topology
        val parsed = WhiteboxSpec.fromAmpNetlist(
            """
            [amp]
            topology = 999999999
            [preamp]
            miller_lpf_hz = 7.2 kHz
            drive_db = 999.0 dB
            """.trimIndent(),
        )
        assertEquals(4, parsed.topology)
        assertEquals(7200f, parsed.millerLpfHz, 0.5f)
        assertEquals(48f, parsed.driveDb, 0.5f)
        assertNull(WhiteboxSpec.decode(ByteArray(12)))
    }

    @Test
    fun stalePollGuardBlocksDuringDragAndCooldownThenReleases() {
        val guard = StalePollGuard(cooldownMs = 1500L)
        assertFalse(guard.isPresetPollBlocked(1000L))
        assertFalse(guard.isWhiteboxPollBlocked(1000L))
        assertFalse(guard.isGlobalPollBlocked(1000L))

        guard.beginDrag(1000L)
        assertTrue(guard.isDragging)
        assertTrue(guard.isPresetPollBlocked(1800L))
        assertTrue(guard.isWhiteboxPollBlocked(1800L))
        assertTrue(guard.isGlobalPollBlocked(1800L))

        // After cooldown expires, dragging clears and polls resume
        assertFalse(guard.isPresetPollBlocked(2600L))
        assertFalse(guard.isDragging)

        // Scoped Whitebox edit does not block unrelated preset polls
        guard.markWhiteboxEdit(5000L)
        assertTrue(guard.isWhiteboxPollBlocked(5500L))
        assertFalse(guard.isGlobalPollBlocked(5500L))
        assertFalse(guard.isWhiteboxPollBlocked(6600L))

        // Scoped Global edit does not block Whitebox polls
        guard.markGlobalEdit(7000L)
        assertTrue(guard.isGlobalPollBlocked(7400L))
        assertFalse(guard.isWhiteboxPollBlocked(7400L))
        assertFalse(guard.isGlobalPollBlocked(8600L))
    }

    @Test
    fun studioPersistedStateRoundTripsAndSanitizesCorruptValues() {
        val store = InMemoryStudioPrefsStore()
        val src = StudioPersistedState(
            theme = SuiteTheme.values().last(),
            defaultStompVisual = false,
            preferredStartupView = GlobalSettings.STARTUP_VIEW_CUSTOM,
            irTapsPref = 2,
            irSampleRate = 44_100,
            settingsCollapsedMask = 0b101010,
            settingsFilterIdx = 4,
            lastFolderUri = "content://com.android.externalstorage.documents/tree/primary%3AGP150",
        )
        src.saveAll(store)
        val restored = StudioPersistedState.load(store)
        assertEquals(src, restored)

        // Corrupt values are clamped/sanitized cleanly
        val badStore = InMemoryStudioPrefsStore().apply {
            putInt(StudioPersistedState.KEY_STARTUP_VIEW, 99)
            putInt(StudioPersistedState.KEY_IR_TAPS_PREF, -5)
            putInt(StudioPersistedState.KEY_IR_SAMPLE_RATE, 12345)
            putInt(StudioPersistedState.KEY_SETTINGS_COLLAPSED_MASK, 0xFFFF)
            putInt(StudioPersistedState.KEY_SETTINGS_FILTER_IDX, 42)
            putString(StudioPersistedState.KEY_LAST_FOLDER_URI, "   ")
        }
        val clean = StudioPersistedState.load(badStore)
        assertEquals(2, clean.preferredStartupView)
        assertEquals(0, clean.irTapsPref)
        assertEquals(48_000, clean.irSampleRate)
        assertEquals(0x3F, clean.settingsCollapsedMask)
        assertEquals(5, clean.settingsFilterIdx)
        assertNull(clean.lastFolderUri)

        // Double-tap reset helper sanity
        assertEquals(50f, KnobMath.defaultVal(0f, 100f), 1e-3f)
    }

    @Test
    fun knobMathHandlesZeroSpanInvertedAndNonFiniteSafely() {
        // Zero-span & inverted bounds never throw IllegalArgumentException
        assertEquals(5f, KnobMath.normalize(5f, 5f, 5f).let { 5f + it }, 1e-3f)
        assertEquals(0f, KnobMath.normalize(Float.NaN, 10f, 10f), 1e-3f)
        assertEquals(0.5f, KnobMath.normalize(5f, 10f, 0f), 1e-3f)
        assertEquals(10f, KnobMath.snap(Float.POSITIVE_INFINITY, 10f, 10f, 1f), 1e-3f)
        assertEquals(50f, KnobMath.dragDeltaRaw(50f, Float.NaN, Float.POSITIVE_INFINITY, 0f, 100f), 1e-3f)
        assertEquals(50f, KnobMath.dragDeltaValue(50f, Float.NaN, 0f, 100f, 1f), 1e-3f)
        assertTrue(KnobMath.dragDeltaRaw(50f, 0f, -75f, 0f, 100f) > 90f)
        assertTrue(KnobMath.dragDeltaRaw(50f, 0f, 75f, 0f, 100f) < 10f)

        // Full untruncated CAB mic names exist
        val mics = org.opengp150.suite.protocol.BlockCatalog.CAB_MIC_NAMES
        assertEquals(4, mics.size)
        for (name in mics) {
            assertTrue("Unexpected truncated mic label: $name", name.isNotBlank() && !name.contains("..."))
        }
    }
}
