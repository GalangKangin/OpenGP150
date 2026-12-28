// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import java.nio.ByteBuffer
import java.nio.ByteOrder

object ProtocolConst {
    const val VID_GP150 = 0x84EF
    const val PID_GP150 = 0x0186
    const val PID_GP150_BOOTLOADER = 0x0187
    const val BLE_MIDI_SERVICE_UUID = "03B80E5A-EDE8-4B33-A751-6CE34EC4C700"
    const val BLE_MIDI_CHAR_UUID = "7772E5DB-3868-4112-A1A9-F2669D106BF3"

    const val CMD_MODE2_FW_HEAD = 0x00070
    const val CMD_MODE2_FW_SPEC = 0x00020
    const val CMD_MODE2_FW_BLOCK = 0x00030
    const val CMD_MODE2_FW_CLOSE = 0x00040
    const val CMD_MODE2_FW_VERIFY = 0x00050
    const val CMD_MODE2_FW_FINISH = 0x00060

    const val MODE2_REPLY_SUB_ACK_OK = 0x09
    const val MODE2_REPLY_SUB_ACK_OK_SUB0 = 0x08
    const val MODE2_REPLY_SUB_DATA_OK = 0x03

    const val FRAME_SIZE_DEFAULT = 0x78
    const val MAX_PAYLOAD_LEN = 0x3E80
    const val PRESET_LEN = 1128

    const val CMD_PRESET_READ = 0x33011
    const val CMD_PRESET_SAVE = 0x11020
    const val CMD_PRESET_RENAME = 0x33021
    const val CMD_FX_POWER = 0x33031
    const val CMD_FX_SELECT = 0x33032
    const val CMD_FX_PARAM = 0x33033
    const val CMD_CHAIN_ORDER = 0x33034
    const val CMD_SESSION_OPEN = 0x11070
    const val CMD_SLOTS_CAB = 0x11042
    const val CMD_SLOTS_NAM = 0x11052
    const val CMD_UPLOAD_CAB = 0x11040
    const val CMD_UPLOAD_NAM = 0x11050

    const val CMD_CUSTOM_LCD_LAYOUT = 0x330E0
    const val CMD_CUSTOM_SCENE_SYNC = 0x330E1
    const val CMD_CUSTOM_USER_FX = 0x330E2
    const val CMD_CUSTOM_SETLIST = 0x330E3
    const val CMD_CUSTOM_LOOPER = 0x330E4
    const val CMD_CUSTOM_SCENES = 0x330E5
    const val CMD_CUSTOM_BULK_XFER = 0x330E6
    const val CMD_CUSTOM_PRESET_NAMES = 0x330E7
    const val CMD_CUSTOM_MIDI_STOMP = 0x330E8
    const val CMD_CUSTOM_MIDI_CC_MAP = 0x330E9
    const val CMD_CUSTOM_SLOT_NAMES = 0x330EA
    const val CMD_CUSTOM_EXT_DIAG = 0x330EB
    const val CMD_CUSTOM_NAM_DIAG = 0x330EC
    const val CMD_CUSTOM_BT_DIAG = 0x330ED
    const val CMD_CUSTOM_MIDI_DIAG = 0x330EF
    const val CMD_CUSTOM_INFO = 0x330F0
    const val CMD_CUSTOM_TELEMETRY = 0x330F1
    const val CMD_CUSTOM_GLOBAL = 0x330F3
    const val CMD_CUSTOM_TUNER = 0x330F4
    const val CMD_CUSTOM_DRUM = 0x330F5
    const val CMD_CUSTOM_CTRL_MAP = 0x330F6
    const val CMD_CUSTOM_FACTORY_RESET = 0x330F7
    const val CMD_CUSTOM_AUDIO_CFG = 0x330F9
    const val CMD_CUSTOM_WHITEBOX = 0x330FA
    const val CMD_CUSTOM_SLOT_ROUTES = 0x330FB
}

