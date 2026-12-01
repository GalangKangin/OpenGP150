// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.transport

import android.annotation.SuppressLint
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothProfile
import android.content.Context
import android.os.Build
import java.util.UUID
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.opengp150.suite.protocol.CmdBuilders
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
import org.opengp150.suite.protocol.TunerState

@SuppressLint("MissingPermission")
class BleMidiTransport private constructor(
    override val label: String,
) : Gp150Transport {

    override val kind: TransportKind = TransportKind.BLE_MIDI
    @Volatile
    override var isConnected: Boolean = false
        private set

    private var gatt: BluetoothGatt? = null
    private var midiChar: BluetoothGattCharacteristic? = null
    private val rxQueue = LinkedBlockingQueue<ByteArray>()
    private val ioMutex = Mutex()
    private val parser = SysExParser()
    private var nextTag = 1

    private fun attachGatt(context: Context, device: BluetoothDevice) {
        val cb = object : BluetoothGattCallback() {
            override fun onConnectionStateChange(g: BluetoothGatt, status: Int, newState: Int) {
                if (newState == BluetoothProfile.STATE_CONNECTED) {
                    g.discoverServices()
                } else {
                    isConnected = false
                }
            }

            override fun onServicesDiscovered(g: BluetoothGatt, status: Int) {
                val svc = g.getService(UUID.fromString(ProtocolConst.BLE_MIDI_SERVICE_UUID)) ?: return
                val ch = svc.getCharacteristic(UUID.fromString(ProtocolConst.BLE_MIDI_CHAR_UUID)) ?: return
                midiChar = ch
                g.setCharacteristicNotification(ch, true)
                val cccd = ch.getDescriptor(UUID.fromString("00002902-0000-1000-8000-00805f9b34fb"))
                if (cccd != null) {
                    if (Build.VERSION.SDK_INT >= 33) {
                        g.writeDescriptor(cccd, BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE)
                    } else {
                        @Suppress("DEPRECATION")
                        cccd.value = BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                        @Suppress("DEPRECATION")
                        g.writeDescriptor(cccd)
                    }
                }
                isConnected = true
            }

            @Suppress("DEPRECATION")
            override fun onCharacteristicChanged(g: BluetoothGatt, c: BluetoothGattCharacteristic) {
                c.value?.let { rxQueue.offer(it) }
            }

            override fun onCharacteristicChanged(
                g: BluetoothGatt,
                c: BluetoothGattCharacteristic,
                value: ByteArray,
            ) {
                rxQueue.offer(value)
            }
        }
        gatt = device.connectGatt(context, false, cb, BluetoothDevice.TRANSPORT_LE)
    }

    private suspend fun exchange(
        sub: Int,
        cmd: Int,
        payload: ByteArray,
        expectReply: Boolean = true,
        timeoutMs: Long = 2200,
    ): RxEvent.Packet? = withContext(Dispatchers.IO) {
        val ch = midiChar ?: return@withContext null
        val g = gatt ?: return@withContext null
        ioMutex.withLock {
            val tag = nextTag
            nextTag = (nextTag % 127) + 1
            for (sysex in SysExFramer.buildCommandFrames(sub, cmd, payload, tag)) {
                val blePkt = byteArrayOf(0x80.toByte(), 0x80.toByte()) + sysex
                if (Build.VERSION.SDK_INT >= 33) {
                    g.writeCharacteristic(ch, blePkt, BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE)
                } else {
                    @Suppress("DEPRECATION")
                    ch.value = blePkt
                    ch.writeType = BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
                    @Suppress("DEPRECATION")
                    g.writeCharacteristic(ch)
                }
            }
            if (!expectReply) return@withLock null
            val syx = mutableListOf<Byte>()
            var inSyx = false
            val deadline = System.currentTimeMillis() + timeoutMs
            while (System.currentTimeMillis() < deadline) {
                val pkt = rxQueue.poll(150, TimeUnit.MILLISECONDS) ?: continue
                for (i in pkt.indices) {
                    val b = pkt[i]
                    val u = b.toInt() and 0xFF
                    if (i == 0 && (u and 0x80) != 0) continue // BLE MIDI header
                    if (inSyx && (u and 0x80) != 0 && u != 0xF7 && u != 0xF0) continue // timestamp byte
                    if (u == 0xF0) {
                        syx.clear()
                        syx.add(b)
                        inSyx = true
                    } else if (inSyx) {
                        syx.add(b)
                        if (u == 0xF7) {
                            inSyx = false
                            val ev = runCatching { parser.receive(syx.toByteArray()) }.getOrNull()
                            if (ev is RxEvent.Packet) return@withLock ev
                        }
                    }
                }
            }
            null
        }
    }

    override suspend fun openSession(): Boolean = exchange(0, ProtocolConst.CMD_SESSION_OPEN, byteArrayOf(0x01)) != null
    override suspend fun readPreset(slot: Int?) = exchange(3, ProtocolConst.CMD_PRESET_READ, CmdBuilders.presetRead(slot))?.let { PresetSnapshot.decode(it.body) }
    override suspend fun setBlockPower(slot: Int, enabled: Boolean) {
        exchange(0, ProtocolConst.CMD_FX_POWER, CmdBuilders.fxPower(slot, enabled), expectReply = false)
    }
    override suspend fun setBlockParam(slot: Int, effectId: Long, paramIdx: Int, value: Float) {
        exchange(0, ProtocolConst.CMD_FX_PARAM, CmdBuilders.fxParam(slot, effectId, paramIdx, value), expectReply = false)
    }
    override suspend fun getGlobal() = exchange(3, ProtocolConst.CMD_CUSTOM_GLOBAL, byteArrayOf(0))?.let { GlobalSettings.decode(it.body) }
    override suspend fun setGlobal(g: GlobalSettings) = exchange(3, ProtocolConst.CMD_CUSTOM_GLOBAL, byteArrayOf(1) + g.encode())?.let { GlobalSettings.decode(it.body) }
    override suspend fun getTuner() = exchange(3, ProtocolConst.CMD_CUSTOM_TUNER, byteArrayOf(0))?.let { TunerState.decode(it.body) }
    override suspend fun setTuner(t: TunerState) = exchange(3, ProtocolConst.CMD_CUSTOM_TUNER, byteArrayOf(1) + t.encode())?.let { TunerState.decode(it.body) }

    private fun decodeStomps(body: ByteArray): Pair<Int, List<StompAssign>>? =
        if (body.size < 1 + 12 * StompAssign.WIRE_LEN) null
        else (body[0].toInt() and 0xFF).coerceIn(0, 1) to List(12) { StompAssign.decode(body, 1 + it * StompAssign.WIRE_LEN) ?: StompAssign() }

    private fun decodeCc(body: ByteArray): Pair<MidiLearnState, List<MidiCcParamMap>>? =
        if (body.size < MidiLearnState.WIRE_LEN + 12 * MidiCcParamMap.WIRE_LEN) null
        else (MidiLearnState.decode(body, 0) ?: MidiLearnState.Idle) to List(12) { MidiCcParamMap.decode(body, MidiLearnState.WIRE_LEN + it * MidiCcParamMap.WIRE_LEN) ?: MidiCcParamMap() }

    override suspend fun getStompConfig() = exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(0))?.let { decodeStomps(it.body) }
    override suspend fun setStompSlot(idx: Int, assign: StompAssign) = exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(1, idx.toByte()) + assign.encode())?.let { decodeStomps(it.body) }
    override suspend fun setFootswitchMode(mode: Int) = exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(3, mode.toByte()))?.let { decodeStomps(it.body) }
    override suspend fun triggerStomp(idx: Int, pressed: Boolean) = exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(4, idx.toByte(), if (pressed) 1 else 0))?.let { decodeStomps(it.body) }
    override suspend fun getCcMaps() = exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(0))?.let { decodeCc(it.body) }
    override suspend fun setCcMap(idx: Int, map: MidiCcParamMap) = exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(1, idx.toByte()) + map.encode())?.let { decodeCc(it.body) }
    override suspend fun armMidiLearnStomp(slot: Int) = exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 1, slot.toByte()))?.let { decodeCc(it.body) }
    override suspend fun armMidiLearnParam(mapIdx: Int, blockSlot: Int, paramIdx: Int) = exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 2, mapIdx.toByte(), blockSlot.toByte(), paramIdx.toByte()))?.let { decodeCc(it.body) }
    override suspend fun cancelMidiLearn() = exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 0))?.let { decodeCc(it.body) }
    override suspend fun getMidiDiag() = exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_DIAG, byteArrayOf(0))?.let { MidiDiagSnapshot.decode(it.body) }

    override suspend fun getLibrarySlots(isNam: Boolean): List<Pair<Int, String>> {
        val cmd = if (isNam) ProtocolConst.CMD_SLOTS_NAM else ProtocolConst.CMD_SLOTS_CAB
        val pkt = exchange(3, cmd, byteArrayOf((cmd and 0xFF).toByte(), 0x10, 0x02, 0x00)) ?: return List(10) { it to "(Empty)" }
        return List(10) { i ->
            val off = i * 20 + 2
            val raw = if (off + 16 <= pkt.body.size) String(pkt.body, off, 16, Charsets.UTF_8).trimEnd('\u0000', ' ') else ""
            i to raw.ifEmpty { "(Empty)" }
        }
    }

    override suspend fun uploadLibraryAsset(isNam: Boolean, slot: Int, name: String, rawBytes: ByteArray): Boolean {
        val cmd = if (isNam) ProtocolConst.CMD_UPLOAD_NAM else ProtocolConst.CMD_UPLOAD_CAB
        val cleanName = name.toByteArray(Charsets.UTF_8).copyOf(16)
        val header = byteArrayOf(slot.coerceIn(0, 9).toByte(), 0, 0, 0) + cleanName
        return exchange(0, cmd, header + rawBytes.take(ProtocolConst.MAX_PAYLOAD_LEN - 24).toByteArray()) != null
    }

    override fun close() {
        runCatching {
            gatt?.disconnect()
            gatt?.close()
        }
        isConnected = false
    }

    companion object {
        fun connect(context: Context, device: BluetoothDevice): BleMidiTransport {
            val t = BleMidiTransport("GP-150 BLE (${device.name ?: device.address})")
            t.attachGatt(context, device)
            return t
        }
    }
}
