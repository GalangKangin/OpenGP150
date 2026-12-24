// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

/**
 * RFC 7612 BLE-MIDI packetizer and stream reassembler matching Rust `src/ble.rs` & `bt_proto.rs`.
 */
object BleMidiCodec {
    fun pack(rawMidi: ByteArray, maxPktLen: Int = 120): List<ByteArray> {
        if (rawMidi.isEmpty()) return emptyList()
        val mtu = maxOf(maxPktLen, 6)

        val firstByte = rawMidi[0].toInt() and 0xFF
        val lastByte = rawMidi[rawMidi.lastIndex].toInt() and 0xFF
        if (firstByte == 0xF0 && lastByte == 0xF7 && rawMidi.size >= 2) {
            val bodyLen = rawMidi.size - 2
            if (5 + bodyLen <= mtu) {
                val pkt = ByteArray(5 + bodyLen)
                pkt[0] = 0x80.toByte()
                pkt[1] = 0x80.toByte()
                pkt[2] = 0xF0.toByte()
                System.arraycopy(rawMidi, 1, pkt, 3, bodyLen)
                pkt[3 + bodyLen] = 0x80.toByte()
                pkt[4 + bodyLen] = 0xF7.toByte()
                return listOf(pkt)
            }

            val packets = mutableListOf<ByteArray>()
            val firstTake = minOf(mtu - 3, bodyLen)
            val firstPkt = ByteArray(3 + firstTake)
            firstPkt[0] = 0x80.toByte()
            firstPkt[1] = 0x80.toByte()
            firstPkt[2] = 0xF0.toByte()
            System.arraycopy(rawMidi, 1, firstPkt, 3, firstTake)
            packets.add(firstPkt)

            var pos = firstTake
            while (bodyLen - pos > mtu - 3) {
                val take = minOf(mtu - 1, bodyLen - pos)
                val cont = ByteArray(1 + take)
                cont[0] = 0x80.toByte()
                System.arraycopy(rawMidi, 1 + pos, cont, 1, take)
                packets.add(cont)
                pos += take
            }

            val rem = bodyLen - pos
            val tail = ByteArray(3 + rem)
            tail[0] = 0x80.toByte()
            if (rem > 0) {
                System.arraycopy(rawMidi, 1 + pos, tail, 1, rem)
            }
            tail[1 + rem] = 0x80.toByte()
            tail[2 + rem] = 0xF7.toByte()
            packets.add(tail)
            return packets
        }

        val pkt = ByteArray(2 + rawMidi.size)
        pkt[0] = 0x80.toByte()
        pkt[1] = 0x80.toByte()
        System.arraycopy(rawMidi, 0, pkt, 2, rawMidi.size)
        return listOf(pkt)
    }
}

/**
 * Stateful BLE-MIDI RX parser that handles fragmented SysEx notifications across ATT packets
 * AND short channel MIDI messages (Program Change `0xC0..0xCF`, Control Change `0xB0..0xBF`),
 * including continuation packets whose byte[0] is `0xF7` (without repeating the `0x80` header)
 * or timestamp bytes `0x80..0xEF` preceding MIDI status bytes.
 */
class BleMidiStreamParser {
    private val syx = mutableListOf<Byte>()
    private var inSyx = false
    private var pendingTs = false
    private var shortExpected = 0
    private val shortBuf = ByteArray(3)
    private var shortPos = 0

    fun reset() {
        syx.clear()
        inSyx = false
        pendingTs = false
        shortExpected = 0
        shortPos = 0
    }

    fun feed(
        packet: ByteArray,
        onShortMidi: (ByteArray) -> Unit = {},
        onSysEx: (ByteArray) -> Unit,
    ) {
        if (packet.isEmpty()) return
        var startIdx = 0
        val b0 = packet[0].toInt() and 0xFF
        if ((b0 and 0x80) != 0 && b0 != 0xF7) {
            // Standard BLE-MIDI header byte (bit 7 set, not EOX continuation byte)
            startIdx = 1
        }
        pendingTs = false

        for (i in startIdx until packet.size) {
            val raw = packet[i]
            val u = raw.toInt() and 0xFF
            if (u == 0xF0) {
                syx.clear()
                syx.add(raw)
                inSyx = true
                pendingTs = false
                shortExpected = 0
                shortPos = 0
            } else if (u == 0xF7) {
                if (inSyx) {
                    syx.add(raw)
                    inSyx = false
                    pendingTs = false
                    onSysEx(syx.toByteArray())
                    syx.clear()
                }
            } else if ((u and 0x80) != 0) {
                if (u >= 0xF8) {
                    // System Real-Time message (clock/active-sensing) can appear inside SysEx: ignore without aborting
                    continue
                }
                if (inSyx) {
                    // Inside SysEx, high-bit byte is either a timestamp before F7 or a preemptive status byte
                    pendingTs = true
                    continue
                }
                // Outside SysEx: RFC 7612 alternates [timestamp (bit7=1)] -> [MIDI status (bit7=1)] -> data bytes
                if (pendingTs) {
                    pendingTs = false
                    val hi = u and 0xF0
                    shortExpected = when (hi) {
                        0xC0, 0xD0 -> 2
                        0x80, 0x90, 0xA0, 0xB0, 0xE0 -> 3
                        else -> 0
                    }
                    if (shortExpected > 0) {
                        shortBuf[0] = raw
                        shortPos = 1
                    } else {
                        shortPos = 0
                    }
                } else {
                    pendingTs = true
                    // Preserve active running status across MMA timestamp bytes so subsequent data bytes decode cleanly.
                    shortPos = if (shortExpected > 0) 1 else 0
                }
            } else {
                pendingTs = false
                if (inSyx) {
                    syx.add(raw)
                    if (syx.size > 4096) {
                        reset()
                    }
                } else if (shortExpected > 0 && shortPos < shortExpected) {
                    shortBuf[shortPos++] = raw
                    if (shortPos >= shortExpected) {
                        onShortMidi(shortBuf.copyOfRange(0, shortExpected))
                        // Keep running-status readiness if multiple short messages follow
                        shortPos = 1
                    }
                }
            }
        }
    }
}
