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
import android.bluetooth.BluetoothStatusCodes
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.Context
import android.os.Build
import android.os.ParcelUuid
import android.util.Log
import java.util.ArrayDeque
import java.util.UUID
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.opengp150.suite.protocol.AssetPrep
import org.opengp150.suite.protocol.BleMidiCodec
import org.opengp150.suite.protocol.BleMidiStreamParser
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

private const val TAG = "OpenGP150BLE"
private val CCCD_UUID = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")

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
    @Volatile
    override var onHardwarePresetChanged: ((Int) -> Unit)? = null
    override var onSceneSync: ((org.opengp150.suite.protocol.SceneSyncEvent) -> Unit)? = null

    private val bleScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var gatt: BluetoothGatt? = null
    private var txChar: BluetoothGattCharacteristic? = null
    private var rxChar: BluetoothGattCharacteristic? = null
    private var preferredWriteType: Int = BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
    @Volatile
    private var maxBlePacketLen: Int = 20
    @Volatile
    private var lastError: String? = null

    private val readyDeferred = CompletableDeferred<Boolean>()
    private val rxEventQueue = LinkedBlockingQueue<RxEvent>(MAX_RX_QUEUE)
    private fun enqueueRxEvent(ev: RxEvent) {
        while (!rxEventQueue.offer(ev)) {
            rxEventQueue.poll()
        }
    }
    private val rxParseLock = Any()
    private val ioMutex = Mutex()
    private val parser = SysExParser()
    private val bleParser = BleMidiStreamParser()
    private var nextTag = 1

    /**
     * Strict 1-in-flight FIFO GATT operation queue (Android BluetoothGatt rejects or silently
     * drops concurrent `requestMtu`/`discoverServices`/`writeDescriptor`/`writeCharacteristic` calls).
     */
    private val gattQueueLock = Any()
    private val gattQueue = ArrayDeque<QueuedGattOp>()
    private var activeGattOp: QueuedGattOp? = null

    private data class QueuedGattOp(
        val name: String,
        val initiate: () -> Boolean,
        val result: CompletableDeferred<Int> = CompletableDeferred(),
    )

    private fun enqueueGattOp(name: String, initiate: () -> Boolean): CompletableDeferred<Int> {
        val op = QueuedGattOp(name, initiate)
        var startNow: QueuedGattOp? = null
        synchronized(gattQueueLock) {
            gattQueue.addLast(op)
            if (activeGattOp == null) {
                activeGattOp = gattQueue.removeFirst()
                startNow = activeGattOp
            }
        }
        startNow?.let { dispatchGattOp(it) }
        return op.result
    }

    private fun dispatchGattOp(op: QueuedGattOp) {
        val ok = runCatching { op.initiate() }.getOrElse { err ->
            Log.w(TAG, "GATT op '${op.name}' threw: ${err.message}")
            false
        }
        if (!ok) {
            completeActiveGattOp(BluetoothGatt.GATT_FAILURE)
        }
    }

    private fun completeActiveGattOp(status: Int, expectedName: String? = null) {
        var current: QueuedGattOp? = null
        var nextOp: QueuedGattOp? = null
        synchronized(gattQueueLock) {
            val active = activeGattOp ?: return
            if (expectedName != null && active.name != expectedName) {
                Log.d(TAG, "Ignoring late GATT callback '$expectedName' while '${active.name}' active")
                return
            }
            current = active
            activeGattOp = if (gattQueue.isNotEmpty()) gattQueue.removeFirst() else null
            nextOp = activeGattOp
        }
        current?.result?.complete(status)
        nextOp?.let { dispatchGattOp(it) }
    }

    private suspend fun runGattOp(name: String, timeoutMs: Long = 1500L, initiate: () -> Boolean): Int {
        val deferred = enqueueGattOp(name, initiate)
        val res = withTimeoutOrNull(timeoutMs) { deferred.await() }
        if (res == null) {
            Log.w(TAG, "GATT op '$name' timed out after ${timeoutMs}ms; advancing queue")
            completeActiveGattOp(ERROR_TIMEOUT, name)
            return ERROR_TIMEOUT
        }
        return res
    }

    private fun clearGattQueue() {
        val drained = mutableListOf<QueuedGattOp>()
        synchronized(gattQueueLock) {
            activeGattOp?.let { drained.add(it) }
            activeGattOp = null
            while (gattQueue.isNotEmpty()) drained.add(gattQueue.removeFirst())
        }
        for (op in drained) {
            op.result.complete(BluetoothGatt.GATT_CONNECTION_CONGESTED)
        }
    }

    private fun handleRxBytes(bytes: ByteArray) {
        synchronized(rxParseLock) {
            bleParser.feed(
                packet = bytes,
                onSysEx = { syx ->
                    if (syx.size <= 2) return@feed
                    val ev = runCatching { parser.receive(syx) }.onFailure { err ->
                        Log.w(TAG, "SysEx parse error (${syx.size}B): ${err.message}")
                    }.getOrNull()
                    if (ev != null) {
                        when (ev) {
                            is RxEvent.Packet -> {
                                if (ev.cmd == ProtocolConst.CMD_CUSTOM_SCENE_SYNC) {
                                    val isUnsolicitedPush = parser.lastPacketTag == 0
                                    org.opengp150.suite.protocol.SceneSyncEvent.decode(ev.body)?.let { syncEv ->
                                        onSceneSync?.invoke(syncEv)
                                    }
                                    if (isUnsolicitedPush) return@feed
                                    // Polled reply (tag != 0): fall through to offer to rxEventQueue without spurious ACK.
                                    enqueueRxEvent(ev)
                                    return@feed
                                }
                                Log.d(TAG, "RX PKT sub=${ev.sub} cmd=0x${ev.cmd.toString(16)} body=${ev.body.size}B tag=${parser.lastPacketTag}")
                                val ack = SysExFramer.buildAckSysEx(parser.lastPacketTag)
                                bleScope.launch { sendRawMidiSerialized(ack, isAck = true) }
                            }
                            is RxEvent.Ack -> {
                                Log.d(TAG, "RX ACK tag=${ev.tag} ok=${ev.ok}")
                            }
                            is RxEvent.Control -> {
                                Log.d(TAG, "RX CTRL kind=${ev.kind}")
                            }
                        }
                        enqueueRxEvent(ev)
                    }
                },
                onShortMidi = { shortMsg ->
                    if (shortMsg.isNotEmpty()) {
                        val st = shortMsg[0].toInt() and 0xF0
                        if (st == 0xC0 && shortMsg.size >= 2) {
                            val newSlot = ((shortMsg[1].toInt() and 0x7F) + 1).coerceIn(1, 99)
                            Log.d(TAG, "RX Short MIDI PC -> P%03d".format(newSlot))
                            onHardwarePresetChanged?.invoke(newSlot)
                        } else if (st == 0xB0 && shortMsg.size >= 3) {
                            Log.d(TAG, "RX Short MIDI CC#${shortMsg[1].toInt() and 0x7F}=${shortMsg[2].toInt() and 0x7F}")
                        }
                    }
                },
            )
        }
    }

    private fun attachGatt(context: Context, device: BluetoothDevice) {
        val cb = object : BluetoothGattCallback() {
            override fun onConnectionStateChange(g: BluetoothGatt, status: Int, newState: Int) {
                Log.d(TAG, "onConnectionStateChange status=$status newState=$newState")
                if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                    bleScope.launch { performHandshake(g) }
                } else {
                    isConnected = false
                    clearGattQueue()
                    if (!readyDeferred.isCompleted) {
                        readyDeferred.complete(false)
                    }
                }
            }

            override fun onMtuChanged(g: BluetoothGatt, mtu: Int, status: Int) {
                Log.d(TAG, "onMtuChanged mtu=$mtu status=$status")
                if (status == BluetoothGatt.GATT_SUCCESS && mtu >= 23) {
                    // JieLi AC6956 BLE-MIDI bridge is rock-solid up to 120-byte ATT payloads
                    maxBlePacketLen = (mtu - 3).coerceIn(20, 120)
                }
                completeActiveGattOp(status, "mtu")
            }

            override fun onServicesDiscovered(g: BluetoothGatt, status: Int) {
                Log.d(TAG, "onServicesDiscovered status=$status services=${g.services?.size ?: 0}")
                completeActiveGattOp(status, "discover")
            }

            override fun onDescriptorWrite(
                g: BluetoothGatt,
                descriptor: BluetoothGattDescriptor,
                status: Int,
            ) {
                Log.d(TAG, "onDescriptorWrite uuid=${descriptor.uuid} status=$status")
                completeActiveGattOp(status, "cccd")
            }

            override fun onCharacteristicWrite(
                g: BluetoothGatt,
                characteristic: BluetoothGattCharacteristic,
                status: Int,
            ) {
                if (status != BluetoothGatt.GATT_SUCCESS) {
                    Log.w(TAG, "onCharacteristicWrite status=$status")
                }
                completeActiveGattOp(status, "write")
            }

            @Suppress("DEPRECATION")
            override fun onCharacteristicChanged(g: BluetoothGatt, c: BluetoothGattCharacteristic) {
                if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
                    c.value?.let { handleRxBytes(it) }
                }
            }

            override fun onCharacteristicChanged(
                g: BluetoothGatt,
                c: BluetoothGattCharacteristic,
                value: ByteArray,
            ) {
                handleRxBytes(value)
            }
        }
        Log.d(TAG, "Connecting GATT to ${device.address} (${label})")
        gatt = device.connectGatt(context, false, cb, BluetoothDevice.TRANSPORT_LE)
    }

    private suspend fun performHandshake(g: BluetoothGatt) {
        try {
            val prioOk = runCatching { g.requestConnectionPriority(BluetoothGatt.CONNECTION_PRIORITY_HIGH) }.getOrDefault(false)
            Log.d(TAG, "requestConnectionPriority(HIGH) -> $prioOk")

            val mtuStatus = runGattOp("mtu", 1500L) { g.requestMtu(517) }
            Log.d(TAG, "MTU step done status=$mtuStatus effectiveChunk=$maxBlePacketLen")

            val discStatus = runGattOp("discover", 3500L) { g.discoverServices() }
            if (discStatus != BluetoothGatt.GATT_SUCCESS) {
                Log.e(TAG, "discoverServices failed status=$discStatus")
                isConnected = false
                readyDeferred.complete(false)
                return
            }

            val svc = g.getService(UUID.fromString(ProtocolConst.BLE_MIDI_SERVICE_UUID))
            val ch = svc?.getCharacteristic(UUID.fromString(ProtocolConst.BLE_MIDI_CHAR_UUID))
            if (ch == null) {
                Log.e(TAG, "BLE MIDI service/char not found! services=${g.services?.map { it.uuid }}")
                isConnected = false
                readyDeferred.complete(false)
                return
            }

            txChar = ch
            rxChar = ch
            val props = ch.properties
            val supportsNoResp = (props and BluetoothGattCharacteristic.PROPERTY_WRITE_NO_RESPONSE) != 0
            val supportsWrite = (props and BluetoothGattCharacteristic.PROPERTY_WRITE) != 0
            val supportsNotify = (props and BluetoothGattCharacteristic.PROPERTY_NOTIFY) != 0
            preferredWriteType = when {
                supportsNoResp -> BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
                supportsWrite -> BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT
                else -> BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
            }
            Log.d(TAG, "Char props=0x${props.toString(16)} writeNoResp=$supportsNoResp write=$supportsWrite notify=$supportsNotify chosenWriteType=$preferredWriteType")

            val notifSet = g.setCharacteristicNotification(ch, true)
            val cccd = ch.getDescriptor(CCCD_UUID)
            Log.d(TAG, "setCharacteristicNotification=$notifSet cccd=${cccd != null}")

            if (cccd != null) {
                val cccdStatus = runGattOp("cccd", 2000L) {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                        val rc = g.writeDescriptor(cccd, BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE)
                        Log.d(TAG, "API33 writeDescriptor rc=$rc")
                        rc == BluetoothStatusCodes.SUCCESS
                    } else {
                        @Suppress("DEPRECATION")
                        cccd.value = BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                        @Suppress("DEPRECATION")
                        g.writeDescriptor(cccd)
                    }
                }
                if (cccdStatus != BluetoothGatt.GATT_SUCCESS) {
                    Log.w(TAG, "CCCD write returned $cccdStatus (proceeding if notifications active)")
                }
            }

            isConnected = true
            Log.d(TAG, "BLE handshake READY (maxBlePacketLen=$maxBlePacketLen)")
            readyDeferred.complete(true)
        } catch (t: Throwable) {
            Log.e(TAG, "Handshake failed: ${t.message}", t)
            isConnected = false
            readyDeferred.complete(false)
        }
    }

    suspend fun awaitReady(timeoutMs: Long = 8000L): Boolean {
        val ready = withTimeoutOrNull(timeoutMs) { readyDeferred.await() } == true
        if (ready) {
            delay(60)
        }
        return ready
    }

    private suspend fun sendRawMidiSerialized(rawMidi: ByteArray, isAck: Boolean = false): Boolean {
        val ch = txChar ?: return false
        val g = gatt ?: return false
        val pkts = BleMidiCodec.pack(rawMidi, maxBlePacketLen)
        val gapMs = if (pkts.size > 1) MULTI_PKT_TX_GAP_MS else MIN_TX_GAP_MS
        for (blePkt in pkts) {
            var status = writePacketOnce(g, ch, blePkt)
            if (status == ERROR_WRITE_BUSY) {
                delay(24)
                status = writePacketOnce(g, ch, blePkt)
            }
            if (status != BluetoothGatt.GATT_SUCCESS && !isAck) {
                Log.w(TAG, "Packet write failed status=$status len=${blePkt.size}")
            }
            delay(gapMs)
        }
        return true
    }

    private suspend fun writePacketOnce(
        g: BluetoothGatt,
        ch: BluetoothGattCharacteristic,
        blePkt: ByteArray,
    ): Int {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            return runGattOp("write", 1500L) {
                val rc = g.writeCharacteristic(ch, blePkt, preferredWriteType)
                if (rc == BluetoothStatusCodes.ERROR_GATT_WRITE_REQUEST_BUSY) {
                    Log.w(TAG, "API33 writeCharacteristic BUSY (201)")
                }
                rc == BluetoothStatusCodes.SUCCESS
            }
        }
        return runGattOp("write", 1500L) {
            @Suppress("DEPRECATION")
            ch.value = blePkt
            ch.writeType = preferredWriteType
            @Suppress("DEPRECATION")
            g.writeCharacteristic(ch)
        }
    }

    private suspend fun exchange(
        sub: Int,
        cmd: Int,
        payload: ByteArray,
        expectReply: Boolean = true,
        waitAck: Boolean = false,
        timeoutMs: Long = 4500L,
        onTxProgress: ((sent: Int, total: Int) -> Unit)? = null,
    ): RxEvent? = withContext(Dispatchers.IO) {
        if (txChar == null || gatt == null || !isConnected) {
            Log.w(TAG, "TX skipped cmd=0x${cmd.toString(16)}: not connected")
            return@withContext null
        }
        ioMutex.withLock {
            if (expectReply || waitAck) {
                rxEventQueue.clear()
            }
            val tag = nextTag
            nextTag = (nextTag % 127) + 1
            val frames = SysExFramer.buildCommandFrames(sub, cmd, payload, tag)
            val hexPreview = payload.take(12).joinToString(" ") { "%02X".format(it) }
            Log.d(TAG, "TX sub=$sub cmd=0x${cmd.toString(16)} tag=$tag frames=${frames.size} payload=[$hexPreview]")

            for ((idx, sysex) in frames.withIndex()) {
                sendRawMidiSerialized(sysex)
                onTxProgress?.invoke(idx + 1, frames.size)
                if (frames.size > 1 && idx + 1 < frames.size) {
                    delay(if (frames.size > 4) 12L else 4L)
                }
            }
            if (!expectReply && !waitAck) return@withLock null

            val deadline = System.currentTimeMillis() + timeoutMs
            while (System.currentTimeMillis() < deadline) {
                val ev = rxEventQueue.poll(80, TimeUnit.MILLISECONDS) ?: continue
                if (expectReply && ev is RxEvent.Packet && ev.cmd == cmd) {
                    return@withLock ev
                }
                if (!expectReply && waitAck && ev is RxEvent.Ack && (ev.tag == tag || ev.tag == 0)) {
                    return@withLock ev
                }
                if (ev is RxEvent.Packet && ev.cmd != cmd) {
                    Log.d(TAG, "Skipping out-of-band packet cmd=0x${ev.cmd.toString(16)} while waiting for 0x${cmd.toString(16)}")
                }
            }
            Log.w(TAG, "Timeout waiting for cmd=0x${cmd.toString(16)} expectReply=$expectReply waitAck=$waitAck")
            null
        }
    }

    private suspend fun exchangePacket(
        sub: Int,
        cmd: Int,
        payload: ByteArray,
        timeoutMs: Long = 1500L,
        onTxProgress: ((sent: Int, total: Int) -> Unit)? = null,
    ): RxEvent.Packet? = exchange(
        sub, cmd, payload,
        expectReply = true, waitAck = false, timeoutMs = timeoutMs, onTxProgress = onTxProgress,
    ) as? RxEvent.Packet

    override suspend fun openSession(): Boolean =
        exchangePacket(0, ProtocolConst.CMD_SESSION_OPEN, byteArrayOf(0x01), timeoutMs = 3000L) != null

    override suspend fun readPreset(slot: Int?): PresetSnapshot? {
        repeat(2) {
            val pkt = exchangePacket(3, ProtocolConst.CMD_PRESET_READ, CmdBuilders.presetRead(slot), timeoutMs = 1200L)
            if (pkt != null) return PresetSnapshot.decode(pkt.body)
        }
        return null
    }

    override suspend fun savePreset(slot: Int, name: String): Boolean {
        val ack = exchange(
            sub = 0,
            cmd = ProtocolConst.CMD_PRESET_SAVE,
            payload = CmdBuilders.presetSave(slot, name),
            expectReply = false,
            waitAck = true,
            timeoutMs = 2500L,
        ) as? RxEvent.Ack
        return ack?.ok == true
    }

    override suspend fun renamePreset(slot: Int, name: String): Boolean {
        val ack = exchange(
            sub = 0,
            cmd = ProtocolConst.CMD_PRESET_RENAME,
            payload = CmdBuilders.presetRename(slot, name),
            expectReply = false,
            waitAck = true,
            timeoutMs = 2500L,
        ) as? RxEvent.Ack
        return ack?.ok == true
    }

    override suspend fun setBlockPower(slot: Int, enabled: Boolean) {
        exchange(0, ProtocolConst.CMD_FX_POWER, CmdBuilders.fxPower(slot, enabled), expectReply = false, waitAck = false)
    }

    override suspend fun setBlockEffect(slot: Int, effectId: Long) {
        exchange(0, ProtocolConst.CMD_FX_SELECT, CmdBuilders.fxSelect(slot, effectId), expectReply = false, waitAck = false)
    }

    override suspend fun setBlockParam(slot: Int, effectId: Long, paramIdx: Int, value: Float) {
        exchange(0, ProtocolConst.CMD_FX_PARAM, CmdBuilders.fxParam(slot, effectId, paramIdx, value), expectReply = false, waitAck = false)
    }

    override suspend fun setChainOrder(order: IntArray) {
        exchange(0, ProtocolConst.CMD_CHAIN_ORDER, CmdBuilders.chainOrder(order), expectReply = false, waitAck = false)
    }

    override suspend fun getGlobal() =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_GLOBAL, byteArrayOf(0))?.let { GlobalSettings.decode(it.body) }

    override suspend fun setGlobal(g: GlobalSettings) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_GLOBAL, byteArrayOf(1) + g.encode())?.let { GlobalSettings.decode(it.body) }

    override suspend fun getCtrlMap() =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_CTRL_MAP, byteArrayOf(0))?.let {
            org.opengp150.suite.protocol.PresetControlMap.decode(it.body)
        }

    override suspend fun setCtrlMap(m: org.opengp150.suite.protocol.PresetControlMap) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_CTRL_MAP, byteArrayOf(1) + m.encode())?.let {
            org.opengp150.suite.protocol.PresetControlMap.decode(it.body)
        }

    override suspend fun getTuner() =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_TUNER, byteArrayOf(0))?.let { TunerState.decode(it.body) }

    override suspend fun setTuner(t: TunerState) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_TUNER, byteArrayOf(1) + t.encode())?.let { TunerState.decode(it.body) }

    override suspend fun getDrum() =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_DRUM, byteArrayOf(0))?.let { org.opengp150.suite.protocol.DrumState.decode(it.body) }

    override suspend fun setDrum(d: org.opengp150.suite.protocol.DrumState) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_DRUM, byteArrayOf(1) + d.encode())?.let { org.opengp150.suite.protocol.DrumState.decode(it.body) }

    override suspend fun getSetlist(listIdx: Int): org.opengp150.suite.protocol.Setlist? {
        val li = listIdx.coerceIn(0, 7)
        var name = "Setlist"
        var count = 0
        val songs = MutableList(32) { org.opengp150.suite.protocol.SongEntry() }
        for (chunk in 0 until 4) {
            val start = chunk * 8
            val pkt = exchangePacket(3, ProtocolConst.CMD_CUSTOM_SETLIST, byteArrayOf(0, li.toByte(), start.toByte(), 8)) ?: return null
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
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_SETLIST, meta) ?: return false
        for (si in 0 until sl.songCount.coerceIn(0, 32)) {
            val s = sl.songs[si]
            val row = ByteArray(23)
            row[0] = 1; row[1] = li.toByte(); row[2] = si.toByte()
            row[3] = s.presetIdx.coerceIn(1, 99).toByte()
            row[4] = s.defaultScene.coerceIn(0, 3).toByte()
            row[5] = (s.bpmTenths and 0xFF).toByte(); row[6] = ((s.bpmTenths ushr 8) and 0xFF).toByte()
            val sn = s.name.toByteArray(Charsets.UTF_8)
            for (i in 0 until 16) row[7 + i] = if (i < sn.size) sn[i] else 0
            exchangePacket(3, ProtocolConst.CMD_CUSTOM_SETLIST, row) ?: return false
        }
        return exchangePacket(3, ProtocolConst.CMD_CUSTOM_SETLIST, byteArrayOf(3, li.toByte())) != null
    }

    override suspend fun selectSetlistSong(listIdx: Int, songIdx: Int): Boolean =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_SETLIST, byteArrayOf(2, listIdx.coerceIn(0, 7).toByte(), songIdx.coerceIn(0, 31).toByte())) != null

    override suspend fun factoryReset(scope: Int): Boolean =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_FACTORY_RESET, byteArrayOf(scope.coerceIn(0, 2).toByte())) != null

    override suspend fun listUserFx(): List<UserFxSlot> {
        val pkt = exchangePacket(3, ProtocolConst.CMD_CUSTOM_USER_FX, byteArrayOf(0), timeoutMs = 6000L)
            ?: return List(BlockCatalog.USER_FX_SLOTS) { UserFxSlot.empty(it) }
        return List(BlockCatalog.USER_FX_SLOTS) { i ->
            UserFxSlot.decode(pkt.body, i * UserFxSlot.WIRE_LEN) ?: UserFxSlot.empty(i)
        }
    }

    override suspend fun classifyUserFx(slot: Int, newCat: Int): UserFxSlot? {
        val pkt = exchangePacket(
            3,
            ProtocolConst.CMD_CUSTOM_USER_FX,
            byteArrayOf(2, slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1).toByte(), BlockCatalog.userFxCatNormalize(newCat).toByte()),
        ) ?: return null
        return UserFxSlot.decode(pkt.body)
    }

    override suspend fun assignUserFx(slot: Int, chainSlot0Based: Int): UserFxSlot? {
        val pkt = exchangePacket(
            3,
            ProtocolConst.CMD_CUSTOM_USER_FX,
            byteArrayOf(4, slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1).toByte(), chainSlot0Based.coerceIn(0, 11).toByte()),
        ) ?: return null
        return UserFxSlot.decode(pkt.body)
    }

    override suspend fun deleteUserFx(slot: Int): UserFxSlot? {
        val pkt = exchangePacket(
            3,
            ProtocolConst.CMD_CUSTOM_USER_FX,
            byteArrayOf(3, slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1).toByte()),
        ) ?: return null
        return UserFxSlot.decode(pkt.body)
    }

    private fun decodeStomps(body: ByteArray): Pair<Int, List<StompAssign>>? =
        if (body.size < 1 + 12 * StompAssign.WIRE_LEN) null
        else (body[0].toInt() and 0xFF).coerceIn(0, 4) to List(12) {
            StompAssign.decode(body, 1 + it * StompAssign.WIRE_LEN) ?: StompAssign()
        }

    private fun decodeCc(body: ByteArray): Pair<MidiLearnState, List<MidiCcParamMap>>? =
        if (body.size < MidiLearnState.WIRE_LEN + 12 * MidiCcParamMap.WIRE_LEN) null
        else (MidiLearnState.decode(body, 0) ?: MidiLearnState.Idle) to List(12) {
            MidiCcParamMap.decode(body, MidiLearnState.WIRE_LEN + it * MidiCcParamMap.WIRE_LEN) ?: MidiCcParamMap()
        }

    override suspend fun getStompConfig() =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(0))?.let { decodeStomps(it.body) }

    override suspend fun setStompSlot(idx: Int, assign: StompAssign) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(1, idx.toByte()) + assign.encode())?.let { decodeStomps(it.body) }

    override suspend fun setFootswitchMode(mode: Int) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(3, mode.toByte()))?.let { decodeStomps(it.body) }

    override suspend fun triggerStomp(idx: Int, pressed: Boolean) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_MIDI_STOMP, byteArrayOf(4, idx.toByte(), if (pressed) 1 else 0))?.let { decodeStomps(it.body) }

    override suspend fun getCcMaps() =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(0))?.let { decodeCc(it.body) }

    override suspend fun setCcMap(idx: Int, map: MidiCcParamMap) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(1, idx.toByte()) + map.encode())?.let { decodeCc(it.body) }

    override suspend fun armMidiLearnStomp(slot: Int) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 1, slot.toByte()))?.let { decodeCc(it.body) }

    override suspend fun armMidiLearnParam(mapIdx: Int, blockSlot: Int, paramIdx: Int) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 2, mapIdx.toByte(), blockSlot.toByte(), paramIdx.toByte()))?.let { decodeCc(it.body) }

    override suspend fun cancelMidiLearn() =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_MIDI_CC_MAP, byteArrayOf(3, 0))?.let { decodeCc(it.body) }

    override suspend fun getActiveScene() =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_SCENES, byteArrayOf(0))?.let { org.opengp150.suite.protocol.PresetScenesWire.decodeActiveScene(it.body) }

    override suspend fun getSceneSync(): org.opengp150.suite.protocol.SceneSyncEvent? =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_SCENE_SYNC, byteArrayOf(0), timeoutMs = 800L)
            ?.let { org.opengp150.suite.protocol.SceneSyncEvent.decode(it.body) }

    override suspend fun selectScene(sceneIdx: Int) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_SCENES, byteArrayOf(1, sceneIdx.coerceIn(0, 3).toByte()))?.let { org.opengp150.suite.protocol.PresetScenesWire.decodeActiveScene(it.body) }

    override suspend fun copyScene(srcIdx: Int, dstIdx: Int) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_SCENES, byteArrayOf(3, srcIdx.coerceIn(0, 3).toByte(), dstIdx.coerceIn(0, 3).toByte()))?.let { org.opengp150.suite.protocol.PresetScenesWire.decodeActiveScene(it.body) }

    override suspend fun resetScene(sceneIdx: Int) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_SCENES, byteArrayOf(4, sceneIdx.coerceIn(0, 3).toByte()))?.let { org.opengp150.suite.protocol.PresetScenesWire.decodeActiveScene(it.body) }

    override suspend fun getLooperStatus() =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_LOOPER, byteArrayOf(0))?.let { org.opengp150.suite.protocol.LooperStatus.decode(it.body) }

    override suspend fun looperAction(op: Int) =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_LOOPER, byteArrayOf(1, op.toByte()))?.let { org.opengp150.suite.protocol.LooperStatus.decode(it.body) }

    override suspend fun setLooperConfig(levelPct: Int, feedbackPct: Int, postFx: Boolean) =
        exchangePacket(
            3,
            ProtocolConst.CMD_CUSTOM_LOOPER,
            byteArrayOf(2, levelPct.coerceIn(0, 100).toByte(), feedbackPct.coerceIn(0, 100).toByte(), if (postFx) 1 else 0),
        )?.let { org.opengp150.suite.protocol.LooperStatus.decode(it.body) }

    override suspend fun getMidiDiag() =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_MIDI_DIAG, byteArrayOf(0))?.let { MidiDiagSnapshot.decode(it.body) }

    override suspend fun getCustomInfo() =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_INFO, byteArrayOf())?.let { CustomFwInfoSnapshot.decode(it.body) }

    override suspend fun getTelemetry(grSlot: Int?): TelemetrySnapshot? {
        val req = byteArrayOf(1, (grSlot?.takeIf { it in 0..11 } ?: 0xFF).toByte())
        return exchangePacket(3, ProtocolConst.CMD_CUSTOM_TELEMETRY, req, timeoutMs = 600L)
            ?.let { TelemetrySnapshot.decode(it.body) }
    }

    override suspend fun getExtDiag(): org.opengp150.suite.protocol.ExtDiagSnapshot? =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_EXT_DIAG, byteArrayOf(), timeoutMs = 600L)
            ?.let { org.opengp150.suite.protocol.ExtDiagSnapshot.decode(it.body) }

    override suspend fun getCustomLcdLayout(screenId: Int): org.opengp150.suite.protocol.CustomLcdLayout? =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_LCD_LAYOUT, byteArrayOf(0, screenId.coerceIn(0, 2).toByte()), timeoutMs = 1500L)
            ?.let { org.opengp150.suite.protocol.CustomLcdLayout.decode(it.body) }

    override suspend fun setCustomLcdLayout(layout: org.opengp150.suite.protocol.CustomLcdLayout): org.opengp150.suite.protocol.CustomLcdLayout? =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_LCD_LAYOUT, byteArrayOf(1) + layout.encode(), timeoutMs = 2500L)
            ?.let { org.opengp150.suite.protocol.CustomLcdLayout.decode(it.body) }

    override suspend fun resetCustomLcdLayout(templateIdx: Int, screenId: Int): org.opengp150.suite.protocol.CustomLcdLayout? =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_LCD_LAYOUT, byteArrayOf(2, templateIdx.coerceIn(0, 6).toByte(), screenId.coerceIn(0, 2).toByte()), timeoutMs = 1500L)
            ?.let { org.opengp150.suite.protocol.CustomLcdLayout.decode(it.body) }

    override suspend fun getWhitebox(): org.opengp150.suite.protocol.WhiteboxSpec? =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_WHITEBOX, byteArrayOf(0), timeoutMs = 1200L)
            ?.let { org.opengp150.suite.protocol.WhiteboxSpec.decode(it.body) }

    override suspend fun setWhitebox(spec: org.opengp150.suite.protocol.WhiteboxSpec): org.opengp150.suite.protocol.WhiteboxSpec? =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_WHITEBOX, byteArrayOf(1) + spec.encode(), timeoutMs = 1800L)
            ?.let { org.opengp150.suite.protocol.WhiteboxSpec.decode(it.body) }

    override suspend fun getNamDiag(): org.opengp150.suite.protocol.NamDiagSnapshot? =
        exchangePacket(3, ProtocolConst.CMD_CUSTOM_NAM_DIAG, byteArrayOf(), timeoutMs = 800L)
            ?.let { org.opengp150.suite.protocol.NamDiagSnapshot.decode(it.body) }

    override suspend fun readPresetNamesBatch(startSlot: Int, count: Int): List<Pair<Int, String>> {
        val s = startSlot.coerceIn(1, 99)
        val c = count.coerceIn(1, 16)
        val pkt = exchangePacket(
            3,
            ProtocolConst.CMD_CUSTOM_PRESET_NAMES,
            byteArrayOf(s.toByte(), c.toByte()),
            timeoutMs = 3500L,
        ) ?: return emptyList()
        return TelemetrySnapshot.decodePresetNamesBatch(pkt.body)
    }

    override suspend fun getLibrarySlots(isNam: Boolean): List<Pair<Int, String>> {
        val cmd = if (isNam) ProtocolConst.CMD_SLOTS_NAM else ProtocolConst.CMD_SLOTS_CAB
        val count = if (isNam) BlockCatalog.NAM_BANK else 10
        val pkt = exchangePacket(3, cmd, byteArrayOf((cmd and 0xFF).toByte(), 0x10, 0x02, 0x00), timeoutMs = 6000L)
            ?: return List(count) { it to "(Empty)" }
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
        val pkt = exchangePacket(3, ProtocolConst.CMD_CUSTOM_AUDIO_CFG, req) ?: return null
        if (pkt.body.size < 6) return null
        val rSr = (pkt.body[0].toInt() and 0xFF) or
            ((pkt.body[1].toInt() and 0xFF) shl 8) or
            ((pkt.body[2].toInt() and 0xFF) shl 16) or
            ((pkt.body[3].toInt() and 0xFF) shl 24)
        val rTaps = (pkt.body[4].toInt() and 0xFF) or ((pkt.body[5].toInt() and 0xFF) shl 8)
        return rSr to rTaps
    }

    override fun lastErrorMessage(): String? = lastError

    override suspend fun sendRawMidi(bytes: ByteArray): Boolean = withContext(Dispatchers.IO) {
        if (txChar == null || gatt == null || !isConnected || bytes.isEmpty()) {
            return@withContext false
        }
        ioMutex.withLock {
            sendRawMidiSerialized(bytes, isAck = false)
        }
    }

    override suspend fun bulkTransfer(
        target: BulkTarget,
        slot: Int,
        data: ByteArray,
        onProgress: (Float, String) -> Unit,
    ): Result<BulkStatus> {
        lastError = null
        val adapter = object : BulkLinkAdapter {
            override val transportLabel: String = "BLE"

            override suspend fun sendCommandAndWaitStatus(payload: ByteArray, timeoutMs: Long): BulkStatus? {
                val pkt = exchangePacket(3, ProtocolConst.CMD_CUSTOM_BULK_XFER, payload, timeoutMs = timeoutMs)
                    ?: return null
                return BulkStatus.decode(pkt.body)
            }

            override suspend fun sendChunkFireAndForget(payload: ByteArray): Boolean {
                if (txChar == null || gatt == null || !isConnected) return false
                ioMutex.withLock {
                    val tag = nextTag
                    nextTag = (nextTag % 127) + 1
                    val frames = SysExFramer.buildCommandFrames(3, ProtocolConst.CMD_CUSTOM_BULK_XFER, payload, tag)
                    for (sysex in frames) {
                        if (!sendRawMidiSerialized(sysex)) return false
                    }
                }
                return true
            }

            override suspend fun waitStatusUpdate(timeoutMs: Long): BulkStatus? = withContext(Dispatchers.IO) {
                val deadline = System.currentTimeMillis() + timeoutMs
                while (System.currentTimeMillis() < deadline) {
                    val ev = rxEventQueue.poll(80, TimeUnit.MILLISECONDS) ?: continue
                    if (ev is RxEvent.Packet && ev.cmd == ProtocolConst.CMD_CUSTOM_BULK_XFER) {
                        return@withContext BulkStatus.decode(ev.body)
                    }
                }
                null
            }
        }
        val res = BulkTransferRunner.run(
            adapter = adapter,
            target = target,
            slot = slot,
            data = data,
            windowChunks = org.opengp150.suite.protocol.BulkConst.BLE_WINDOW_CHUNKS,
            interChunkDelayMs = 10L,
            isBle = true,
            onProgress = onProgress,
        )
        lastError = res.exceptionOrNull()?.message
        return res
    }

    override suspend fun uploadLibraryAsset(
        isNam: Boolean,
        slot: Int,
        name: String,
        rawBytes: ByteArray,
        onProgress: (Float, String) -> Unit,
    ): Boolean {
        lastError = null
        val label = if (isNam) "NAM" else "IR"
        val record = AssetPrep.createImportRecord(isNam, slot, name, rawBytes)
        val target = if (isNam) BulkTarget.NAM else BulkTarget.CAB_IR
        onProgress(0.03f, "Preparing $label '$name' for BLE upload...")
        val bulkRes = bulkTransfer(target, slot, record, onProgress)
        if (bulkRes.isSuccess) {
            onProgress(1f, "Uploaded $label '$name' to slot #${slot + 1}.")
            return true
        }
        val errMsg = bulkRes.exceptionOrNull()?.message.orEmpty()
        if (!errMsg.contains("0x330E6")) {
            lastError = errMsg
            return false
        }

        // Fallback only for older firmware lacking 0x330E6
        val cmd = if (isNam) ProtocolConst.CMD_UPLOAD_NAM else ProtocolConst.CMD_UPLOAD_CAB
        onProgress(0.05f, "Streaming $label '$name' over BLE (legacy)...")
        val ack = exchange(
            sub = 1,
            cmd = cmd,
            payload = record,
            expectReply = false,
            waitAck = true,
            timeoutMs = 30_000L,
            onTxProgress = { sent, total ->
                if (sent >= total) {
                    onProgress(0.92f, "Sent $total/$total BLE frames — saving to flash...")
                } else {
                    onProgress(0.05f + 0.85f * sent / total.coerceAtLeast(1), "Uploading $label via BLE ($sent/$total frames)...")
                }
            },
        ) as? RxEvent.Ack
        val ok = ack?.ok == true
        if (ok) {
            onProgress(1f, "Uploaded $label '$name' to slot #${slot + 1}.")
        } else {
            lastError = "Legacy BLE upload timed out waiting for flash commit ACK"
        }
        return ok
    }

    override fun close() {
        isConnected = false
        onHardwarePresetChanged = null
        onSceneSync = null
        clearGattQueue()
        rxEventQueue.clear()
        if (!readyDeferred.isCompleted) {
            readyDeferred.complete(false)
        }
        val g = gatt
        gatt = null
        txChar = null
        rxChar = null
        runCatching {
            g?.disconnect()
            g?.close()
        }
        bleScope.cancel()
    }

    companion object {
        private const val MAX_RX_QUEUE = 256
        private const val MIN_TX_GAP_MS = 6L
        private const val MULTI_PKT_TX_GAP_MS = 10L
        private const val ERROR_WRITE_BUSY = 201
        private const val ERROR_TIMEOUT = -99

        fun connect(context: Context, device: BluetoothDevice, displayName: String? = null): BleMidiTransport {
            val clean = displayName?.takeIf { it.isNotBlank() } ?: device.name?.takeIf { it.isNotBlank() } ?: device.address
            val t = BleMidiTransport("GP-150 BLE ($clean)")
            t.attachGatt(context, device)
            return t
        }
    }
}