object Crc {
    fun crc8(data: ByteArray, from: Int = 0, to: Int = data.size): Int {
        var crc = 0
        for (i in from until to) {
            crc = crc xor (data[i].toInt() and 0xFF)
            repeat(8) {
                crc = if ((crc and 0x80) != 0) {
                    ((crc shl 1) xor 0x31) and 0xFF
                } else {
                    (crc shl 1) and 0xFF
                }
            }
        }
        return crc
    }

    fun crc16Modbus(data: ByteArray, from: Int = 0, to: Int = data.size): Int {
        var crc = 0xFFFF
        for (i in from until to) {
            crc = crc xor (data[i].toInt() and 0xFF)
            repeat(8) {
                crc = if ((crc and 1) != 0) (crc ushr 1) xor 0xA001 else (crc ushr 1)
            }
        }
        return crc and 0xFFFF
    }
}

sealed class RxEvent {
    data class Packet(val sub: Int, val cmd: Int, val body: ByteArray) : RxEvent()
    data class Ack(val tag: Int, val ok: Boolean) : RxEvent()
    data class Control(
        val kind: Int,
        val flags: Int = 0,
        val msgId: Int = 0,
        val startSeq: Int = 0,
    ) : RxEvent()
}

object SysExFramer {
    fun toSysEx(frame: ByteArray): ByteArray {
        require(frame.size >= 8) { "frame must be >= 8 bytes" }
        val bodyBytes = frame.size - 8
        val out = ByteArray(10 + bodyBytes * 2)
        out[0] = 0xF0.toByte()
        out[1] = frame[0]
        // out[2] = crc8(out[3..before_F7]) & 0x7F
        System.arraycopy(frame, 2, out, 3, 6)
        var pos = 9
        for (i in 8 until frame.size) {
            val b = frame[i].toInt() and 0xFF
            out[pos++] = ((b ushr 4) and 0x0F).toByte()
            out[pos++] = (b and 0x0F).toByte()
        }
        out[2] = (Crc.crc8(out, 3, pos) and 0x7F).toByte()
        out[pos] = 0xF7.toByte()
        return out
    }

    fun fromSysEx(sysex: ByteArray): ByteArray {
        require(sysex.size >= 10 && sysex[0] == 0xF0.toByte() && sysex.last() == 0xF7.toByte()) {
            "Invalid SysEx delimiters or length"
        }
        val isControl = sysex[3].toInt() == 0 && sysex[4].toInt() == 0
        val expectedCrc = Crc.crc8(sysex, 3, sysex.size - 1) and 0x7F
        require((sysex[2].toInt() and 0xFF) == expectedCrc) {
            "SysEx CRC mismatch"
        }
        if (isControl) {
            return sysex.copyOfRange(1, sysex.size - 1)
        }
        require((sysex.size and 1) == 0) { "Odd nibble SysEx length" }
        val dataBytes = (sysex.size - 10) / 2
        val out = ByteArray(8 + dataBytes)
        System.arraycopy(sysex, 1, out, 0, 8)
        var p = 8
        var i = 9
        while (i + 1 < sysex.size - 1) {
            val hi = sysex[i].toInt() and 0xFF
            val lo = sysex[i + 1].toInt() and 0xFF
            require(hi <= 0x0F && lo <= 0x0F) { "Invalid SysEx nibble" }
            out[p++] = ((hi shl 4) or lo).toByte()
            i += 2
        }
        return out
    }

