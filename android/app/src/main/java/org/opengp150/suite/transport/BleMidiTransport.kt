// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.transport

import android.annotation.SuppressLint
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.Context
import android.os.Build
import android.os.ParcelUuid
import java.util.UUID
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.opengp150.suite.protocol.BleMidiCodec
import org.opengp150.suite.protocol.BleMidiStreamParser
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
import org.opengp150.suite.protocol.TelemetrySnapshot
import org.opengp150.suite.protocol.TunerState

data class DiscoveredBleDevice(
    val device: BluetoothDevice,
    val name: String,
    val address: String,
    val rssi: Int,
    val isGp150: Boolean,
)

object BleMidiScanner {
    private val GP150_KEYWORDS = listOf("gp-1", "gp1", "opengp", "open gp", "valeton")
    private val MIDI_KEYWORDS = listOf("midi", "ble", "gp-")

    fun looksLikeGp150Name(name: String): Boolean {
        val lower = name.lowercase()
        return GP150_KEYWORDS.any { lower.contains(it) }
    }

    private fun nameLooksMidi(name: String): Boolean {
        val lower = name.lowercase()
        return MIDI_KEYWORDS.any { lower.contains(it) } || looksLikeGp150Name(lower)
    }

    @SuppressLint("MissingPermission")
    suspend fun scan(
        context: Context,
        durationMs: Long = 3500L,
        onUpdate: (List<DiscoveredBleDevice>) -> Unit = {},
    ): Result<List<DiscoveredBleDevice>> = withContext(Dispatchers.IO) {
        val mgr = context.getSystemService(Context.BLUETOOTH_SERVICE) as? BluetoothManager
            ?: return@withContext Result.failure(IllegalStateException("Bluetooth service unavailable on this device."))
        val adapter = mgr.adapter
            ?: return@withContext Result.failure(IllegalStateException("No Bluetooth adapter found on this device."))
        if (!adapter.isEnabled) {
            return@withContext Result.failure(IllegalStateException("Bluetooth is turned off. Enable Bluetooth and retry."))
        }
        val scanner = adapter.bluetoothLeScanner
            ?: return@withContext Result.failure(IllegalStateException("Bluetooth LE scanner unavailable."))

        val midiParcelUuid = ParcelUuid(UUID.fromString(ProtocolConst.BLE_MIDI_SERVICE_UUID))
        val found = linkedMapOf<String, DiscoveredBleDevice>()

        fun snapshotSorted(): List<DiscoveredBleDevice> =
            found.values.sortedWith(compareByDescending<DiscoveredBleDevice> { it.isGp150 }.thenByDescending { it.rssi })

        // Include paired/bonded BLE devices matching GP-150 or MIDI
        runCatching {
            adapter.bondedDevices?.forEach { dev ->
                val rawName = dev.name.orEmpty()
                if (nameLooksMidi(rawName)) {
                    val isGp = looksLikeGp150Name(rawName)
                    found[dev.address] = DiscoveredBleDevice(
                        device = dev,
                        name = rawName.ifBlank { "BLE MIDI (${dev.address})" },
                        address = dev.address,
                        rssi = 0,
                        isGp150 = isGp,
                    )
                }
            }
        }
        if (found.isNotEmpty()) {
            withContext(Dispatchers.Main) { onUpdate(snapshotSorted()) }
        }

        val callback = object : ScanCallback() {
            override fun onScanResult(callbackType: Int, result: ScanResult) {
                val dev = result.device ?: return
                val rawName = result.scanRecord?.deviceName ?: runCatching { dev.name }.getOrNull().orEmpty()
                val uuids = result.scanRecord?.serviceUuids.orEmpty()
                val hasMidiSvc = uuids.any { it == midiParcelUuid }
                val isGp = looksLikeGp150Name(rawName)
                if (!hasMidiSvc && !isGp && !nameLooksMidi(rawName)) return
                val display = rawName.ifBlank { "GP-150 BLE (${dev.address})" }
                val item = DiscoveredBleDevice(
                    device = dev,
                    name = display,
                    address = dev.address,
                    rssi = result.rssi,
                    isGp150 = isGp,
                )
                synchronized(found) {
                    val existing = found[dev.address]
                    if (existing == null || (!existing.isGp150 && item.isGp150) || item.rssi > existing.rssi) {
                        found[dev.address] = item
                    }
                }
                val list = synchronized(found) { snapshotSorted() }
                onUpdate(list)
            }
        }

        try {
            val settings = ScanSettings.Builder()
                .setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY)
                .build()
            scanner.startScan(null, settings, callback)
            delay(durationMs)
        } catch (se: SecurityException) {
            return@withContext Result.failure(IllegalStateException("Bluetooth scan permission denied.", se))
        } catch (t: Throwable) {
            return@withContext Result.failure(t)
        } finally {
            runCatching { scanner.stopScan(callback) }
        }

