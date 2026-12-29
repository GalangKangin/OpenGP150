// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Base64
import java.util.zip.CRC32

/**
 * Portable `.ogp` preset bundle & compact `OGP1:` share-code codec matching
 * `crates/opengp150-core/src/ogp_bundle.rs` byte-for-byte.
 */
data class OgpSharePayload(
    val version: Int = 1,
    val preset: ByteArray,
    val ctrlMap: PresetControlMap,
    val midiCfg: PresetMidiConfig,
    val scenesBytes: ByteArray = PresetScenesWire.defaultEncoded(preset),
    val sceneLedColors: List<Int> = listOf(2, 3, 5, 6),
) {
    fun presetName(): String {
        if (preset.size < 0x3C) return ""
        val slice = preset.copyOfRange(0x2C, 0x3C)
        val end = slice.indexOfFirst { it.toInt() == 0 }.let { if (it < 0) 16 else it }
        return String(slice, 0, end, Charsets.UTF_8).trim()
    }

    fun requiredAssets(): Pair<List<Int>, List<Int>> {
        if (preset.size < 0x84 + 12 * 0x44) return emptyList<Int>() to emptyList()
        val nams = mutableListOf<Int>()
        val irs = mutableListOf<Int>()
        val bb = ByteBuffer.wrap(preset).order(ByteOrder.LITTLE_ENDIAN)
        for (slot in 0 until 12) {
            val base = 0x84 + slot * 0x44
            val eid = bb.getInt(base + 4)
            if (eid == 0 || (eid ushr 24) == 0xFF) continue
            val cat = (eid ushr 16) and 0xFF
            if (cat == 3) {
                val v = bb.getFloat(base + 8 + 6 * 4)
                val idx = if (v.isFinite()) (v + 0.5f).toInt() else 0
                if (idx in 1..BlockCatalog.NAM_BANK && idx !in nams) nams.add(idx)
            } else if (cat == 6) {
                // CAB_IR_SLOT_PARAM_IDX = 3
                val v = bb.getFloat(base + 8 + 3 * 4)
                val idx = if (v.isFinite()) (v + 0.5f).toInt() else 0
                if (idx in 1..10 && idx !in irs) irs.add(idx)
            }
        }
        return nams to irs
    }

    fun checkMissingAssets(namOccupied: BooleanArray, irOccupied: BooleanArray): List<String> {
        val (nams, irs) = requiredAssets()
        val missing = mutableListOf<String>()
        for (s in nams) {
            if (s - 1 >= namOccupied.size || !namOccupied[s - 1]) {
                missing.add("NAM Slot $s is empty (load in Vault)")
            }
        }
        for (s in irs) {
            if (s - 1 >= irOccupied.size || !irOccupied[s - 1]) {
                missing.add("Cab IR Slot $s is empty (load in Vault)")
            }
        }
        return missing
    }

    fun toBytes(): ByteArray {
        val ctrl = ctrlMap.encode()
        val midi = midiCfg.encode()
        val sc = scenesBytes
        require(sc.size == PRESET_SCENES_WIRE_LEN) { "scenesBytes must be $PRESET_SCENES_WIRE_LEN B" }
        val bodyLen = 1 + 4 + PRESET_LEN + ctrl.size + midi.size + sc.size
        val raw = ByteArray(bodyLen + 4)
        var off = 0
        raw[off++] = version.toByte()
        for (i in 0 until 4) raw[off++] = sceneLedColors.getOrElse(i) { 2 }.coerceIn(0, GlobalSettings.FS_LED_MAX).toByte()
        System.arraycopy(preset, 0, raw, off, PRESET_LEN); off += PRESET_LEN
        System.arraycopy(ctrl, 0, raw, off, ctrl.size); off += ctrl.size
        System.arraycopy(midi, 0, raw, off, midi.size); off += midi.size
        System.arraycopy(sc, 0, raw, off, sc.size); off += sc.size
        val crc = crc32Ieee(raw, 0, bodyLen)
        raw[off] = (crc and 0xFF).toByte()
        raw[off + 1] = ((crc ushr 8) and 0xFF).toByte()
        raw[off + 2] = ((crc ushr 16) and 0xFF).toByte()
        raw[off + 3] = ((crc ushr 24) and 0xFF).toByte()
        return raw
    }

    fun encodeShareCode(): String =
        SHARE_PREFIX + Base64.getUrlEncoder().withoutPadding().encodeToString(toBytes())

    override fun equals(other: Any?): Boolean =
        other is OgpSharePayload && version == other.version && preset.contentEquals(other.preset) &&
            ctrlMap == other.ctrlMap && midiCfg == other.midiCfg &&
            scenesBytes.contentEquals(other.scenesBytes) && sceneLedColors == other.sceneLedColors

    override fun hashCode(): Int = preset.contentHashCode() * 31 + ctrlMap.hashCode()

    companion object {
        const val SHARE_PREFIX = "OGP1:"
        const val PRESET_LEN = 0x468
        const val PRESET_SCENES_WIRE_LEN = 580

        fun crc32Ieee(data: ByteArray, off: Int = 0, len: Int = data.size - off): Long {
            val c = CRC32()
            c.update(data, off, len)
            return c.value
        }

        fun decodeShareCode(code: String): Result<OgpSharePayload> = runCatching {
            val trimmed = code.trim()
            require(trimmed.startsWith(SHARE_PREFIX)) { "Share code must start with OGP1:" }
            val b64 = trimmed.removePrefix(SHARE_PREFIX).filterNot { it.isWhitespace() || it == '=' }
            val raw = Base64.getUrlDecoder().decode(b64)
            fromBytes(raw).getOrThrow()
        }

        fun fromBytes(raw: ByteArray): Result<OgpSharePayload> = runCatching {
            val expectedLen = 1 + 4 + PRESET_LEN + PresetControlMap.WIRE_LEN +
                PresetMidiConfig.WIRE_LEN + PRESET_SCENES_WIRE_LEN + 4
            require(raw.size == expectedLen) { "Invalid OGP payload length (${raw.size} != $expectedLen)" }
            val bodyLen = raw.size - 4
            val stored = (raw[bodyLen].toLong() and 0xFFL) or
                ((raw[bodyLen + 1].toLong() and 0xFFL) shl 8) or
                ((raw[bodyLen + 2].toLong() and 0xFFL) shl 16) or
                ((raw[bodyLen + 3].toLong() and 0xFFL) shl 24)
            require(crc32Ieee(raw, 0, bodyLen) == stored) { "OGP CRC32 mismatch" }
            val version = raw[0].toInt() and 0xFF
            require(version == 1) { "Unsupported OGP version $version" }
            var off = 1
            val leds = List(4) { i -> (raw[off + i].toInt() and 0xFF).coerceIn(0, GlobalSettings.FS_LED_MAX) }
            off += 4
            val preset = raw.copyOfRange(off, off + PRESET_LEN); off += PRESET_LEN
            val ctrl = PresetControlMap.decode(raw.copyOfRange(off, off + PresetControlMap.WIRE_LEN))
                ?: error("Invalid EXP/CTRL map")
            off += PresetControlMap.WIRE_LEN
            val midi = PresetMidiConfig.decode(raw.copyOfRange(off, off + PresetMidiConfig.WIRE_LEN))
                ?: error("Invalid MIDI/Stomp config")
            off += PresetMidiConfig.WIRE_LEN
            val sc = raw.copyOfRange(off, off + PRESET_SCENES_WIRE_LEN)
            OgpSharePayload(version, preset, ctrl, midi, sc, leds)
        }
    }
}
