// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite

import android.bluetooth.BluetoothDevice
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.protocol.MidiCcParamMap
import org.opengp150.suite.protocol.MidiDiagSnapshot
import org.opengp150.suite.protocol.MidiLearnState
import org.opengp150.suite.protocol.PresetMidiConfig
import org.opengp150.suite.protocol.PresetSnapshot
import org.opengp150.suite.protocol.StompAssign
import org.opengp150.suite.protocol.TunerState
import org.opengp150.suite.transport.BleMidiScanner
import org.opengp150.suite.transport.BleMidiTransport
import org.opengp150.suite.transport.DemoTransport
import org.opengp150.suite.transport.DiscoveredBleDevice
import org.opengp150.suite.transport.Gp150Transport
import org.opengp150.suite.transport.TransportKind
import org.opengp150.suite.transport.UsbMidiTransport

class MainViewModel : ViewModel() {
    var transport: Gp150Transport = DemoTransport()
        private set

    var connectionKind by mutableStateOf(TransportKind.DEMO)
        private set
    var connectionLabel by mutableStateOf(transport.label)
        private set
    var statusText by mutableStateOf("Ready — Demo Mode (Connect GP-150 via BLE or USB-C OTG)")
        private set

    var isBleScanning by mutableStateOf(false)
        private set
    var isBleConnecting by mutableStateOf(false)
        private set
    var showBleDialog by mutableStateOf(false)
    var bleError by mutableStateOf<String?>(null)
        private set
    var discoveredBleDevices by mutableStateOf<List<DiscoveredBleDevice>>(emptyList())
        private set
    private var bleJob: Job? = null

    var preset by mutableStateOf(PresetSnapshot(1, "OpenGP150 Clean", IntArray(12) { it }, IntArray(12), emptyList()))
        private set
    var selectedBlock by mutableIntStateOf(4)
    var selectedStomp by mutableIntStateOf(0)

    var global by mutableStateOf(GlobalSettings())
        private set
    var tuner by mutableStateOf(TunerState())
        private set
    var stomps by mutableStateOf(PresetMidiConfig.defaultStomps())
        private set
    var ccMaps by mutableStateOf(List(12) { MidiCcParamMap() })
        private set
    var learnState by mutableStateOf<MidiLearnState>(MidiLearnState.Idle)
        private set
    var midiDiag by mutableStateOf(MidiDiagSnapshot())
        private set
    var namSlots by mutableStateOf(List(10) { it to "(Empty)" })
        private set
    var cabSlots by mutableStateOf(List(10) { it to "(Empty)" })
        private set

    init {
        viewModelScope.launch {
            refreshAll()
            while (true) {
                delay(250)
                if (learnState is MidiLearnState.ArmedStomp || learnState is MidiLearnState.ArmedParam || connectionKind != TransportKind.DEMO) {
                    transport.getMidiDiag()?.let { md ->
                        val rxChanged = md.usbMidiRx != midiDiag.usbMidiRx ||
                            md.bleMidiRx != midiDiag.bleMidiRx ||
                            md.trsMidiRx != midiDiag.trsMidiRx ||
                            md.stompActiveMask != midiDiag.stompActiveMask
                        midiDiag = md
                        if (md.learn !is MidiLearnState.Idle || learnState !is MidiLearnState.Idle) {
                            learnState = md.learn
                        }
                        if (rxChanged) {
                            refreshPresetAndMidi()
                        }
                    }
                }
            }
        }
    }

    fun switchToDemo() {
        transport.close()
        transport = DemoTransport()
        connectionKind = TransportKind.DEMO
        connectionLabel = transport.label
        statusText = "Connected to Offline GP-150 Simulator"
        viewModelScope.launch { refreshAll() }
    }