        Result.success(synchronized(found) { snapshotSorted() })
    }
}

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
    private var maxBlePacketLen: Int = 20
    private val readyDeferred = CompletableDeferred<Boolean>()
    private val rxQueue = LinkedBlockingQueue<ByteArray>()
    private val ioMutex = Mutex()
    private val parser = SysExParser()
    private val bleParser = BleMidiStreamParser()
    private var nextTag = 1
    private var lastTxNs: Long = 0L

    private fun attachGatt(context: Context, device: BluetoothDevice) {
        val cb = object : BluetoothGattCallback() {
            override fun onConnectionStateChange(g: BluetoothGatt, status: Int, newState: Int) {
                if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                    runCatching { g.requestConnectionPriority(BluetoothGatt.CONNECTION_PRIORITY_HIGH) }
                    val requested = runCatching { g.requestMtu(517) }.getOrDefault(false)
                    if (!requested) {
                        g.discoverServices()
                    }
                } else {
                    isConnected = false
                    readyDeferred.complete(false)
                }
            }

            override fun onMtuChanged(g: BluetoothGatt, mtu: Int, status: Int) {
                if (status == BluetoothGatt.GATT_SUCCESS && mtu >= 23) {
                    // Use negotiated ATT MTU up to 244 bytes for fast low-latency BLE-MIDI bursts
                    maxBlePacketLen = (mtu - 3).coerceIn(20, 244)
                }
                g.discoverServices()
            }

            override fun onServicesDiscovered(g: BluetoothGatt, status: Int) {
                if (status != BluetoothGatt.GATT_SUCCESS) {
                    isConnected = false
                    readyDeferred.complete(false)
                    return
                }
                val svc = g.getService(UUID.fromString(ProtocolConst.BLE_MIDI_SERVICE_UUID))
                val ch = svc?.getCharacteristic(UUID.fromString(ProtocolConst.BLE_MIDI_CHAR_UUID))
                if (ch == null) {
                    isConnected = false
                    readyDeferred.complete(false)
                    return
                }
                midiChar = ch
                g.setCharacteristicNotification(ch, true)
                val cccd = ch.getDescriptor(UUID.fromString("00002902-0000-1000-8000-00805f9b34fb"))
                if (cccd == null) {
                    isConnected = true
                    readyDeferred.complete(true)
                    return
                }
                val started = if (Build.VERSION.SDK_INT >= 33) {
                    g.writeDescriptor(cccd, BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE) == BluetoothGatt.GATT_SUCCESS
                } else {
                    @Suppress("DEPRECATION")
                    cccd.value = BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                    @Suppress("DEPRECATION")
                    g.writeDescriptor(cccd)
                }
                if (!started) {
                    // Fallback: mark connected so handshake attempt can proceed if notification was already active
                    isConnected = true
                    readyDeferred.complete(true)
                }
            }

            override fun onDescriptorWrite(
                g: BluetoothGatt,
                descriptor: BluetoothGattDescriptor,
                status: Int,
            ) {
                val ok = status == BluetoothGatt.GATT_SUCCESS
                isConnected = ok
                readyDeferred.complete(ok)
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

    suspend fun awaitReady(timeoutMs: Long = 8000L): Boolean {
        val ready = withTimeoutOrNull(timeoutMs) { readyDeferred.await() } == true
        if (ready) {
            // Brief settle for JieLi AC6956 CCCD subscription before first write
            delay(80)
        }
        return ready
    }

    private suspend fun exchange(
        sub: Int,
        cmd: Int,
        payload: ByteArray,
        expectReply: Boolean = true,
        timeoutMs: Long = 4500L,
    ): RxEvent.Packet? = withContext(Dispatchers.IO) {
        val ch = midiChar ?: return@withContext null
        val g = gatt ?: return@withContext null
        ioMutex.withLock {
            if (expectReply) {
                rxQueue.clear()
                bleParser.reset()
            }
            val tag = nextTag
            nextTag = (nextTag % 127) + 1
            for (sysex in SysExFramer.buildCommandFrames(sub, cmd, payload, tag)) {
                for (blePkt in BleMidiCodec.pack(sysex, maxBlePacketLen)) {
                    val nowNs = System.nanoTime()
                    if (lastTxNs != 0L) {
                        val elapsedMs = (nowNs - lastTxNs) / 1_000_000L
                        if (elapsedMs < MIN_TX_GAP_MS) {
                            delay(MIN_TX_GAP_MS - elapsedMs)
                        }
                    }
                    if (Build.VERSION.SDK_INT >= 33) {
                        g.writeCharacteristic(ch, blePkt, BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE)
                    } else {
                        @Suppress("DEPRECATION")
                        ch.value = blePkt
                        ch.writeType = BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
                        @Suppress("DEPRECATION")
                        g.writeCharacteristic(ch)
                    }
                    lastTxNs = System.nanoTime()
                }
            }
            if (!expectReply) return@withLock null

            var result: RxEvent.Packet? = null
            val deadline = System.currentTimeMillis() + timeoutMs
            while (System.currentTimeMillis() < deadline && result == null) {
                val pkt = rxQueue.poll(120, TimeUnit.MILLISECONDS) ?: continue
                bleParser.feed(pkt) { syx ->
                    val ev = runCatching { parser.receive(syx) }.getOrNull()
                    if (ev is RxEvent.Packet && result == null) {
                        result = ev
                    }
                }
            }
            result
        }
    }

    override suspend fun openSession(): Boolean =
        exchange(0, ProtocolConst.CMD_SESSION_OPEN, byteArrayOf(0x01), timeoutMs = 6000L) != null

    override suspend fun readPreset(slot: Int?) =
        exchange(3, ProtocolConst.CMD_PRESET_READ, CmdBuilders.presetRead(slot), timeoutMs = 8000L)
            ?.let { PresetSnapshot.decode(it.body) }

    override suspend fun setBlockPower(slot: Int, enabled: Boolean) {
        exchange(0, ProtocolConst.CMD_FX_POWER, CmdBuilders.fxPower(slot, enabled), expectReply = false)
    }

    override suspend fun setBlockParam(slot: Int, effectId: Long, paramIdx: Int, value: Float) {
        exchange(0, ProtocolConst.CMD_FX_PARAM, CmdBuilders.fxParam(slot, effectId, paramIdx, value), expectReply = false)
    }

    override suspend fun getGlobal() =
        exchange(3, ProtocolConst.CMD_CUSTOM_GLOBAL, byteArrayOf(0))?.let { GlobalSettings.decode(it.body) }

    override suspend fun setGlobal(g: GlobalSettings) =
        exchange(3, ProtocolConst.CMD_CUSTOM_GLOBAL, byteArrayOf(1) + g.encode())?.let { GlobalSettings.decode(it.body) }

    override suspend fun getTuner() =
        exchange(3, ProtocolConst.CMD_CUSTOM_TUNER, byteArrayOf(0))?.let { TunerState.decode(it.body) }

    override suspend fun setTuner(t: TunerState) =
        exchange(3, ProtocolConst.CMD_CUSTOM_TUNER, byteArrayOf(1) + t.encode())?.let { TunerState.decode(it.body) }

    private fun decodeStomps(body: ByteArray): Pair<Int, List<StompAssign>>? =
        if (body.size < 1 + 12 * StompAssign.WIRE_LEN) null
        else (body[0].toInt() and 0xFF).coerceIn(0, 1) to List(12) {
            StompAssign.decode(body, 1 + it * StompAssign.WIRE_LEN) ?: StompAssign()
        }

    private fun decodeCc(body: ByteArray): Pair<MidiLearnState, List<MidiCcParamMap>>? =
        if (body.size < MidiLearnState.WIRE_LEN + 12 * MidiCcParamMap.WIRE_LEN) null
        else (MidiLearnState.decode(body, 0) ?: MidiLearnState.Idle) to List(12) {
            MidiCcParamMap.decode(body, MidiLearnState.WIRE_LEN + it * MidiCcParamMap.WIRE_LEN) ?: MidiCcParamMap()
        }

    override suspend fun getStompConfig() =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(0))?.let { decodeStomps(it.body) }

    override suspend fun setStompSlot(idx: Int, assign: StompAssign) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(1, idx.toByte()) + assign.encode())?.let { decodeStomps(it.body) }

    override suspend fun setFootswitchMode(mode: Int) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(3, mode.toByte()))?.let { decodeStomps(it.body) }

    override suspend fun triggerStomp(idx: Int, pressed: Boolean) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(4, idx.toByte(), if (pressed) 1 else 0))?.let { decodeStomps(it.body) }

    override suspend fun getCcMaps() =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(0))?.let { decodeCc(it.body) }

    override suspend fun setCcMap(idx: Int, map: MidiCcParamMap) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(1, idx.toByte()) + map.encode())?.let { decodeCc(it.body) }

    override suspend fun armMidiLearnStomp(slot: Int) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 1, slot.toByte()))?.let { decodeCc(it.body) }

    override suspend fun armMidiLearnParam(mapIdx: Int, blockSlot: Int, paramIdx: Int) =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 2, mapIdx.toByte(), blockSlot.toByte(), paramIdx.toByte()))?.let { decodeCc(it.body) }

    override suspend fun cancelMidiLearn() =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 0))?.let { decodeCc(it.body) }

    override suspend fun getMidiDiag() =
        exchange(3, ProtocolConst.CMD_CUSTOM_MIDI_DIAG, byteArrayOf(0))?.let { MidiDiagSnapshot.decode(it.body) }

    override suspend fun getTelemetry(grSlot: Int?): TelemetrySnapshot? {
        val req = byteArrayOf(1, (grSlot?.takeIf { it in 0..11 } ?: 0xFF).toByte())
        return exchange(3, ProtocolConst.CMD_CUSTOM_TELEMETRY, req, timeoutMs = 2500L)
            ?.let { TelemetrySnapshot.decode(it.body) }
    }

    override suspend fun readPresetNamesBatch(startSlot: Int, count: Int): List<Pair<Int, String>> {
        val s = startSlot.coerceIn(1, 99)
        val c = count.coerceIn(1, 16)
        val pkt = exchange(
            3,
            ProtocolConst.CMD_CUSTOM_PRESET_NAMES,
            byteArrayOf(s.toByte(), c.toByte()),
            timeoutMs = 3500L,
        ) ?: return emptyList()
        return TelemetrySnapshot.decodePresetNamesBatch(pkt.body)
    }

    override suspend fun getLibrarySlots(isNam: Boolean): List<Pair<Int, String>> {
        val cmd = if (isNam) ProtocolConst.CMD_SLOTS_NAM else ProtocolConst.CMD_SLOTS_CAB
        val pkt = exchange(3, cmd, byteArrayOf((cmd and 0xFF).toByte(), 0x10, 0x02, 0x00), timeoutMs = 6000L)
            ?: return List(10) { it to "(Empty)" }
        return List(10) { i ->
            val off = i * 20 + 2
            val raw = if (off + 16 <= pkt.body.size) {
                String(pkt.body, off, 16, Charsets.UTF_8).trimEnd('\u0000', ' ')
            } else ""
            i to raw.ifEmpty { "(Empty)" }
        }
    }

    override suspend fun uploadLibraryAsset(isNam: Boolean, slot: Int, name: String, rawBytes: ByteArray): Boolean {
        val cmd = if (isNam) ProtocolConst.CMD_UPLOAD_NAM else ProtocolConst.CMD_UPLOAD_CAB
        val cleanName = name.toByteArray(Charsets.UTF_8).copyOf(16)
        val header = byteArrayOf(slot.coerceIn(0, 9).toByte(), 0, 0, 0) + cleanName
        return exchange(
            0,
            cmd,
            header + rawBytes.take(ProtocolConst.MAX_PAYLOAD_LEN - 24).toByteArray(),
            timeoutMs = 8000L,
        ) != null
    }

    override fun close() {
        runCatching {
            gatt?.disconnect()
            gatt?.close()
        }
        isConnected = false
    }

    companion object {
        private const val MIN_TX_GAP_MS = 6L

        fun connect(context: Context, device: BluetoothDevice, displayName: String? = null): BleMidiTransport {
            val clean = displayName?.takeIf { it.isNotBlank() } ?: device.name?.takeIf { it.isNotBlank() } ?: device.address
            val t = BleMidiTransport("GP-150 BLE ($clean)")
            t.attachGatt(context, device)
            return t
        }
    }
}
