// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ProtocolTest {
    @Test
    fun globalSettingsRoundtripAndLegacy34ByteMigration() {
        val g = GlobalSettings(
            outputVol = 72,
            extJackMode = 2, // TRS MIDI
            midiInSource = 0, // TRS IN
            footswitchMode = 1, // Stomp
            eqEnabled = true,
            eqPost = false,
            eqLowCutHz = 80,
            eqHighCutHz = 12000,
            eqBandTypes = 1,
            eqBands = listOf(
                GlobalEqBand(120, 45, 10),
                GlobalEqBand(450, -30, 16),
                GlobalEqBand(1800, 60, 22),
                GlobalEqBand(6000, -25, 9),
            ),
            expTarget = 7, // Whammy
            midiTxFeedback = false,
            midiClockSync = false,
            globalCcVol = 7,
            globalCcGain = 14,
            globalCcStompMode = 85,
        )
        val wire = g.encode()
        assertEquals(64, wire.size)
        assertEquals(g, GlobalSettings.decode(wire))
        assertEquals(0, GlobalSettings().cpuMode)

        // Legacy 34-byte flash payload where byte[9] == 0 meant USB should migrate to All (3)
        val legacy = wire.copyOfRange(0, 34)
        legacy[9] = 0
        legacy[12] = 4
        legacy[13] = (-3).toByte()
        legacy[14] = 2
        val dec = GlobalSettings.decode(legacy)
        assertNotNull(dec)
        assertEquals(3, dec!!.midiInSource)
        assertTrue(dec.midiTxFeedback)
        assertTrue(dec.midiClockSync)
        assertEquals(0xFF, dec.globalCcVol)
        assertEquals(40, dec.eqBands[0].gainDb10)
        assertEquals(-30, dec.eqBands[2].gainDb10)
        assertEquals(20, dec.eqBands[3].gainDb10)
    }

    @Test
    fun presetMidiConfigCrc16Roundtrip() {
        val cfg = PresetMidiConfig(
            stomps = List(12) { idx ->
                StompAssign(
                    enabled = idx < 3,
                    triggerKind = if (idx < 2) 0 else 1,
                    midiCh = if (idx == 2) 4 else 0,
                    triggerNum = 20 + idx,
                    behavior = idx % 3,
                    ledColor = idx % 7,
                    targets = listOf(
                        StompTarget(kind = 1, slot = idx.coerceAtMost(11), invert = idx % 2 == 1),
                        StompTarget(),
                        StompTarget(),
                    ),
                )
            },
            ccMaps = List(12) { idx ->
                MidiCcParamMap(
                    enabled = idx == 0,
                    ccNum = 16 + idx,
                    ccLsb = if (idx == 0) 48 else 0xFF,
                    blockSlot = 4,
                    paramIdx = 2,
                    minPct = 10,
                    maxPct = 90,
                    curve = 1,
                    invert = true,
                    mode = 0,
                )
            },
        )
        val wire = cfg.encode()
        assertEquals(PresetMidiConfig.WIRE_LEN, wire.size)
        val decoded = PresetMidiConfig.decode(wire)
        assertEquals(cfg, decoded)

        // Corrupt 1 byte -> must fail CRC
        wire[10] = (wire[10].toInt() xor 0x55).toByte()
        assertEquals(null, PresetMidiConfig.decode(wire))
    }

    @Test
    fun sysexCommandFramingAndUsbPacketPackingRoundtrip() {
        val frames = SysExFramer.buildCommandFrames(
            sub = 3,
            cmd = ProtocolConst.CMD_CUSTOM_GLOBAL,
            payload = byteArrayOf(0x00),
            tag = 7,
        )
        assertEquals(1, frames.size)
        val usbPkts = UsbMidiPackets.packSysEx(frames[0])
        assertTrue(usbPkts.isNotEmpty() && usbPkts.size % 4 == 0)
        val unpacked = UsbMidiPackets.extractBytes(usbPkts, usbPkts.size)
        assertArrayEquals(frames[0], unpacked)

        val parser = SysExParser()
        val ev = parser.receive(unpacked)
        assertTrue(ev is RxEvent.Packet)
        val pkt = ev as RxEvent.Packet
        assertEquals(3, pkt.sub)
        assertEquals(ProtocolConst.CMD_CUSTOM_GLOBAL, pkt.cmd)
        assertArrayEquals(byteArrayOf(0x00), pkt.body)
    }

    @Test
    fun midiDiagSnapshotDecode36Bytes() {
        val raw = ByteArray(MidiDiagSnapshot.WIRE_LEN)
        raw[0] = 5; raw[4] = 2; raw[8] = 9; raw[12] = 3
        raw[16] = 2 // BLE
        raw[17] = 0xB0.toByte(); raw[18] = 24; raw[19] = 127
        raw[20] = 0; raw[21] = 3; raw[22] = 2; raw[23] = 1
        raw[24] = 0x05; raw[25] = 0x00
        raw[26] = 128.toByte(); raw[27] = 0
        raw[28] = 1
        raw[29] = 0
        val diag = MidiDiagSnapshot.decode(raw)
        assertNotNull(diag)
        assertEquals(5L, diag!!.usbMidiRx)
        assertEquals(2L, diag.bleMidiRx)
        assertEquals(9L, diag.trsMidiRx)
        assertEquals(2, diag.jackMode)
        assertEquals(1, diag.footswitchMode)
        assertEquals(5, diag.stompActiveMask)
        assertEquals(128, diag.clockBpm)
    }

    @Test
    fun bleMidiCodecPackAndStreamReassemblyRoundtrip() {
        val frames = SysExFramer.buildCommandFrames(
            sub = 3,
            cmd = ProtocolConst.CMD_PRESET_READ,
            payload = ByteArray(140) { (it and 0x7F).toByte() },
            tag = 9,
            frameSize = 0x78,
        )
        assertTrue(frames.isNotEmpty())
        val parser = SysExParser()
        val bleParser = BleMidiStreamParser()
        var decoded: RxEvent.Packet? = null
        for (mtuCap in listOf(20, 120)) {
            bleParser.reset()
            decoded = null
            for (sysex in frames) {
                val blePkts = BleMidiCodec.pack(sysex, maxPktLen = mtuCap)
                assertTrue(blePkts.all { it.size <= mtuCap })
                for (pkt in blePkts) {
                    bleParser.feed(pkt) { reassembled ->
                        val ev = parser.receive(reassembled)
                        if (ev is RxEvent.Packet) decoded = ev
                    }
                }
            }
            assertNotNull(decoded)
            assertEquals(ProtocolConst.CMD_PRESET_READ, decoded!!.cmd)
        }

        // Also verify continuation packet whose byte[0] is 0xF7 directly
        bleParser.reset()
        var gotEox = false
        val body = ByteArray(25) { (it + 1).toByte() }
        val rawSysex = byteArrayOf(0xF0.toByte()) + body + byteArrayOf(0xF7.toByte())
        bleParser.feed(byteArrayOf(0x80.toByte(), 0x80.toByte(), 0xF0.toByte()) + body.copyOfRange(0, 17)) {
            gotEox = true
        }
        assertTrue(!gotEox)
        bleParser.feed(body.copyOfRange(17, 25)) { gotEox = true }
        assertTrue(!gotEox)
        bleParser.feed(byteArrayOf(0xF7.toByte())) { reassembled ->
            assertArrayEquals(rawSysex, reassembled)
            gotEox = true
        }
        assertTrue(gotEox)
    }
}