    fun tryConnectUsb(context: Context): Boolean {
        val dev = UsbMidiTransport.findDevice(context) ?: run {
            statusText = "No GP-150 detected on USB-C OTG"
            return false
        }
        val usb = UsbMidiTransport.open(context, dev) ?: run {
            statusText = "USB OTG permission or MIDI endpoint not ready"
            return false
        }
        transport.close()
        transport = usb
        connectionKind = TransportKind.USB_OTG
        connectionLabel = usb.label
        statusText = "Connected: ${usb.label}"
        viewModelScope.launch {
            transport.openSession()
            refreshAll()
        }
        return true
    }

    fun openBleScanner(context: Context) {
        showBleDialog = true
        if (!isBleScanning && !isBleConnecting) {
            startBleScan(context)
        }
    }

    fun startBleScan(context: Context) {
        if (isBleScanning || isBleConnecting) return
        bleJob?.cancel()
        bleError = null
        isBleScanning = true
        statusText = "Scanning Bluetooth LE MIDI devices..."
        bleJob = viewModelScope.launch {
            val res = BleMidiScanner.scan(context.applicationContext, durationMs = 3500L) { partial ->
                viewModelScope.launch {
                    discoveredBleDevices = partial
                }
            }
            isBleScanning = false
            res.onSuccess { devs ->
                discoveredBleDevices = devs
                statusText = if (devs.isEmpty()) {
                    "No BLE MIDI devices found (enable Bluetooth on GP-150 Setup)"
                } else {
                    "Found ${devs.size} BLE MIDI device(s) — tap to connect"
                }
            }.onFailure { err ->
                bleError = err.message ?: "Bluetooth scan failed"
                statusText = bleError ?: "Bluetooth scan failed"
            }
        }
    }

    fun connectBleDevice(context: Context, device: BluetoothDevice, displayName: String) {
        if (isBleConnecting) return
        bleJob?.cancel()
        isBleScanning = false
        isBleConnecting = true
        bleError = null
        statusText = "Connecting BLE MIDI: $displayName..."
        bleJob = viewModelScope.launch {
            val ble = BleMidiTransport.connect(context.applicationContext, device, displayName)
            val ready = ble.awaitReady(timeoutMs = 8000L)
            if (!ready) {
                ble.close()
                isBleConnecting = false
                val msg = "BLE MIDI service handshake timed out for $displayName"
                bleError = msg
                statusText = msg
                return@launch
            }
            val sessionOk = ble.openSession()
            if (!sessionOk) {
                ble.close()
                isBleConnecting = false
                val msg = "No SysEx response from $displayName (check GP-150 Bluetooth ON)"
                bleError = msg
                statusText = msg
                return@launch
            }
            transport.close()
            transport = ble
            connectionKind = TransportKind.BLE_MIDI
            connectionLabel = ble.label
            statusText = "Connected wirelessly: ${ble.label}"
            isBleConnecting = false
            showBleDialog = false
            refreshAll()
        }
    }

    fun refreshAll() {
        viewModelScope.launch {
            refreshPresetAndMidi()
            transport.getGlobal()?.let { global = it }
            transport.getTuner()?.let { tuner = it }
            namSlots = transport.getLibrarySlots(isNam = true)
            cabSlots = transport.getLibrarySlots(isNam = false)
        }
    }

    private suspend fun refreshPresetAndMidi() {
        transport.readPreset(null)?.let { preset = it }
        transport.getStompConfig()?.let { (fm, list) ->
            global = global.copy(footswitchMode = fm)
            stomps = list
        }
        transport.getCcMaps()?.let { (lrn, maps) ->
            learnState = lrn
            ccMaps = maps
        }
        transport.getMidiDiag()?.let { midiDiag = it }
    }

    fun switchPresetSlot(slot: Int) {
        viewModelScope.launch {
            transport.readPreset(slot.coerceIn(1, 99))?.let { preset = it }
            refreshPresetAndMidi()
        }
    }

    fun toggleBlockPower(slot: Int) {
        val cur = preset.modules.getOrNull(slot) ?: return
        val next = !cur.enabled
        val updatedMods = preset.modules.map { if (it.slot == slot) it.copy(enabled = next) else it }
        preset = preset.copy(modules = updatedMods)
        viewModelScope.launch { transport.setBlockPower(slot, next) }
    }

