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
 * Stateful BLE-MIDI RX parser that handles fragmented SysEx notifications across ATT packets,
 * including continuation packets whose byte[0] is `0xF7` (without repeating the `0x80` header)
 * or timestamp bytes `0x80..0xEF` preceding `0xF0` / `0xF7`.
 */
class BleMidiStreamParser {
    private val syx = mutableListOf<Byte>()
    private var inSyx = false
    private var pendingTs = false

    fun reset() {
        syx.clear()
        inSyx = false
        pendingTs = false
    }

    fun feed(packet: ByteArray, onSysEx: (ByteArray) -> Unit) {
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
            } else if (u == 0xF7) {
                if (inSyx) {
                    syx.add(raw)
                    inSyx = false
                    pendingTs = false
                    onSysEx(syx.toByteArray())
                    syx.clear()
                }
            } else if ((u and 0x80) != 0) {
                // Status/timestamp byte inside packet:
                // in RFC 7612 SysEx packets, timestamp bytes appear before F0 or F7.
                if (inSyx && u >= 0xF8) {
                    // System Real-Time message interleaved in SysEx: ignore without aborting SysEx
                    continue
                }
                pendingTs = true
            } else {
                pendingTs = false
                if (inSyx) {
                    syx.add(raw)
                    if (syx.size > 4096) {
                        reset()
                    }
                }
            }
        }
    }
}
