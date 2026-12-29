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
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.Context
import android.os.Build
import android.os.ParcelUuid
import android.util.Log
import java.util.UUID
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.opengp150.suite.protocol.BleMidiStreamParser
import org.opengp150.suite.protocol.ProtocolConst

private const val BRIDGE_TAG = "OpenGP150BleBridge"
private val BRIDGE_MIDI_SVC_UUID = UUID.fromString(ProtocolConst.BLE_MIDI_SERVICE_UUID)
private val BRIDGE_MIDI_CHAR_UUID = UUID.fromString(ProtocolConst.BLE_MIDI_CHAR_UUID)
private val BRIDGE_CCCD_UUID = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")

/**
 * Low-latency BLE MIDI Controller Bridge.
 *
 * Connects to any external wireless BLE MIDI controller advertising the standard MMA BLE MIDI
 * GATT service (03B80E5A-EDE8-4B33-A751-6CE34EC4C700), decodes its incoming timestamped packets
 * via BleMidiStreamParser, and forwards short channel MIDI messages (CC, PC, Note, PitchBend)
 * directly to the active GP-150 transport (USB-OTG or BLE).
 */
@SuppressLint("MissingPermission")
class BleMidiBridge(
    private val onShortMidiEvent: (ByteArray) -> Unit,
    private val onConnectionChanged: (connected: Boolean, label: String?) -> Unit = { _, _ -> },
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val parser = BleMidiStreamParser()
    private val parseLock = Any()
    private var gatt: BluetoothGatt? = null

    @Volatile
    var isConnected: Boolean = false
        private set

    @Volatile
    var connectedName: String? = null
        private set

    suspend fun connect(context: Context, device: BluetoothDevice, displayName: String? = null): Boolean {
        disconnect()
        val label = displayName?.takeIf { it.isNotBlank() }
            ?: runCatching { device.name }.getOrNull()?.takeIf { it.isNotBlank() }
            ?: device.address
        val ready = CompletableDeferred<Boolean>()
        val cb = object : BluetoothGattCallback() {
            override fun onConnectionStateChange(g: BluetoothGatt, status: Int, newState: Int) {
                if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                    if (!g.discoverServices()) {
                        ready.complete(false)
                    }
                } else {
                    isConnected = false
                    connectedName = null
                    if (!ready.isCompleted) ready.complete(false)
                    onConnectionChanged(false, null)
                }
            }

            override fun onServicesDiscovered(g: BluetoothGatt, status: Int) {
                if (status != BluetoothGatt.GATT_SUCCESS) {
                    ready.complete(false)
                    return
                }
                val svc = g.getService(BRIDGE_MIDI_SVC_UUID)
                val ch = svc?.getCharacteristic(BRIDGE_MIDI_CHAR_UUID)
                if (ch == null) {
                    Log.w(BRIDGE_TAG, "BLE MIDI service/char missing on $label")
                    ready.complete(false)
                    return
                }
                g.setCharacteristicNotification(ch, true)
                val desc = ch.getDescriptor(BRIDGE_CCCD_UUID)
                if (desc != null) {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                        g.writeDescriptor(desc, BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE)
                    } else {
                        @Suppress("DEPRECATION")
                        desc.value = BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                        @Suppress("DEPRECATION")
                        g.writeDescriptor(desc)
                    }
                } else {
                    isConnected = true
                    connectedName = label
                    ready.complete(true)
                    onConnectionChanged(true, label)
                }
            }

            override fun onDescriptorWrite(
                g: BluetoothGatt,
                descriptor: BluetoothGattDescriptor,
                status: Int,
            ) {
                val ok = status == BluetoothGatt.GATT_SUCCESS
                isConnected = ok
                connectedName = if (ok) label else null
                if (!ready.isCompleted) ready.complete(ok)
                onConnectionChanged(ok, if (ok) label else null)
            }

            @Deprecated("Deprecated in API 33")
            override fun onCharacteristicChanged(g: BluetoothGatt, ch: BluetoothGattCharacteristic) {
                if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU && ch.uuid == BRIDGE_MIDI_CHAR_UUID) {
                    @Suppress("DEPRECATION")
                    val v = ch.value ?: return
                    forwardPacket(v)
                }
            }

            override fun onCharacteristicChanged(
                g: BluetoothGatt,
                ch: BluetoothGattCharacteristic,
                value: ByteArray,
            ) {
                if (ch.uuid == BRIDGE_MIDI_CHAR_UUID) {
                    forwardPacket(value)
                }
            }
        }

        val appCtx = context.applicationContext
        val g = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            device.connectGatt(appCtx, false, cb, BluetoothDevice.TRANSPORT_LE)
        } else {
            device.connectGatt(appCtx, false, cb)
        }
        if (g == null) return false
        gatt = g

        val ok = withTimeoutOrNull(8000L) { ready.await() } == true
        if (!ok) {
            disconnect()
        }
        return ok
    }

    private fun forwardPacket(packet: ByteArray) {
        synchronized(parseLock) {
            parser.feed(
                packet = packet,
                onShortMidi = { msg ->
                    if (msg.isNotEmpty()) {
                        onShortMidiEvent(msg)
                    }
                },
                onSysEx = { /* Controller bridge forwards short channel MIDI only */ },
            )
        }
    }

    fun disconnect() {
        val wasConnected = isConnected || gatt != null
        isConnected = false
        connectedName = null
        synchronized(parseLock) { parser.reset() }
        val g = gatt
        gatt = null
        runCatching {
            g?.disconnect()
            g?.close()
        }
        if (wasConnected) {
            onConnectionChanged(false, null)
        }
    }

    fun close() {
        disconnect()
        scope.cancel()
    }

    companion object {
        suspend fun scanControllers(
            context: Context,
            durationMs: Long = 3500L,
            onUpdate: (List<DiscoveredBleDevice>) -> Unit = {},
        ): Result<List<DiscoveredBleDevice>> = withContext(Dispatchers.IO) {
            val mgr = context.getSystemService(Context.BLUETOOTH_SERVICE) as? BluetoothManager
                ?: return@withContext Result.failure(IllegalStateException("Bluetooth service unavailable."))
            val adapter = mgr.adapter
                ?: return@withContext Result.failure(IllegalStateException("No Bluetooth adapter available."))
            if (!adapter.isEnabled) {
                return@withContext Result.failure(IllegalStateException("Bluetooth is disabled."))
            }
            val scanner = adapter.bluetoothLeScanner
                ?: return@withContext Result.failure(IllegalStateException("BLE scanner unavailable."))

            val found = linkedMapOf<String, DiscoveredBleDevice>()
            fun sorted(): List<DiscoveredBleDevice> =
                found.values.sortedByDescending { it.rssi }

            val filter = ScanFilter.Builder()
                .setServiceUuid(ParcelUuid(BRIDGE_MIDI_SVC_UUID))
                .build()
            val settings = ScanSettings.Builder()
                .setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY)
                .build()

            val cb = object : ScanCallback() {
                override fun onScanResult(callbackType: Int, result: ScanResult) {
                    val dev = result.device ?: return
                    val rawName = result.scanRecord?.deviceName ?: runCatching { dev.name }.getOrNull().orEmpty()
                    if (BleMidiScanner.looksLikeGp150Name(rawName)) return
                    val label = rawName.ifBlank { "BT MIDI Controller (${dev.address})" }
                    val item = DiscoveredBleDevice(
                        device = dev,
                        name = label,
                        address = dev.address,
                        rssi = result.rssi,
                        isGp150 = false,
                    )
                    synchronized(found) {
                        val ex = found[dev.address]
                        if (ex == null || item.rssi > ex.rssi) {
                            found[dev.address] = item
                        }
                    }
                    val snap = synchronized(found) { sorted() }
                    onUpdate(snap)
                }
            }

            try {
                scanner.startScan(listOf(filter), settings, cb)
                delay(durationMs)
            } catch (se: SecurityException) {
                return@withContext Result.failure(IllegalStateException("Bluetooth scan permission denied.", se))
            } catch (t: Throwable) {
                return@withContext Result.failure(t)
            } finally {
                runCatching { scanner.stopScan(cb) }
            }
            Result.success(synchronized(found) { sorted() })
        }
    }
}
