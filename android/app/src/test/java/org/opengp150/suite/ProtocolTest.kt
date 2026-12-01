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
            midiTxFeedback = false,
            midiClockSync = false,
            globalCcVol = 7,
            globalCcGain = 14,
            globalCcStompMode = 85,
        )
        val wire = g.encode()
        assertEquals(40, wire.size)
        assertEquals(g, GlobalSettings.decode(wire))

        // Legacy 34-byte flash payload where byte[9] == 0 meant USB should migrate to All (3)
        val legacy = wire.copyOfRange(0, 34)
        legacy[9] = 0
        val dec = GlobalSettings.decode(legacy)
        assertNotNull(dec)
        assertEquals(3, dec!!.midiInSource)
        assertTrue(dec.midiTxFeedback)
        assertTrue(dec.midiClockSync)
        assertEquals(0xFF, dec.globalCcVol)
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
}
