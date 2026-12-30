// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.transport

import android.content.Context
import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbEndpoint
import android.hardware.usb.UsbInterface
import android.hardware.usb.UsbManager
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.opengp150.suite.protocol.AssetPrep
import org.opengp150.suite.protocol.BlockCatalog
import org.opengp150.suite.protocol.BulkLinkAdapter
import org.opengp150.suite.protocol.BulkStatus
import org.opengp150.suite.protocol.BulkTarget
import org.opengp150.suite.protocol.BulkTransferRunner
import org.opengp150.suite.protocol.CmdBuilders
import org.opengp150.suite.protocol.CustomFwInfoSnapshot
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.protocol.MidiCcParamMap
import org.opengp150.suite.protocol.MidiDiagSnapshot
import org.opengp150.suite.protocol.MidiLearnState
import org.opengp150.suite.protocol.PresetSnapshot
import org.opengp150.suite.protocol.ProtocolConst
import org.opengp150.suite.protocol.RxEvent
import org.opengp150.suite.protocol.StompAssign
import org.opengp150.suite.protocol.SysExFramer
import org.opengp150.suite.protocol.SysExParser
import org.opengp150.suite.protocol.TelemetrySnapshot
import org.opengp150.suite.protocol.TunerState
import org.opengp150.suite.protocol.UsbMidiPackets