    fun buildCommandFrames(
        sub: Int,
        cmd: Int,
        payload: ByteArray,
        tag: Int,
        frameSize: Int = ProtocolConst.FRAME_SIZE_DEFAULT,
    ): List<ByteArray> {
        val declaredLen = payload.size + 4
        val msg = ByteArray(8 + payload.size)
        msg[0] = 0x01
        msg[2] = (declaredLen and 0xFF).toByte()
        msg[3] = ((declaredLen ushr 8) and 0xFF).toByte()
        msg[4] = (sub and 0xFF).toByte()
        msg[5] = ((cmd ushr 16) and 0xFF).toByte()
        msg[6] = (cmd and 0xFF).toByte()
        msg[7] = ((cmd ushr 8) and 0xFF).toByte()
        System.arraycopy(payload, 0, msg, 8, payload.size)
        msg[1] = Crc.crc8(msg, 4, msg.size).toByte()

        val totalLen = msg.size
        val chunks = mutableListOf<ByteArray>()
        var seq = 0
        var offset = 0
        while (offset < totalLen) {
            val take = minOf(frameSize, totalLen - offset)
            val frame = ByteArray(8 + take)
            frame[0] = 0x7F
            frame[2] = (totalLen and 0x7F).toByte()
            frame[3] = ((totalLen ushr 7) and 0x7F).toByte()
            frame[4] = (offset and 0x7F).toByte()
            frame[5] = ((offset ushr 7) and 0x7F).toByte()
            frame[6] = (tag and 0x7F).toByte()
            frame[7] = (seq and 0x7F).toByte()
            System.arraycopy(msg, offset, frame, 8, take)
            frame[1] = (Crc.crc8(frame, 2, frame.size) and 0x7F).toByte()
            chunks.add(toSysEx(frame))
            seq++
            offset += take
        }
        return chunks
    }

    fun buildAckSysEx(tag: Int): ByteArray {
        val frame = ByteArray(8)
        frame[0] = 0x7F
        frame[6] = (tag and 0x7F).toByte()
        frame[1] = (Crc.crc8(frame, 2, frame.size) and 0x7F).toByte()
        return toSysEx(frame)
    }

    fun buildSynSysEx(flags: Int = 0x02): ByteArray {
        val frame = ByteArray(8)
        frame[0] = 0x7F
        frame[4] = 0x01
        frame[5] = (flags and 0x7F).toByte()
        frame[1] = (Crc.crc8(frame, 2, frame.size) and 0x7F).toByte()
        return toSysEx(frame)
    }

    fun buildSynAckSysEx(flags: Int = 0x02): ByteArray {
        val frame = ByteArray(8)
        frame[0] = 0x7F
        frame[4] = 0x02
        frame[5] = (flags and 0x7F).toByte()
        frame[1] = (Crc.crc8(frame, 2, frame.size) and 0x7F).toByte()
        return toSysEx(frame)
    }
}

class SysExParser {
    private data class Assembly(val buf: ByteArray, val filled: BooleanArray) {
        fun isComplete(): Boolean = filled.all { it }
    }

    private val assemblies = mutableMapOf<Int, Assembly>()
    var lastPacketTag: Int = 0
        private set

    fun receive(sysex: ByteArray): RxEvent? {
        val frame = SysExFramer.fromSysEx(sysex)
        val totalLen = (frame[2].toInt() and 0x7F) or ((frame[3].toInt() and 0x7F) shl 7)
        val offset = (frame[4].toInt() and 0x7F) or ((frame[5].toInt() and 0x7F) shl 7)
        val tag = frame[6].toInt() and 0x7F
        if (totalLen == 0) {
            val kind = frame[4].toInt() and 0xFF
            val flags = frame[5].toInt() and 0xFF
            return when (kind) {
                0x00 -> RxEvent.Ack(tag = tag, ok = flags == 0)
                0x01, 0x02 -> RxEvent.Control(kind = kind, flags = flags)
                0x03 -> RxEvent.Control(kind = kind, msgId = tag, startSeq = flags)
                else -> RxEvent.Control(kind = kind, flags = flags, msgId = tag)
            }
        }
        val asm = assemblies.getOrPut(tag) { Assembly(ByteArray(totalLen), BooleanArray(totalLen)) }
        val payloadLen = frame.size - 8
        for (i in 0 until payloadLen) {
            val pos = offset + i
            if (pos in 0 until totalLen) {
                asm.buf[pos] = frame[8 + i]
                asm.filled[pos] = true
            }
        }
        if (!asm.isComplete()) return null
        assemblies.remove(tag)
        val msg = asm.buf
        if (msg.size < 8) return null
        val flags = msg[0].toInt() and 0xFF
        val expectedCrc = msg[1].toInt() and 0xFF
        if ((flags and 1) != 0) {
            val actual = Crc.crc8(msg, 4, msg.size)
            require(actual == expectedCrc) { "Inner CRC mismatch" }
        }
        val sub = msg[4].toInt() and 0xFF
        val cmd = ((msg[5].toInt() and 0xFF) shl 16) or
            ((msg[7].toInt() and 0xFF) shl 8) or
            (msg[6].toInt() and 0xFF)
        lastPacketTag = tag
        return RxEvent.Packet(sub = sub, cmd = cmd, body = msg.copyOfRange(8, msg.size))
    }
}