    fun updateBlockParam(slot: Int, paramIdx: Int, value: Float) {
        val mod = preset.modules.getOrNull(slot) ?: return
        mod.params[paramIdx] = value
        preset = preset.copy(modules = preset.modules.toList())
        viewModelScope.launch { transport.setBlockParam(slot, mod.effectId, paramIdx, value) }
    }

    fun updateGlobal(next: GlobalSettings) {
        global = next
        viewModelScope.launch { transport.setGlobal(next)?.let { global = it } }
    }

    fun updateTuner(next: TunerState) {
        tuner = next
        viewModelScope.launch { transport.setTuner(next)?.let { tuner = it } }
    }

    fun setFootswitchMode(mode: Int) {
        global = global.copy(footswitchMode = mode.coerceIn(0, 1))
        viewModelScope.launch {
            transport.setFootswitchMode(mode)?.let { (fm, list) ->
                global = global.copy(footswitchMode = fm)
                stomps = list
            }
        }
    }

    fun triggerStomp(idx: Int) {
        viewModelScope.launch {
            transport.triggerStomp(idx, true)?.let { (fm, list) ->
                global = global.copy(footswitchMode = fm)
                stomps = list
            }
            refreshPresetAndMidi()
        }
    }

    fun saveStompSlot(idx: Int, assign: StompAssign) {
        val next = stomps.toMutableList()
        next[idx.coerceIn(0, 11)] = assign
        stomps = next
        viewModelScope.launch {
            transport.setStompSlot(idx, assign)?.let { (fm, list) ->
                global = global.copy(footswitchMode = fm)
                stomps = list
            }
        }
    }

    fun saveCcMap(idx: Int, map: MidiCcParamMap) {
        val next = ccMaps.toMutableList()
        next[idx.coerceIn(0, 11)] = map
        ccMaps = next
        viewModelScope.launch {
            transport.setCcMap(idx, map)?.let { (lrn, maps) ->
                learnState = lrn
                ccMaps = maps
            }
        }
    }

    fun armLearnStomp(slot: Int) {
        viewModelScope.launch {
            transport.armMidiLearnStomp(slot)?.let { (lrn, maps) ->
                learnState = lrn
                ccMaps = maps
            }
        }
    }

    fun armLearnParam(blockSlot: Int, paramIdx: Int) {
        val mapIdx = ccMaps.indexOfFirst { it.enabled && it.blockSlot == blockSlot && it.paramIdx == paramIdx }
            .takeIf { it >= 0 }
            ?: ccMaps.indexOfFirst { !it.enabled }.takeIf { it >= 0 }
            ?: 0
        viewModelScope.launch {
            transport.armMidiLearnParam(mapIdx, blockSlot, paramIdx)?.let { (lrn, maps) ->
                learnState = lrn
                ccMaps = maps
                statusText = "MIDI Learn armed for Param #$paramIdx (move a MIDI CC knob!)"
            }
        }
    }

    fun cancelLearn() {
        viewModelScope.launch {
            transport.cancelMidiLearn()?.let { (lrn, maps) ->
                learnState = lrn
                ccMaps = maps
            }
        }
    }

    fun importVaultFile(context: Context, uri: Uri, isNam: Boolean, slot: Int) {
        viewModelScope.launch {
            val name = context.contentResolver.query(uri, null, null, null, null)?.use { cursor ->
                val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (idx >= 0 && cursor.moveToFirst()) cursor.getString(idx) else null
            } ?: (if (isNam) "Model.nam" else "Cab.wav")
            val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            if (bytes != null && bytes.isNotEmpty()) {
                val ok = transport.uploadLibraryAsset(isNam, slot, name.substringBeforeLast('.'), bytes)
                statusText = if (ok) "Uploaded $name to slot #${slot + 1}" else "Upload failed for $name"
                namSlots = transport.getLibrarySlots(true)
                cabSlots = transport.getLibrarySlots(false)
            }
        }
    }
}
