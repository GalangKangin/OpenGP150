// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite

import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengp150.suite.protocol.ExpMorphTarget
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.protocol.OgpSharePayload
import org.opengp150.suite.protocol.PresetControlMap
import org.opengp150.suite.protocol.PresetMidiConfig
import org.opengp150.suite.protocol.SongEntry

class OgpBundleTest {
    @Test
    fun globalSettingsV80AndTrimWizardRoundTrip() {
        val g = GlobalSettings(
            inputLevelDb = -3,
            footswitchMode = 4,
            reampDryMonitor = true,
            presetSpillover = true,
            exp1AutoEngageMode = 1,
            exp2AutoEngageMode = 2,
            expDisengageDelay10Ms = 45,
            expAutoDeadzone = 8,
            activeSetlistIdx = 3,
            activeSongIdx = 12,
            setlistInCycle = true,
            drumPhonesOnly = true,
            looperBarSync = true,
            drumTone = 72,
        )
        val wire = g.encode()
        assertEquals(80, wire.size)
        val dec = GlobalSettings.decode(wire)!!
        assertEquals(g, dec)
        // Hot signal (0.99 linear ~ -0.1 dBFS) should recommend ~-6 dB lower trim
        assertTrue(GlobalSettings.recommendInputTrimDb(0.99f, 0) <= -5)
        // Very quiet signal (<0.001) leaves trim untouched
        assertEquals(-3, GlobalSettings.recommendInputTrimDb(0.0005f, -3))
    }

    @Test
    fun expMorphAndOgpShareCodeRoundTripAndCrcRejection() {
        val ctrl = PresetControlMap(
            exp1AMorph = listOf(
                ExpMorphTarget(slot = 11, param = 0, minTenths = 0, maxTenths = 1000, curve = 1, enabled = true),
                ExpMorphTarget(slot = 9, param = 0, minTenths = 100, maxTenths = 600, curve = 2, enabled = true),
                ExpMorphTarget(),
                ExpMorphTarget(),
            ),
        )
        val wireCtrl = ctrl.encode()
        assertEquals(84, wireCtrl.size)
        assertEquals(ctrl, PresetControlMap.decode(wireCtrl))

        // SongEntry roundtrip
        val song = SongEntry(name = "Opening Riff", presetIdx = 2, defaultScene = 1, bpmTenths = 1280)
        val sb = ByteArray(SongEntry.WIRE_LEN)
        song.encodeTo(sb, 0)
        assertEquals(song, SongEntry.decodeFrom(sb, 0))

        // Build preset referencing NAM slot 5 and IR slot 3
        val preset = ByteArray(OgpSharePayload.PRESET_LEN)
        "TestBundle".toByteArray().copyInto(preset, 0)
        val bb = ByteBuffer.wrap(preset).order(ByteOrder.LITTLE_ENDIAN)
        bb.putInt(0x84 + 3 * 0x44, 0x00030001) // NAM cat 3
        bb.putFloat(0x84 + 3 * 0x44 + 8 + 6 * 4, 5.0f)
        bb.putInt(0x84 + 6 * 0x44, 0x00060001) // CAB cat 6
        bb.putFloat(0x84 + 6 * 0x44 + 8, 3.0f)

        val payload = OgpSharePayload(
            version = 1,
            preset = preset,
            ctrlMap = ctrl,
            midiCfg = PresetMidiConfig(),
            scenesBytes = ByteArray(OgpSharePayload.PRESET_SCENES_WIRE_LEN),
            sceneLedColors = listOf(2, 3, 5, 6),
        )
        val code = payload.encodeShareCode()
        assertTrue(code.startsWith("OGP1:"))
        val dec = OgpSharePayload.decodeShareCode(code).getOrThrow()
        assertEquals(payload, dec)
        val missing = dec.checkMissingAssets(BooleanArray(20), BooleanArray(20))
        assertEquals(2, missing.size)

        // Flip 1 character -> CRC mismatch must fail
        val bad = code.dropLast(1) + if (code.last() == 'A') 'B' else 'A'
        assertTrue(OgpSharePayload.decodeShareCode(bad).isFailure)
    }
}