object UsbMidiPackets {
    /** Wraps raw SysEx or short MIDI bytes into 4-byte USB-MIDI 1.0 Event Packets (Cable 0). */
    fun packSysEx(sysex: ByteArray): ByteArray {
        val pkts = mutableListOf<Byte>()
        var idx = 0
        while (idx < sysex.size) {
            val rem = sysex.size - idx
            when {
                rem > 3 -> {
                    pkts.add(0x04); pkts.add(sysex[idx]); pkts.add(sysex[idx + 1]); pkts.add(sysex[idx + 2])
                    idx += 3
                }
                rem == 3 -> {
                    pkts.add(0x07); pkts.add(sysex[idx]); pkts.add(sysex[idx + 1]); pkts.add(sysex[idx + 2])
                    idx += 3
                }
                rem == 2 -> {
                    pkts.add(0x06); pkts.add(sysex[idx]); pkts.add(sysex[idx + 1]); pkts.add(0)
                    idx += 2
                }
                else -> {
                    pkts.add(0x05); pkts.add(sysex[idx]); pkts.add(0); pkts.add(0)
                    idx += 1
                }
            }
        }
        return pkts.toByteArray()
    }

    fun packShort(msg: ByteArray): ByteArray {
        if (msg.isEmpty()) return ByteArray(0)
        val st = msg[0].toInt() and 0xFF
        val cin = if (st >= 0xF8) 0x0F else (st ushr 4)
        val b1 = msg[0]
        val b2 = if (msg.size >= 2) msg[1] else 0
        val b3 = if (msg.size >= 3) msg[2] else 0
        return byteArrayOf(cin.toByte(), b1, b2, b3)
    }

    fun extractBytes(usbPacket: ByteArray, count: Int): ByteArray {
        val out = mutableListOf<Byte>()
        var i = 0
        while (i + 3 < count && i + 3 < usbPacket.size) {
            val cin = usbPacket[i].toInt() and 0x0F
            val len = when (cin) {
                0x5, 0xF -> 1
                0x2, 0x6, 0xC, 0xD -> 2
                0x3, 0x4, 0x7, 0x8, 0x9, 0xA, 0xB, 0xE -> 3
                else -> 0
            }
            for (k in 1..len) out.add(usbPacket[i + k])
            i += 4
        }
        return out.toByteArray()
    }
}

internal fun leU16(buf: ByteArray, off: Int): Int =
    (buf[off].toInt() and 0xFF) or ((buf[off + 1].toInt() and 0xFF) shl 8)

internal fun leU32(buf: ByteArray, off: Int): Long =
    (buf[off].toLong() and 0xFF) or
        ((buf[off + 1].toLong() and 0xFF) shl 8) or
        ((buf[off + 2].toLong() and 0xFF) shl 16) or
        ((buf[off + 3].toLong() and 0xFF) shl 24)

internal fun beU32(buf: ByteArray, off: Int): Long =
    ((buf[off].toLong() and 0xFF) shl 24) or
        ((buf[off + 1].toLong() and 0xFF) shl 16) or
        ((buf[off + 2].toLong() and 0xFF) shl 8) or
        (buf[off + 3].toLong() and 0xFF)

internal fun leF32(buf: ByteArray, off: Int): Float =
    ByteBuffer.wrap(buf, off, 4).order(ByteOrder.LITTLE_ENDIAN).float