class UsbMidiTransport private constructor(
    private val conn: UsbDeviceConnection,
    private val iface: UsbInterface,
    private val epOut: UsbEndpoint,
    private val epIn: UsbEndpoint,
    override val label: String,
    override val isBootloaderMode: Boolean = false,
) : Gp150Transport {

    override val kind: TransportKind = TransportKind.USB_OTG
    @Volatile
    override var isConnected: Boolean = true
        private set
    @Volatile
    override var onHardwarePresetChanged: ((Int) -> Unit)? = null
    @Volatile
    override var onSceneSync: ((org.opengp150.suite.protocol.SceneSyncEvent) -> Unit)? = null

    private val ioMutex = Mutex()
    private val parser = SysExParser()
    private var nextTag = 1

    private suspend fun exchangeEvent(
        sub: Int,
        cmd: Int,
        payload: ByteArray,
        expectReply: Boolean = true,
        waitAck: Boolean = false,
        timeoutMs: Int = 1800,
        onTxProgress: ((sent: Int, total: Int) -> Unit)? = null,
    ): RxEvent? = withContext(Dispatchers.IO) {
        ioMutex.withLock {
            val tag = nextTag
            nextTag = (nextTag % 127) + 1
            val frames = SysExFramer.buildCommandFrames(sub, cmd, payload, tag)
            for ((idx, f) in frames.withIndex()) {
                val pkts = UsbMidiPackets.packSysEx(f)
                val txBytes = conn.bulkTransfer(epOut, pkts, pkts.size, 800)
                if (txBytes < 0) return@withLock null
                onTxProgress?.invoke(idx + 1, frames.size)
            }
            if (!expectReply && !waitAck) return@withLock null
            val rxBuf = ByteArray(maxOf(epIn.maxPacketSize, 512))
            val syx = mutableListOf<Byte>()
            var inSyx = false
            val deadline = System.currentTimeMillis() + timeoutMs
            while (System.currentTimeMillis() < deadline) {
                val n = conn.bulkTransfer(epIn, rxBuf, rxBuf.size, 150)
                if (n <= 0) continue
                val bytes = UsbMidiPackets.extractBytes(rxBuf, n)
                for (b in bytes) {
                    val u = b.toInt() and 0xFF
                    if (u == 0xF0) {
                        syx.clear()
                        syx.add(b)
                        inSyx = true
                    } else if (inSyx) {
                        if (syx.size < MAX_SYSEX_LEN) {
                            syx.add(b)
                        } else {
                            syx.clear()
                            inSyx = false
                            continue
                        }
                        if (u == 0xF7) {
                            inSyx = false
                            val ev = runCatching { parser.receive(syx.toByteArray()) }.getOrNull()
                            if (ev is RxEvent.Packet && ev.cmd == ProtocolConst.CMD_CUSTOM_SCENE_SYNC) {
                                if (expectReply && cmd == ProtocolConst.CMD_CUSTOM_SCENE_SYNC) {
                                    return@withLock ev
                                }
                                org.opengp150.suite.protocol.SceneSyncEvent.decode(ev.body)?.let { syncEv ->
                                    onSceneSync?.invoke(syncEv)
                                }
                                continue
                            }
                            if (expectReply && ev is RxEvent.Packet && ev.cmd == cmd) {
                                return@withLock ev
                            }
                            if (!expectReply && waitAck && ev is RxEvent.Ack && (ev.tag == tag || ev.tag == 0)) {
                                return@withLock ev
                            }
                        }
                    }
                }
            }
            null
        }
    }

    private suspend fun exchange(
        sub: Int,
        cmd: Int,
        payload: ByteArray,
        expectReply: Boolean = true,
        timeoutMs: Int = 1800,
        onTxProgress: ((sent: Int, total: Int) -> Unit)? = null,
    ): RxEvent.Packet? = exchangeEvent(
        sub, cmd, payload, expectReply = expectReply, waitAck = false, timeoutMs = timeoutMs, onTxProgress = onTxProgress,
    ) as? RxEvent.Packet

    internal suspend fun exchangeRawPacket(
        sub: Int,
        cmd: Int,
        payload: ByteArray,
        expectReply: Boolean = true,
        timeoutMs: Int = 8000,
    ): RxEvent.Packet? = exchange(
        sub = sub,
        cmd = cmd,
        payload = payload,
        expectReply = expectReply,
        timeoutMs = timeoutMs,
    )

    private fun bytesToHex(data: ByteArray, maxLen: Int = 24): String {
        val n = minOf(data.size, maxLen)
        val sb = StringBuilder(n * 3)
        for (i in 0 until n) {
            if (i > 0) sb.append(' ')
            sb.append("%02X".format(data[i].toInt() and 0xFF))
        }
        if (data.size > n) sb.append("...")
        return sb.toString()
    }

    private fun sendRawSysExLocked(sysex: ByteArray): Int {
        val pkts = UsbMidiPackets.packSysEx(sysex)
        return conn.bulkTransfer(epOut, pkts, pkts.size, 800)
    }

    /** Drains stale IN packets and performs desktop-parity Mode 2 `SYN` / `SYN-ACK` handshake. */
    internal suspend fun mode2Handshake(timeoutMs: Int = 1200): String = withContext(Dispatchers.IO) {
        ioMutex.withLock {
            val rxBuf = ByteArray(maxOf(epIn.maxPacketSize, 512))
            // Drain stale USB IN packets before starting Mode 2 handshake.
            while (conn.bulkTransfer(epIn, rxBuf, rxBuf.size, 30) > 0) { /* discard */ }

            val syn = SysExFramer.buildSynSysEx(0x02)
            sendRawSysExLocked(syn)
            val trace = mutableListOf("TX_SYN=[${bytesToHex(syn)}]")
            val syx = mutableListOf<Byte>()
            var inSyx = false
            val startMs = System.currentTimeMillis()
            val deadline = startMs + timeoutMs
            var retried = false
            while (System.currentTimeMillis() < deadline) {
                if (!retried && System.currentTimeMillis() - startMs >= 300L) {
                    sendRawSysExLocked(syn)
                    trace.add("TX_SYN_RETRY")
                    retried = true
                }
                val n = conn.bulkTransfer(epIn, rxBuf, rxBuf.size, 50)
                if (n <= 0) continue
                val bytes = UsbMidiPackets.extractBytes(rxBuf, n)
                for (b in bytes) {
                    val u = b.toInt() and 0xFF
                    if (u == 0xF0) {
                        syx.clear(); syx.add(b); inSyx = true
                    } else if (inSyx) {
                        if (syx.size < MAX_SYSEX_LEN) {
                            syx.add(b)
                        } else {
                            syx.clear()
                            inSyx = false
                            continue
                        }
                        if (u == 0xF7) {
                            inSyx = false
                            val raw = syx.toByteArray()
                            trace.add("RX=[${bytesToHex(raw, 16)}]")
                            val ev = runCatching { parser.receive(raw) }.getOrNull()
                            if (ev is RxEvent.Control) {
                                when (ev.kind) {
                                    0x02 -> {
                                        // SYN-ACK received
                                        return@withLock trace.joinToString(" ")
                                    }
                                    0x01 -> {
                                        val sa = SysExFramer.buildSynAckSysEx(0x02)
                                        sendRawSysExLocked(sa)
                                        trace.add("TX_SYNACK")
                                        return@withLock trace.joinToString(" ")
                                    }
                                }
                            } else if (ev is RxEvent.Packet) {
                                sendRawSysExLocked(SysExFramer.buildAckSysEx(parser.lastPacketTag))
                            }
                        }
                    }
                }
            }
            trace.joinToString(" ")
        }
    }

    /**
     * Exact Mode 2 exchange mirroring `src/link.rs::Link::command_with_timeout_progress`:
     * - Sends `buildAckSysEx(lastPacketTag)` back on every received `Packet`.
     * - Handles `Control.Syn`, `Control.Window`, and `Control.ResendReq`.
     * - When `expectReply = false`, accepts transport `RxEvent.Ack(tag)` as success (`Pair(null, diag)`).
     * - Returns `(packetOrNull, diagHex)` plus `acked` flag.
     */
    internal data class Mode2StepResult(
        val packet: RxEvent.Packet?,
        val acked: Boolean,
        val rejectedNack: Boolean,
        val diagHex: String,
    )

    internal suspend fun exchangeMode2Step(
        sub: Int,
        cmd: Int,
        payload: ByteArray,
        expectReply: Boolean,
        timeoutMs: Int,
    ): Mode2StepResult = withContext(Dispatchers.IO) {
        ioMutex.withLock {
            val rxBuf = ByteArray(maxOf(epIn.maxPacketSize, 512))
            while (conn.bulkTransfer(epIn, rxBuf, rxBuf.size, 10) > 0) { /* drain stale */ }

            val tag = nextTag
            nextTag = (nextTag % 127) + 1
            val frames = SysExFramer.buildCommandFrames(sub, cmd, payload, tag)
            val txTrace = if (frames.isNotEmpty()) bytesToHex(frames[0], 20) else ""
            val rxTrace = mutableListOf<String>()
            for ((fi, f) in frames.withIndex()) {
                val txLen = sendRawSysExLocked(f)
                if (txLen < 0) {
                    return@withContext Mode2StepResult(
                        packet = null,
                        acked = false,
                        rejectedNack = false,
                        diagHex = "TX_ERR=$txLen frame=$fi/${frames.size} TX=[$txTrace]",
                    )
                }
                if (frames.size > 1 && fi + 1 < frames.size) {
                    // Match desktop 800 us inter-frame pacing so 35-frame 4 KiB blocks don't overrun USB OUT FIFO.
                    Thread.sleep(0L, 800_000)
                }
            }
            if (frames.size > 1) {
                Thread.sleep(2L)
            }

            val syx = mutableListOf<Byte>()
            var inSyx = false
            val startMs = System.currentTimeMillis()
            val deadline = startMs + timeoutMs
            var nextRetryMs = startMs + 1200L
            var retriesLeft = 2
            var gotAck = false

            while (System.currentTimeMillis() < deadline) {
                val now = System.currentTimeMillis()
                if (!gotAck && retriesLeft > 0 && now >= nextRetryMs) {
                    retriesLeft--
                    nextRetryMs = now + 1200L
                    for (f in frames) sendRawSysExLocked(f)
                    rxTrace.add("RETRY")
                }
                val n = conn.bulkTransfer(epIn, rxBuf, rxBuf.size, 80)
                if (n <= 0) continue
                val bytes = UsbMidiPackets.extractBytes(rxBuf, n)
                for (b in bytes) {
                    val u = b.toInt() and 0xFF
                    if (u == 0xF0) {
                        syx.clear(); syx.add(b); inSyx = true
                    } else if (inSyx) {
                        if (syx.size < MAX_SYSEX_LEN) {
                            syx.add(b)
                        } else {
                            syx.clear()
                            inSyx = false
                            continue
                        }
                        if (u == 0xF7) {
                            inSyx = false
                            val raw = syx.toByteArray()
                            if (rxTrace.size < 4) rxTrace.add(bytesToHex(raw, 20))
                            val ev = runCatching { parser.receive(raw) }.getOrNull()
                            when (ev) {
                                is RxEvent.Packet -> {
                                    // Always ACK received packets so bootloader advances state!
                                    sendRawSysExLocked(SysExFramer.buildAckSysEx(parser.lastPacketTag))
                                    if (ev.cmd == cmd) {
                                        val diag = "TX=[$txTrace] RX=[${rxTrace.joinToString("; ")}]"
                                        return@withLock Mode2StepResult(ev, true, false, diag)
                                    }
                                }
                                is RxEvent.Ack -> {
                                    if (ev.tag == tag || ev.tag == 0) {
                                        if (!ev.ok) {
                                            val diag = "TX=[$txTrace] RX=[${rxTrace.joinToString("; ")}]"
                                            return@withLock Mode2StepResult(null, false, true, diag)
                                        }
                                        gotAck = true
                                        if (!expectReply) {
                                            val diag = "TX=[$txTrace] RX=[${rxTrace.joinToString("; ")}]"
                                            return@withLock Mode2StepResult(null, true, false, diag)
                                        }
                                    }
                                }
                                is RxEvent.Control -> {
                                    when (ev.kind) {
                                        0x01 -> sendRawSysExLocked(SysExFramer.buildSynAckSysEx(0x02))
                                        0x03 -> {
                                            if (ev.msgId == 0 || ev.msgId == tag) {
                                                val startIdx = ev.startSeq.coerceIn(0, frames.size)
                                                for (i in startIdx until frames.size) sendRawSysExLocked(frames[i])
                                            }
                                        }
                                        0x04 -> {
                                            if (ev.msgId == 0 || ev.msgId == tag) {
                                                for (f in frames) sendRawSysExLocked(f)
                                            }
                                        }
                                    }
                                }
                                null -> {}
                            }
                        }
                    }
                }
            }
            val diag = "TX=[$txTrace] RX=[${rxTrace.ifEmpty { listOf("empty") }.joinToString("; ")}]"
            Mode2StepResult(null, gotAck, false, diag)
        }
    }

    override suspend fun sendRawMidi(bytes: ByteArray): Boolean = withContext(Dispatchers.IO) {
        if (bytes.isEmpty()) return@withContext false
        ioMutex.withLock {
            val pkts = if ((bytes[0].toInt() and 0xFF) == 0xF0) {
                UsbMidiPackets.packSysEx(bytes)
            } else {
                UsbMidiPackets.packShort(bytes)
            }
            if (pkts.isEmpty()) return@withContext false
            conn.bulkTransfer(epOut, pkts, pkts.size, 300) >= 0
        }
    }

    internal suspend fun fastBulkTransfer(
        target: BulkTarget,
        slot: Int,
        data: ByteArray,
        onProgress: (Float, String) -> Unit,
    ): Result<BulkStatus> {
        val adapter = object : BulkLinkAdapter {
            override val transportLabel: String = "USB-OTG"
            override suspend fun sendCommandAndWaitStatus(payload: ByteArray, timeoutMs: Long): BulkStatus? {
                val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_BULK_XFER, payload, expectReply = true, timeoutMs = timeoutMs.toInt())
                    ?: return null
                return BulkStatus.decode(pkt.body)
            }

            override suspend fun sendChunkFireAndForget(payload: ByteArray): Boolean {
                exchange(3, ProtocolConst.CMD_CUSTOM_BULK_XFER, payload, expectReply = false)
                return true
            }

            override suspend fun waitStatusUpdate(timeoutMs: Long): BulkStatus? = withContext(Dispatchers.IO) {
                ioMutex.withLock {
                    val rxBuf = ByteArray(maxOf(epIn.maxPacketSize, 512))
                    val syx = mutableListOf<Byte>()
                    var inSyx = false
                    val deadline = System.currentTimeMillis() + timeoutMs
                    while (System.currentTimeMillis() < deadline) {
                        val n = conn.bulkTransfer(epIn, rxBuf, rxBuf.size, 120)
                        if (n <= 0) continue
                        for (b in UsbMidiPackets.extractBytes(rxBuf, n)) {
                            val u = b.toInt() and 0xFF
                            if (u == 0xF0) {
                                syx.clear(); syx.add(b); inSyx = true
                            } else if (inSyx) {
                                syx.add(b)
                                if (u == 0xF7) {
                                    inSyx = false
                                    val ev = runCatching { parser.receive(syx.toByteArray()) }.getOrNull()
                                    if (ev is RxEvent.Packet && ev.cmd == ProtocolConst.CMD_CUSTOM_BULK_XFER) {
                                        return@withLock BulkStatus.decode(ev.body)
                                    }
                                }
                            }
                        }
                    }
                    null
                }
            }
        }
        return BulkTransferRunner.run(
            adapter = adapter,
            target = target,
            slot = slot,
            data = data,
            onProgress = onProgress,
            windowChunks = 8,
            interChunkDelayMs = 0L,
        )
    }

    override suspend fun openSession(): Boolean {
        exchange(0, ProtocolConst.CMD_SESSION_OPEN, byteArrayOf(0x01), expectReply = true)
        return true
    }

    override suspend fun readPreset(slot: Int?): PresetSnapshot? {
        val pkt = exchange(3, ProtocolConst.CMD_PRESET_READ, CmdBuilders.presetRead(slot)) ?: return null
        return PresetSnapshot.decode(pkt.body)
    }

    override suspend fun savePreset(slot: Int, name: String): Boolean {
        val pkt = exchange(1, ProtocolConst.CMD_PRESET_SAVE, CmdBuilders.presetSave(slot, name), expectReply = true)
        return pkt != null
    }

    override suspend fun renamePreset(slot: Int, name: String): Boolean {
        val pkt = exchange(3, ProtocolConst.CMD_PRESET_RENAME, CmdBuilders.presetRename(slot, name), expectReply = true)
        return pkt != null
    }

    override suspend fun setBlockPower(slot: Int, enabled: Boolean) {
        exchange(0, ProtocolConst.CMD_FX_POWER, CmdBuilders.fxPower(slot, enabled), expectReply = false)
    }

    override suspend fun setBlockEffect(slot: Int, effectId: Long) {
        exchange(0, ProtocolConst.CMD_FX_SELECT, CmdBuilders.fxSelect(slot, effectId), expectReply = false)
    }

    override suspend fun setBlockParam(slot: Int, effectId: Long, paramIdx: Int, value: Float) {
        exchange(0, ProtocolConst.CMD_FX_PARAM, CmdBuilders.fxParam(slot, effectId, paramIdx, value), expectReply = false)
    }

    override suspend fun setChainOrder(order: IntArray) {
        exchange(0, ProtocolConst.CMD_CHAIN_ORDER, CmdBuilders.chainOrder(order), expectReply = false)
    }

    override suspend fun getGlobal(): GlobalSettings? {
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_GLOBAL, byteArrayOf(0)) ?: return null
        return GlobalSettings.decode(pkt.body)
    }

    override suspend fun setGlobal(g: GlobalSettings): GlobalSettings? {
        val req = byteArrayOf(1) + g.encode()
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_GLOBAL, req) ?: return null
        return GlobalSettings.decode(pkt.body)
    }

    override suspend fun getCtrlMap(): org.opengp150.suite.protocol.PresetControlMap? {
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_CTRL_MAP, byteArrayOf(0)) ?: return null
        return org.opengp150.suite.protocol.PresetControlMap.decode(pkt.body)
    }

    override suspend fun setCtrlMap(m: org.opengp150.suite.protocol.PresetControlMap): org.opengp150.suite.protocol.PresetControlMap? {
        val req = byteArrayOf(1) + m.encode()
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_CTRL_MAP, req) ?: return null
        return org.opengp150.suite.protocol.PresetControlMap.decode(pkt.body)
    }

    override suspend fun getTuner(): TunerState? {
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_TUNER, byteArrayOf(0)) ?: return null
        return TunerState.decode(pkt.body)
    }

    override suspend fun setTuner(t: TunerState): TunerState? {
        val req = byteArrayOf(1) + t.encode()
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_TUNER, req) ?: return null
        return TunerState.decode(pkt.body)
    }

    override suspend fun getDrum(): org.opengp150.suite.protocol.DrumState? {
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_DRUM, byteArrayOf(0)) ?: return null
        return org.opengp150.suite.protocol.DrumState.decode(pkt.body)
    }

    override suspend fun setDrum(d: org.opengp150.suite.protocol.DrumState): org.opengp150.suite.protocol.DrumState? {
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_DRUM, byteArrayOf(1) + d.encode()) ?: return null
        return org.opengp150.suite.protocol.DrumState.decode(pkt.body)
    }

    override suspend fun getSetlist(listIdx: Int): org.opengp150.suite.protocol.Setlist? {
        val li = listIdx.coerceIn(0, 7)
        var name = "Setlist"
        var count = 0
        val songs = MutableList(32) { org.opengp150.suite.protocol.SongEntry() }
        for (chunk in 0 until 4) {
            val start = chunk * 8
            val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_SETLIST, byteArrayOf(0, li.toByte(), start.toByte(), 8)) ?: return null
            val b = pkt.body
            if (b.size < 22) return null
            if (chunk == 0) {
                count = (b[3].toInt() and 0xFF).coerceIn(0, 32)
                val end = (6 until 22).firstOrNull { b[it].toInt() == 0 } ?: 22
                name = String(b, 6, end - 6, Charsets.UTF_8)
            }
            val actual = (b[5].toInt() and 0xFF).coerceIn(0, 8).coerceAtMost(32 - start)
            for (i in 0 until actual) {
                val off = 22 + i * org.opengp150.suite.protocol.SongEntry.WIRE_LEN
                if (off + org.opengp150.suite.protocol.SongEntry.WIRE_LEN <= b.size) {
                    songs[start + i] = org.opengp150.suite.protocol.SongEntry.decodeFrom(b, off)
                }
            }
        }
        return org.opengp150.suite.protocol.Setlist(name = name, songCount = count, songs = songs)
    }

    override suspend fun writeSetlist(listIdx: Int, sl: org.opengp150.suite.protocol.Setlist): Boolean {
        val li = listIdx.coerceIn(0, 7)
        val meta = ByteArray(20)
        meta[0] = 1; meta[1] = li.toByte(); meta[2] = 0xFF.toByte()
        meta[3] = sl.songCount.coerceIn(0, 32).toByte()
        val nb = sl.name.toByteArray(Charsets.UTF_8)
        for (i in 0 until 16) meta[4 + i] = if (i < nb.size) nb[i] else 0
        exchange(3, ProtocolConst.CMD_CUSTOM_SETLIST, meta) ?: return false
        for (si in 0 until sl.songCount.coerceIn(0, 32)) {
            val s = sl.songs[si]
            val row = ByteArray(23)
            row[0] = 1; row[1] = li.toByte(); row[2] = si.toByte()
            row[3] = s.presetIdx.coerceIn(1, 99).toByte()
            row[4] = s.defaultScene.coerceIn(0, 3).toByte()
            row[5] = (s.bpmTenths and 0xFF).toByte(); row[6] = ((s.bpmTenths ushr 8) and 0xFF).toByte()
            val sn = s.name.toByteArray(Charsets.UTF_8)
            for (i in 0 until 16) row[7 + i] = if (i < sn.size) sn[i] else 0
            exchange(3, ProtocolConst.CMD_CUSTOM_SETLIST, row) ?: return false
        }
        return exchange(3, ProtocolConst.CMD_CUSTOM_SETLIST, byteArrayOf(3, li.toByte())) != null
    }

    override suspend fun selectSetlistSong(listIdx: Int, songIdx: Int): Boolean =
        exchange(3, ProtocolConst.CMD_CUSTOM_SETLIST, byteArrayOf(2, listIdx.coerceIn(0, 7).toByte(), songIdx.coerceIn(0, 31).toByte())) != null

    override suspend fun factoryReset(scope: Int): Boolean =
        exchange(3, ProtocolConst.CMD_CUSTOM_FACTORY_RESET, byteArrayOf(scope.coerceIn(0, 2).toByte())) != null

    override suspend fun listUserFx(): List<UserFxSlot> {
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_USER_FX, byteArrayOf(0))
            ?: return List(BlockCatalog.USER_FX_SLOTS) { UserFxSlot.empty(it) }
        return List(BlockCatalog.USER_FX_SLOTS) { i ->
            UserFxSlot.decode(pkt.body, i * UserFxSlot.WIRE_LEN) ?: UserFxSlot.empty(i)
        }
    }

    override suspend fun classifyUserFx(slot: Int, newCat: Int): UserFxSlot? {
        val pkt = exchange(
            3,
            ProtocolConst.CMD_CUSTOM_USER_FX,
            byteArrayOf(2, slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1).toByte(), BlockCatalog.userFxCatNormalize(newCat).toByte()),
        ) ?: return null
        return UserFxSlot.decode(pkt.body)
    }

    override suspend fun assignUserFx(slot: Int, chainSlot0Based: Int): UserFxSlot? {
        val pkt = exchange(
            3,
            ProtocolConst.CMD_CUSTOM_USER_FX,
            byteArrayOf(4, slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1).toByte(), chainSlot0Based.coerceIn(0, 11).toByte()),
        ) ?: return null
        return UserFxSlot.decode(pkt.body)
    }

    override suspend fun deleteUserFx(slot: Int): UserFxSlot? {
        val pkt = exchange(
            3,
            ProtocolConst.CMD_CUSTOM_USER_FX,
            byteArrayOf(3, slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1).toByte()),
        ) ?: return null
        return UserFxSlot.decode(pkt.body)
    }

    private fun decodeStompReply(body: ByteArray): Pair<Int, List<StompAssign>>? {
        if (body.size < 1 + 12 * StompAssign.WIRE_LEN) return null
        val fm = (body[0].toInt() and 0xFF).coerceIn(0, 4)
        val list = List(12) { i -> StompAssign.decode(body, 1 + i * StompAssign.WIRE_LEN) ?: StompAssign() }
        return fm to list
    }

    private fun decodeCcReply(body: ByteArray): Pair<MidiLearnState, List<MidiCcParamMap>>? {
        if (body.size < MidiLearnState.WIRE_LEN + 12 * MidiCcParamMap.WIRE_LEN) return null
        val learn = MidiLearnState.decode(body, 0) ?: MidiLearnState.Idle
        val list = List(12) { i -> MidiCcParamMap.decode(body, MidiLearnState.WIRE_LEN + i * MidiCcParamMap.WIRE_LEN) ?: MidiCcParamMap() }
        return learn to list
    }

    override suspend fun getStompConfig() =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(0))?.let { decodeStompReply(it.body) }

    override suspend fun setStompSlot(idx: Int, assign: StompAssign) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(1, idx.toByte()) + assign.encode())?.let { decodeStompReply(it.body) }

    override suspend fun setFootswitchMode(mode: Int) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(3, mode.coerceIn(0, 4).toByte()))?.let { decodeStompReply(it.body) }

    override suspend fun triggerStomp(idx: Int, pressed: Boolean) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(4, idx.toByte(), if (pressed) 1 else 0))?.let { decodeStompReply(it.body) }

    override suspend fun getCcMaps() =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(0))?.let { decodeCcReply(it.body) }

    override suspend fun setCcMap(idx: Int, map: MidiCcParamMap) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(1, idx.toByte()) + map.encode())?.let { decodeCcReply(it.body) }

    override suspend fun armMidiLearnStomp(slot: Int) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 1, slot.toByte()))?.let { decodeCcReply(it.body) }

    override suspend fun armMidiLearnParam(mapIdx: Int, blockSlot: Int, paramIdx: Int) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 2, mapIdx.toByte(), blockSlot.toByte(), paramIdx.toByte()))?.let { decodeCcReply(it.body) }

    override suspend fun cancelMidiLearn() =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 0))?.let { decodeCcReply(it.body) }

    override suspend fun getActiveScene() =
        exchange(3, ProtocolConst.CMD_CUSTOM_SCENES, byteArrayOf(0))?.let { org.opengp150.suite.protocol.PresetScenesWire.decodeActiveScene(it.body) }

    override suspend fun getSceneSync(): org.opengp150.suite.protocol.SceneSyncEvent? =
        exchange(3, ProtocolConst.CMD_CUSTOM_SCENE_SYNC, byteArrayOf(0), timeoutMs = 800)
            ?.let { org.opengp150.suite.protocol.SceneSyncEvent.decode(it.body) }

    override suspend fun selectScene(sceneIdx: Int) =
        exchange(3, ProtocolConst.CMD_CUSTOM_SCENES, byteArrayOf(1, sceneIdx.coerceIn(0, 3).toByte()))?.let { org.opengp150.suite.protocol.PresetScenesWire.decodeActiveScene(it.body) }

    override suspend fun copyScene(srcIdx: Int, dstIdx: Int) =
        exchange(3, ProtocolConst.CMD_CUSTOM_SCENES, byteArrayOf(3, srcIdx.coerceIn(0, 3).toByte(), dstIdx.coerceIn(0, 3).toByte()))?.let { org.opengp150.suite.protocol.PresetScenesWire.decodeActiveScene(it.body) }

    override suspend fun resetScene(sceneIdx: Int) =
        exchange(3, ProtocolConst.CMD_CUSTOM_SCENES, byteArrayOf(4, sceneIdx.coerceIn(0, 3).toByte()))?.let { org.opengp150.suite.protocol.PresetScenesWire.decodeActiveScene(it.body) }

    override suspend fun getLooperStatus() =
        exchange(3, ProtocolConst.CMD_CUSTOM_LOOPER, byteArrayOf(0))?.let { org.opengp150.suite.protocol.LooperStatus.decode(it.body) }

    override suspend fun looperAction(op: Int) =
        exchange(3, ProtocolConst.CMD_CUSTOM_LOOPER, byteArrayOf(1, op.toByte()))?.let { org.opengp150.suite.protocol.LooperStatus.decode(it.body) }

    override suspend fun setLooperConfig(levelPct: Int, feedbackPct: Int, postFx: Boolean) =
        exchange(
            3,
            ProtocolConst.CMD_CUSTOM_LOOPER,
            byteArrayOf(2, levelPct.coerceIn(0, 100).toByte(), feedbackPct.coerceIn(0, 100).toByte(), if (postFx) 1 else 0),
        )?.let { org.opengp150.suite.protocol.LooperStatus.decode(it.body) }

    override suspend fun getMidiDiag(): MidiDiagSnapshot? {
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_DIAG, byteArrayOf(0)) ?: return null
        return MidiDiagSnapshot.decode(pkt.body)
    }

    override suspend fun getCustomInfo(): CustomFwInfoSnapshot? {
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_INFO, byteArrayOf()) ?: return null
        return CustomFwInfoSnapshot.decode(pkt.body)
    }

    override suspend fun getTelemetry(grSlot: Int?): TelemetrySnapshot? {
        val req = byteArrayOf(1, (grSlot?.takeIf { it in 0..11 } ?: 0xFF).toByte())
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_TELEMETRY, req) ?: return null
        return TelemetrySnapshot.decode(pkt.body)
    }

    override suspend fun getExtDiag(): org.opengp150.suite.protocol.ExtDiagSnapshot? {
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_EXT_DIAG, byteArrayOf()) ?: return null
        return org.opengp150.suite.protocol.ExtDiagSnapshot.decode(pkt.body)
    }

    override suspend fun getCustomLcdLayout(screenId: Int): org.opengp150.suite.protocol.CustomLcdLayout? =
        exchange(3, ProtocolConst.CMD_CUSTOM_LCD_LAYOUT, byteArrayOf(0, screenId.coerceIn(0, 2).toByte()))
            ?.let { org.opengp150.suite.protocol.CustomLcdLayout.decode(it.body) }

    override suspend fun setCustomLcdLayout(layout: org.opengp150.suite.protocol.CustomLcdLayout): org.opengp150.suite.protocol.CustomLcdLayout? =
        exchange(3, ProtocolConst.CMD_CUSTOM_LCD_LAYOUT, byteArrayOf(1) + layout.encode())
            ?.let { org.opengp150.suite.protocol.CustomLcdLayout.decode(it.body) }

    override suspend fun resetCustomLcdLayout(templateIdx: Int, screenId: Int): org.opengp150.suite.protocol.CustomLcdLayout? =
        exchange(3, ProtocolConst.CMD_CUSTOM_LCD_LAYOUT, byteArrayOf(2, templateIdx.coerceIn(0, 6).toByte(), screenId.coerceIn(0, 2).toByte()))
            ?.let { org.opengp150.suite.protocol.CustomLcdLayout.decode(it.body) }

    override suspend fun getWhitebox(): org.opengp150.suite.protocol.WhiteboxSpec? =
        exchange(3, ProtocolConst.CMD_CUSTOM_WHITEBOX, byteArrayOf(0))
            ?.let { org.opengp150.suite.protocol.WhiteboxSpec.decode(it.body) }

    override suspend fun setWhitebox(spec: org.opengp150.suite.protocol.WhiteboxSpec): org.opengp150.suite.protocol.WhiteboxSpec? =
        exchange(3, ProtocolConst.CMD_CUSTOM_WHITEBOX, byteArrayOf(1) + spec.encode())
            ?.let { org.opengp150.suite.protocol.WhiteboxSpec.decode(it.body) }

    override suspend fun getNamDiag(): org.opengp150.suite.protocol.NamDiagSnapshot? =
        exchange(3, ProtocolConst.CMD_CUSTOM_NAM_DIAG, byteArrayOf())
            ?.let { org.opengp150.suite.protocol.NamDiagSnapshot.decode(it.body) }

    override suspend fun readPresetNamesBatch(startSlot: Int, count: Int): List<Pair<Int, String>> {
        val s = startSlot.coerceIn(1, 99)
        val c = count.coerceIn(1, 16)
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_PRESET_NAMES, byteArrayOf(s.toByte(), c.toByte()))
            ?: return emptyList()
        return TelemetrySnapshot.decodePresetNamesBatch(pkt.body)
    }

    override suspend fun getLibrarySlots(isNam: Boolean): List<Pair<Int, String>> {
        val cmd = if (isNam) ProtocolConst.CMD_SLOTS_NAM else ProtocolConst.CMD_SLOTS_CAB
        val count = if (isNam) BlockCatalog.NAM_BANK else 10
        val payload = byteArrayOf((cmd and 0xFF).toByte(), 0x10, 0x02, 0x00)
        val pkt = exchange(3, cmd, payload) ?: return List(count) { it to "(Empty)" }
        return List(count) { i ->
            val off = i * 20 + 2
            val raw = if (off + 16 <= pkt.body.size) {
                String(pkt.body, off, 16, Charsets.UTF_8).trimEnd('\u0000', ' ')
            } else ""
            i to raw.ifEmpty { "(Empty)" }
        }
    }

    override suspend fun setAudioCfg(sampleRate: Int, irTaps: Int): Pair<Int, Int>? {
        val sr = if (sampleRate < 46_000) 44_100 else 48_000
        val taps = when (irTaps) {
            in 0..768 -> 512
            in 769..1536 -> 1024
            else -> 2048
        }
        val req = ByteArray(9)
        req[0] = 1
        req[1] = (sr and 0xFF).toByte()
        req[2] = ((sr ushr 8) and 0xFF).toByte()
        req[3] = ((sr ushr 16) and 0xFF).toByte()
        req[4] = ((sr ushr 24) and 0xFF).toByte()
        req[5] = (taps and 0xFF).toByte()
        req[6] = ((taps ushr 8) and 0xFF).toByte()
        val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_AUDIO_CFG, req) ?: return null
        if (pkt.body.size < 6) return null
        val rSr = (pkt.body[0].toInt() and 0xFF) or
            ((pkt.body[1].toInt() and 0xFF) shl 8) or
            ((pkt.body[2].toInt() and 0xFF) shl 16) or
            ((pkt.body[3].toInt() and 0xFF) shl 24)
        val rTaps = (pkt.body[4].toInt() and 0xFF) or ((pkt.body[5].toInt() and 0xFF) shl 8)
        return rSr to rTaps
    }

    override suspend fun uploadLibraryAsset(
        isNam: Boolean,
        slot: Int,
        name: String,
        rawBytes: ByteArray,
        onProgress: (Float, String) -> Unit,
    ): Boolean {
        val cmd = if (isNam) ProtocolConst.CMD_UPLOAD_NAM else ProtocolConst.CMD_UPLOAD_CAB
        val label = if (isNam) "NAM" else "IR"
        val record = AssetPrep.createImportRecord(isNam, slot, name, rawBytes)
        onProgress(0.05f, "Streaming $label '$name' over USB...")
        val ack = exchangeEvent(
            sub = 1,
            cmd = cmd,
            payload = record,
            expectReply = false,
            waitAck = true,
            timeoutMs = 15_000,
            onTxProgress = { sent, total ->
                if (sent >= total) {
                    onProgress(0.92f, "Sent $total/$total USB frames — saving to flash...")
                } else {
                    onProgress(0.05f + 0.85f * sent / total.coerceAtLeast(1), "Uploading $label via USB ($sent/$total frames)...")
                }
            },
        ) as? RxEvent.Ack
        val ok = ack?.ok == true
        if (ok) onProgress(1f, "Uploaded $label '$name' to slot #${slot + 1}.")
        return ok
    }

    override suspend fun bulkTransfer(
        target: BulkTarget,
        slot: Int,
        data: ByteArray,
        onProgress: (Float, String) -> Unit,
    ): Result<BulkStatus> {
        val adapter = object : BulkLinkAdapter {
            override val transportLabel: String = "USB"
            override suspend fun sendCommandAndWaitStatus(payload: ByteArray, timeoutMs: Long): BulkStatus? {
                val pkt = exchange(3, ProtocolConst.CMD_CUSTOM_BULK_XFER, payload, expectReply = true, timeoutMs = timeoutMs.toInt())
                    ?: return null
                return BulkStatus.decode(pkt.body)
            }

            override suspend fun sendChunkFireAndForget(payload: ByteArray): Boolean {
                exchange(3, ProtocolConst.CMD_CUSTOM_BULK_XFER, payload, expectReply = false)
                return true
            }

            override suspend fun waitStatusUpdate(timeoutMs: Long): BulkStatus? = withContext(Dispatchers.IO) {
                ioMutex.withLock {
                    val rxBuf = ByteArray(maxOf(epIn.maxPacketSize, 512))
                    val syx = mutableListOf<Byte>()
                    var inSyx = false
                    val deadline = System.currentTimeMillis() + timeoutMs
                    while (System.currentTimeMillis() < deadline) {
                        val n = conn.bulkTransfer(epIn, rxBuf, rxBuf.size, 120)
                        if (n <= 0) continue
                        for (b in UsbMidiPackets.extractBytes(rxBuf, n)) {
                            val u = b.toInt() and 0xFF
                            if (u == 0xF0) {
                                syx.clear(); syx.add(b); inSyx = true
                            } else if (inSyx) {
                                syx.add(b)
                                if (u == 0xF7) {
                                    inSyx = false
                                    val ev = runCatching { parser.receive(syx.toByteArray()) }.getOrNull()
                                    if (ev is RxEvent.Packet && ev.cmd == ProtocolConst.CMD_CUSTOM_BULK_XFER) {
                                        return@withLock BulkStatus.decode(ev.body)
                                    }
                                }
                            }
                        }
                    }
                    null
                }
            }
        }
        return BulkTransferRunner.run(adapter, target, slot, data, onProgress = onProgress)
    }

    override fun close() {
        isConnected = false
        onHardwarePresetChanged = null
        onSceneSync = null
        runCatching {
            conn.releaseInterface(iface)
            conn.close()
        }
    }

    companion object {
        private const val MAX_SYSEX_LEN = 65_536
        fun findDevice(context: Context): UsbDevice? {
            val mgr = context.getSystemService(Context.USB_SERVICE) as? UsbManager ?: return null
            return mgr.deviceList.values.firstOrNull {
                it.vendorId == ProtocolConst.VID_GP150 &&
                    (it.productId == ProtocolConst.PID_GP150 || it.productId == ProtocolConst.PID_GP150_BOOTLOADER)
            }
        }

        fun open(context: Context, device: UsbDevice): UsbMidiTransport? {
            val mgr = context.getSystemService(Context.USB_SERVICE) as? UsbManager ?: return null
            if (!mgr.hasPermission(device)) return null
            val isBoot = device.productId == ProtocolConst.PID_GP150_BOOTLOADER
            for (i in 0 until device.interfaceCount) {
                val iface = device.getInterface(i)
                if (iface.interfaceClass == UsbConstants.USB_CLASS_AUDIO && iface.interfaceSubclass == 3) {
                    var epIn: UsbEndpoint? = null
                    var epOut: UsbEndpoint? = null
                    for (e in 0 until iface.endpointCount) {
                        val ep = iface.getEndpoint(e)
                        if (ep.type == UsbConstants.USB_ENDPOINT_XFER_BULK) {
                            if (ep.direction == UsbConstants.USB_DIR_IN) epIn = ep else epOut = ep
                        }
                    }
                    if (epIn != null && epOut != null) {
                        val conn = mgr.openDevice(device) ?: return null
                        if (conn.claimInterface(iface, true)) {
                            val tag = if (isBoot) "GP-150 USB Bootloader" else "GP-150 USB-C (${device.productName ?: "OTG"})"
                            return UsbMidiTransport(
                                conn = conn,
                                iface = iface,
                                epOut = epOut,
                                epIn = epIn,
                                label = tag,
                                isBootloaderMode = isBoot,
                            )
                        }
                        conn.close()
                    }
                }
            }
            return null
        }
    }
}
