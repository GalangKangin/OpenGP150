// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite

import android.bluetooth.BluetoothDevice
import android.content.Context
import android.content.SharedPreferences
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.opengp150.suite.protocol.BlockCatalog
import org.opengp150.suite.protocol.BulkTarget
import org.opengp150.suite.protocol.CustomFwInfoSnapshot
import org.opengp150.suite.protocol.DrumState
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.protocol.HtfwValidator
import org.opengp150.suite.protocol.LooperStatus
import org.opengp150.suite.protocol.MidiCcParamMap
import org.opengp150.suite.protocol.MidiDiagSnapshot
import org.opengp150.suite.protocol.MidiLearnState
import org.opengp150.suite.protocol.OgpSharePayload
import org.opengp150.suite.protocol.OtaRelease
import org.opengp150.suite.protocol.OtaUpdater
import org.opengp150.suite.protocol.PresetMidiConfig
import org.opengp150.suite.protocol.PresetSnapshot
import org.opengp150.suite.protocol.SceneParamOverride
import org.opengp150.suite.protocol.SceneSyncEvent
import org.opengp150.suite.protocol.StompAssign
import org.opengp150.suite.protocol.TelemetrySnapshot
import org.opengp150.suite.protocol.TunerState
import org.opengp150.suite.protocol.UsbFirmwareUpdater
import org.opengp150.suite.protocol.recommendGainCalibrationDb
import org.opengp150.suite.transport.BleMidiBridge
import org.opengp150.suite.transport.BleMidiScanner
import org.opengp150.suite.transport.BleMidiTransport
import org.opengp150.suite.transport.DemoTransport
import org.opengp150.suite.transport.DiscoveredBleDevice
import org.opengp150.suite.transport.Gp150Transport
import org.opengp150.suite.transport.TransportKind
import org.opengp150.suite.transport.UsbMidiTransport
import org.opengp150.suite.transport.UserFxSlot
import org.opengp150.suite.ui.SuiteTheme

enum class FlashTransportMode { USB_OTG, BLE_OTA }

data class SceneSyncState(
    val activeScene: Int = 0,
    val activeSlot: Int = 1,
    val bypassMask: Int = 0,
    val presetDirty: Boolean = false,
    val modules: List<org.opengp150.suite.protocol.ModuleSnapshot> = emptyList(),
    val isRemoteUpdate: Boolean = false,
)

/**
 * Pure local reducer & StateFlow holder for incoming device Scene / Telemetry sync.
 * By construction this never issues writes back to the pedal transport (zero echo loops).
 */
internal class SceneSyncReducer(
    initialPreset: PresetSnapshot = PresetSnapshot(1, "OpenGP150 Clean", IntArray(12) { it }, IntArray(12), emptyList()),
) {
    private val _state = MutableStateFlow(
        SceneSyncState(
            activeScene = 0,
            activeSlot = initialPreset.slot,
            bypassMask = maskFromModules(initialPreset.modules),
            modules = initialPreset.modules,
            isRemoteUpdate = false,
        ),
    )
    val state: StateFlow<SceneSyncState> = _state.asStateFlow()

    var applyingRemote: Boolean = false
        private set

    fun applyRemote(
        currentPreset: PresetSnapshot,
        activeScene: Int,
        bypassMask: Int,
        activeSlot: Int? = null,
        overrides: List<SceneParamOverride> = emptyList(),
        presetDirty: Boolean? = null,
    ): PresetSnapshot {
        applyingRemote = true
        try {
            val masked = bypassMask and 0x0FFF
            val ovBySlot = if (overrides.isEmpty()) emptyMap() else overrides.groupBy { it.slot }
            val updatedModules = currentPreset.modules.map { mod ->
                val bitOn = ((masked ushr mod.slot) and 1) != 0
                val nextEnabled = !BlockCatalog.isEmptyEffect(mod.effectId) && bitOn
                val slotOvs = ovBySlot[mod.slot]
                val nextParams = if (slotOvs.isNullOrEmpty()) {
                    mod.params
                } else {
                    val copy = mod.params.clone()
                    for (ov in slotOvs) {
                        if (ov.param in copy.indices) {
                            copy[ov.param] = ov.value
                        }
                    }
                    copy
                }
                if (mod.enabled == nextEnabled && nextParams === mod.params) mod
                else mod.copy(enabled = nextEnabled, params = nextParams)
            }
            val nextSlot = (activeSlot ?: currentPreset.slot).coerceIn(1, 99)
            val nextPreset = currentPreset.copy(slot = nextSlot, modules = updatedModules)
            _state.value = SceneSyncState(
                activeScene = activeScene.coerceIn(0, 3),
                activeSlot = nextSlot,
                bypassMask = masked,
                presetDirty = presetDirty ?: _state.value.presetDirty,
                modules = updatedModules,
                isRemoteUpdate = true,
            )
            return nextPreset
        } finally {
            applyingRemote = false
        }
    }

    fun applyRemoteEvent(currentPreset: PresetSnapshot, ev: SceneSyncEvent): PresetSnapshot =
        applyRemote(
            currentPreset = currentPreset,
            activeScene = ev.activeScene,
            bypassMask = ev.bypassMask,
            activeSlot = ev.activeSlot,
            overrides = ev.overrides,
            presetDirty = ev.presetDirty,
        )

    fun syncLocal(preset: PresetSnapshot, activeScene: Int, presetDirty: Boolean) {
        _state.value = SceneSyncState(
            activeScene = activeScene.coerceIn(0, 3),
            activeSlot = preset.slot,
            bypassMask = maskFromModules(preset.modules),
            presetDirty = presetDirty,
            modules = preset.modules,
            isRemoteUpdate = false,
        )
    }

    companion object {
        fun maskFromModules(modules: List<org.opengp150.suite.protocol.ModuleSnapshot>): Int {
            var mask = 0
            for (m in modules) {
                if (!BlockCatalog.isEmptyEffect(m.effectId) && m.enabled && m.slot in 0..11) {
                    mask = mask or (1 shl m.slot)
                }
            }
            return mask and 0x0FFF
        }
    }
}

internal enum class GlobalSync { LOADING, READY, CHANGING_MODE, UNAVAILABLE }

internal class GlobalSettingsSession {
    var settings by mutableStateOf(GlobalSettings())
        private set
    var state by mutableStateOf(GlobalSync.LOADING)
        private set
    private var revision = 0

    fun reset() {
        revision++
        settings = GlobalSettings()
        state = GlobalSync.LOADING
    }

    fun setFootswitchMode(mode: Int) {
        settings = settings.copy(footswitchMode = mode.coerceIn(0, 4))
    }

    fun patchLocal(transform: (GlobalSettings) -> GlobalSettings) {
        settings = transform(settings)
    }

    suspend fun read(device: Gp150Transport): GlobalSettings? {
        val request = ++revision
        state = GlobalSync.LOADING
        val reply = device.getGlobal()
        if (request != revision) return null
        settings = reply ?: GlobalSettings()
        state = if (reply == null) GlobalSync.UNAVAILABLE else GlobalSync.READY
        return reply
    }

    suspend fun write(device: Gp150Transport, next: GlobalSettings): String? {
        if (state != GlobalSync.READY) return "Wait for global settings to sync."
        val request = ++revision
        val changingMode = settings.usbMode != next.usbMode
        if (changingMode) state = GlobalSync.CHANGING_MODE else settings = next
        val reply = device.setGlobal(next)
        if (request != revision) return null
        // A lost acknowledgement doesn't tell us whether the pedal applied the change.
        val actual = reply ?: device.getGlobal()
        if (request != revision) return null
        if (actual == null) {
            state = GlobalSync.UNAVAILABLE
            return "Could not confirm global settings. Retry in Setup."
        }
        settings = actual
        state = GlobalSync.READY
        return when {
            actual.usbMode != next.usbMode -> "USB audio mode was not applied. Showing the pedal's mode."
            reply == null && !changingMode -> "No write acknowledgement. Reloaded global settings."
            else -> null
        }
    }
}

class MainViewModel : ViewModel() {
    var transport: Gp150Transport = DemoTransport()
        private set

    var connectionKind by mutableStateOf(TransportKind.DEMO)
        private set
    var connectionLabel by mutableStateOf(transport.label)
        private set
    private var firmwareInfo by mutableStateOf<CustomFwInfoSnapshot?>(null)
    val installedFwVersion: String?
        get() = firmwareInfo?.displayVersion
    val installedFwBuildId: Long
        get() = firmwareInfo?.buildId ?: 0L
    val installedFwGitHash: String?
        get() = firmwareInfo?.gitHash
    val supportsUsbFxLoop: Boolean
        get() = firmwareInfo?.supportsUsbFxLoop == true
    var batteryPct by mutableIntStateOf(255)
        private set
    var batteryCharging by mutableStateOf(false)
        private set
    var connectionGeneration by mutableIntStateOf(0)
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
    var activeTab by mutableIntStateOf(0)

    var presetDirty by mutableStateOf(false)
        private set
    var isUserDragging by mutableStateOf(false)
    var isSaving by mutableStateOf(false)
    /** 0..1 while a NAM / IR upload is streaming; null when idle. */
    var uploadProgress by mutableStateOf<Float?>(null)
    var uploadStage by mutableStateOf("")
        private set
    var otaFlashing by mutableStateOf(false)
        private set
    var otaFlashProgress by mutableStateOf<Float?>(null)
        private set
    var otaFlashMessage by mutableStateOf("")
        private set
    var otaFlashError by mutableStateOf<String?>(null)
        private set
    var otaCompleteVersion by mutableStateOf<String?>(null)
        private set
    var latestOtaRelease by mutableStateOf<OtaRelease?>(null)
        private set
    var otaChecking by mutableStateOf(false)
        private set
    var otaCheckError by mutableStateOf<String?>(null)
        private set
    var flashTransportMode by mutableStateOf(FlashTransportMode.USB_OTG)
    val isBootloaderConnected: Boolean
        get() = connectionKind == TransportKind.USB_OTG && transport.isBootloaderMode

    // BT MIDI Controller Bridge state
    var btBridgeScanning by mutableStateOf(false)
        private set
    var btBridgeDevices by mutableStateOf<List<DiscoveredBleDevice>>(emptyList())
        private set
    var btBridgeConnectedName by mutableStateOf<String?>(null)
        private set
    var btBridgeRxCount by mutableIntStateOf(0)
        private set
    private var btBridgeJob: Job? = null
    private val btMidiBridge = BleMidiBridge(
        onShortMidiEvent = { msg ->
            viewModelScope.launch {
                if (connectionKind != TransportKind.DEMO && !transport.isBootloaderMode && !otaFlashing) {
                    if (transport.sendRawMidi(msg)) {
                        btBridgeRxCount += 1
                    }
                }
            }
        },
        onConnectionChanged = { connected, name ->
            btBridgeConnectedName = if (connected) name else null
        },
    )
    private var otaStartupChecked = false
    private var lastBleDevice: BluetoothDevice? = null
    private var lastBleDisplayName: String? = null
    var saveStatusMessage by mutableStateOf<String?>(null)
        private set
    var presetNames by mutableStateOf<Map<Int, String>>(emptyMap())
        private set
    var presetScanActive by mutableStateOf(false)
        private set
    var grDb by mutableStateOf(0f)
        private set
    var meterLevel by mutableStateOf(0f)
        private set
    var meterClip by mutableStateOf(false)
        private set
    var dspLoadPct by mutableStateOf(0f)
        private set
    var inputPeakLinear by mutableStateOf(0f)
        private set
    var outputPeakLinear by mutableStateOf(0f)
        private set
    var rawAdcPeakLinear by mutableStateOf(0f)
        private set
    var usbLoopSendPeakLinear by mutableStateOf(0f)
        private set
    var usbLoopReturnPeakLinear by mutableStateOf(0f)
        private set
    var usbLoopSendClip by mutableStateOf(false)
        private set
    var usbLoopReturnClip by mutableStateOf(false)
        private set
    private var usbLoopSendClipUntilMs: Long = 0L
    private var usbLoopReturnClipUntilMs: Long = 0L
    var defaultStompVisual by mutableStateOf(true)
        private set
    var settingsFilterIdx by mutableIntStateOf(0)
    var settingsCollapsedMask by mutableIntStateOf(0)
    private var meterClipUntilMs: Long = 0L
    private var presetScanJob: Job? = null
    private var presetSwitchJob: Job? = null
    private var saveBannerJob: Job? = null
    private var lastObservedBlocksMask: Int = -1
    private var lastSceneSyncPushMs: Long = 0L
    private var localEditCooldownUntilMs: Long = 0L
    private var lastPresetSwitchMs: Long = 0L
    private var pendingPresetSlot: Int? = null
    private var pendingPresetUntilMs: Long = 0L
    private var lastDragMs: Long = 0L
    private val paramLastTxMs = mutableMapOf<Pair<Int, Int>, Long>()
    private val paramPending = mutableMapOf<Pair<Int, Int>, Triple<Long, Float, Job?>>()

    private val globalSession = GlobalSettingsSession()
    val global: GlobalSettings get() = globalSession.settings
    internal val globalSync: GlobalSync get() = globalSession.state
    var tuner by mutableStateOf(TunerState())
        private set
    var drum by mutableStateOf(DrumState())
        private set
    var autoTrimActive by mutableStateOf(false)
        private set
    var autoTrimSecondsLeft by mutableIntStateOf(0)
        private set
    var autoTrimPeakLinear by mutableStateOf(0f)
        private set
    var autoTrimLiveLinear by mutableStateOf(0f)
        private set
    var autoTrimMessage by mutableStateOf("")
        private set
    var activeSetlistIdx by mutableIntStateOf(0)
    var activeSetlist by mutableStateOf(org.opengp150.suite.protocol.Setlist())
    var setlistStatus by mutableStateOf("")
        private set
    private var autoTrimJob: Job? = null
    private var latestInputPeakLinear: Float = 0f
    var stomps by mutableStateOf(PresetMidiConfig.defaultStomps())
        private set
    var ccMaps by mutableStateOf(List(12) { MidiCcParamMap() })
        private set
    var learnState by mutableStateOf<MidiLearnState>(MidiLearnState.Idle)
        private set
    var midiDiag by mutableStateOf(MidiDiagSnapshot())
        private set
    var namSlots by mutableStateOf(List(BlockCatalog.NAM_BANK) { it to "(Empty)" })
        private set
    var cabSlots by mutableStateOf(List(10) { it to "(Empty)" })
        private set
    var userFxSlots by mutableStateOf(List(BlockCatalog.USER_FX_SLOTS) { UserFxSlot.empty(it) })
        private set
    var selectedTheme by mutableStateOf(SuiteTheme.STUDIO_GRAPHITE)
        private set
    var exp1BActive by mutableStateOf(false)
        private set
    var irTaps by mutableIntStateOf(512)
        private set
    var irSampleRate by mutableIntStateOf(48_000)
        private set
    var ctrlMap by mutableStateOf(org.opengp150.suite.protocol.PresetControlMap())
        private set
    private var prefs: SharedPreferences? = null
    private var prefsStore: StudioPrefsStore? = null
    private val pollGuard = StalePollGuard(cooldownMs = 1500L)
    var lastFolderUri by mutableStateOf<String?>(null)
        private set
    var transientToast by mutableStateOf<String?>(null)
        private set
    var toastSeq by mutableIntStateOf(0)
        private set
    fun showToast(message: String) {
        if (message.isBlank()) return
        transientToast = message
        toastSeq += 1
    }
    fun clearToast() {
        transientToast = null
    }
    var pendingSequentialRig by mutableStateOf<Pair<String, org.opengp150.suite.protocol.AssetPrep.SequentialRig>?>(null)
        private set
    var activeScene by mutableIntStateOf(0)
        private set
    private val sceneSyncReducer = SceneSyncReducer(preset)
    val sceneSyncState: StateFlow<SceneSyncState> = sceneSyncReducer.state
    private val _customLcdScreens = MutableStateFlow(
        List(3) { sid ->
            org.opengp150.suite.protocol.CustomLcdLayout.factoryTemplate(if (sid == 0) 0 else if (sid == 1) 2 else 4, sid)
        },
    )
    val customLcdScreens: StateFlow<List<org.opengp150.suite.protocol.CustomLcdLayout>> = _customLcdScreens.asStateFlow()
    private val _customLcdLayout = MutableStateFlow(_customLcdScreens.value[0])
    val customLcdLayout: StateFlow<org.opengp150.suite.protocol.CustomLcdLayout> = _customLcdLayout.asStateFlow()
    private val _whiteboxSpec = MutableStateFlow(org.opengp150.suite.protocol.WhiteboxSpec())
    val whiteboxSpec: StateFlow<org.opengp150.suite.protocol.WhiteboxSpec> = _whiteboxSpec.asStateFlow()
    private val _namDiag = MutableStateFlow<org.opengp150.suite.protocol.NamDiagSnapshot?>(null)
    val namDiag: StateFlow<org.opengp150.suite.protocol.NamDiagSnapshot?> = _namDiag.asStateFlow()
    private val _wbCycles = MutableStateFlow(0L)
    val wbCycles: StateFlow<Long> = _wbCycles.asStateFlow()
    var whiteboxInspectIdx by mutableIntStateOf(0)
    var whiteboxAutoSeed by mutableStateOf(false)
    var whiteboxNetlistText by mutableStateOf(org.opengp150.suite.protocol.WhiteboxSpec().toAmpNetlist())
    var looper by mutableStateOf(LooperStatus())
        private set

    init {
        viewModelScope.launch {
            refreshAll()
            while (true) {
                val selMod = preset.modules.getOrNull(selectedBlock)
                val editGrSlot = if (
                    activeTab == 0 && selMod != null && BlockCatalog.isDynamicsEffect(selMod.slot, selMod.effectId)
                ) {
                    selMod.slot
                } else {
                    null
                }
                val isFast = editGrSlot != null ||
                    learnState is MidiLearnState.ArmedStomp ||
                    learnState is MidiLearnState.ArmedParam
                val pollDelay = when {
                    connectionKind == TransportKind.BLE_MIDI && isFast -> 220L
                    connectionKind == TransportKind.BLE_MIDI -> 550L
                    isFast -> 120L
                    else -> 250L
                }
                delay(pollDelay)
                val nowLoop = System.currentTimeMillis()
                val draggingNow = isUserDragging && pollGuard.isPresetPollBlocked(nowLoop)
                if (!draggingNow && isUserDragging) {
                    isUserDragging = false
                    pollGuard.endDrag(nowLoop)
                }
                if (presetScanActive || draggingNow || isSaving || uploadProgress != null || otaFlashing || isBootloaderConnected) continue
                if (connectionKind != TransportKind.DEMO && firmwareInfo == null) {
                    refreshFirmwareInfo()
                }
                if (connectionKind != TransportKind.DEMO || editGrSlot != null) {
                    transport.getTelemetry(editGrSlot)?.let { t ->
                        val now = System.currentTimeMillis()
                        batteryPct = t.batteryPct
                        batteryCharging = t.batteryCharging
                        exp1BActive = t.exp1BActive
                        val inPk = if (t.inputPeak.isFinite()) t.inputPeak.coerceIn(0f, 4f) else 0f
                        val outPk = if (t.outputPeak.isFinite()) t.outputPeak.coerceIn(0f, 4f) else 0f
                        latestInputPeakLinear = inPk
                        inputPeakLinear = inPk
                        outputPeakLinear = outPk
                        dspLoadPct = if (t.dspLoadPct.isFinite()) t.dspLoadPct.coerceIn(0f, 100f) else 0f
                        if (!autoTrimActive) {
                            val trimLin = Math.pow(10.0, global.inputLevelDb.toDouble() / 20.0).toFloat().coerceAtLeast(0.05f)
                            rawAdcPeakLinear = (inPk / trimLin).coerceIn(0f, 4f)
                        }
                        if (autoTrimActive && inPk > autoTrimPeakLinear) {
                            autoTrimPeakLinear = inPk
                        }
                        val pk = maxOf(t.inputPeak, t.outputPeak).let { if (it.isFinite()) it.coerceIn(0f, 1f) else 0f }
                        meterLevel = pk
                        if (t.outputClip || pk >= 0.999f) {
                            meterClip = true
                            meterClipUntilMs = now + 1500L
                        } else if (meterClip && now >= meterClipUntilMs) {
                            meterClip = false
                        }
                        grDb = if (editGrSlot != null && t.grDb.isFinite()) t.grDb.coerceIn(-30f, 0f) else 0f
                        usbLoopSendPeakLinear = if (t.usbLoopSendPeak.isFinite()) t.usbLoopSendPeak.coerceIn(0f, 4f) else 0f
                        usbLoopReturnPeakLinear = if (t.usbLoopReturnPeak.isFinite()) t.usbLoopReturnPeak.coerceIn(0f, 4f) else 0f
                        if (t.usbLoopSendClip || usbLoopSendPeakLinear >= 0.944f) {
                            usbLoopSendClip = true
                            usbLoopSendClipUntilMs = now + 1500L
                        } else if (usbLoopSendClip && now >= usbLoopSendClipUntilMs) {
                            usbLoopSendClip = false
                        }
                        if (t.usbLoopReturnClip || usbLoopReturnPeakLinear >= 0.944f) {
                            usbLoopReturnClip = true
                            usbLoopReturnClipUntilMs = now + 1500L
                        } else if (usbLoopReturnClip && now >= usbLoopReturnClipUntilMs) {
                            usbLoopReturnClip = false
                        }
                        if (connectionKind != TransportKind.DEMO) {
                            if (pendingPresetSlot != null && now < pendingPresetUntilMs) {
                                if (t.activeSlot == pendingPresetSlot) {
                                    pendingPresetSlot = null
                                }
                            } else if (t.activeSlot in 1..99 && t.activeSlot != preset.slot && now - lastPresetSwitchMs > 600L) {
                                pendingPresetSlot = null
                                lastObservedBlocksMask = -1
                                onExternalPresetSwitch(t.activeSlot)
                            } else {
                                if (!isUserDragging) {
                                    presetDirty = t.presetDirty
                                }
                                val maskChanged = lastObservedBlocksMask != -1 && t.activeBlocksMask != lastObservedBlocksMask
                                val sceneChanged = t.sceneValid && t.activeScene != activeScene
                                if (sceneChanged || (maskChanged && now > localEditCooldownUntilMs)) {
                                    applyRemoteSceneSync(
                                        activeScene = if (t.sceneValid) t.activeScene else activeScene,
                                        bypassMask = t.activeBlocksMask,
                                        activeSlot = t.activeSlot,
                                        presetDirty = t.presetDirty,
                                        refreshFullPreset = maskChanged && !t.sceneValid,
                                    )
                                    if (sceneChanged && (now - lastSceneSyncPushMs > 400L)) {
                                        transport.getSceneSync()?.let { syncEv ->
                                            lastSceneSyncPushMs = System.currentTimeMillis()
                                            applyRemoteSceneSync(
                                                activeScene = syncEv.activeScene,
                                                bypassMask = syncEv.bypassMask,
                                                activeSlot = syncEv.activeSlot,
                                                overrides = syncEv.overrides,
                                                presetDirty = syncEv.presetDirty,
                                                refreshFullPreset = syncEv.hasModelOverrides || syncEv.overridesTruncated,
                                            )
                                        }
                                    } else if (!t.sceneValid && maskChanged) {
                                        transport.getActiveScene()?.let { activeScene = it }
                                    }
                                } else {
                                    lastObservedBlocksMask = t.activeBlocksMask
                                }
                            }
                        }
                    }
                } else {
                    grDb = 0f
                }
                if (learnState is MidiLearnState.ArmedStomp || learnState is MidiLearnState.ArmedParam) {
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
                if (connectionKind != TransportKind.DEMO) {
                    transport.getLooperStatus()?.let { looper = it }
                }
            }
        }
    }

    fun switchToDemo() {
        transport.close()
        transport = DemoTransport()
        connectionKind = TransportKind.DEMO
        connectionLabel = transport.label
        batteryPct = 255
        batteryCharging = false
        advanceConnectionGeneration()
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
        if (usb.isBootloaderMode) {
            transport = usb
            lastObservedBlocksMask = -1
            batteryPct = 255
            batteryCharging = false
            connectionKind = TransportKind.USB_OTG
            connectionLabel = usb.label
            flashTransportMode = FlashTransportMode.USB_OTG
            advanceConnectionGeneration()
            statusText = "GP-150 USB Bootloader (Ready to Flash)"
            return true
        }
        usb.onHardwarePresetChanged = { slot -> onExternalPresetSwitch(slot) }
        usb.onSceneSync = { ev -> onRemoteSceneSync(ev) }
        transport = usb
        lastObservedBlocksMask = -1
        batteryPct = 255
        batteryCharging = false
        connectionKind = TransportKind.USB_OTG
        connectionLabel = usb.label
        flashTransportMode = FlashTransportMode.USB_OTG
        advanceConnectionGeneration()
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
            ble.onHardwarePresetChanged = { slot -> onExternalPresetSwitch(slot) }
            ble.onSceneSync = { ev -> onRemoteSceneSync(ev) }
            transport = ble
            lastObservedBlocksMask = -1
            lastBleDevice = device
            lastBleDisplayName = displayName
            batteryPct = 255
            batteryCharging = false
            connectionKind = TransportKind.BLE_MIDI
            connectionLabel = ble.label
            flashTransportMode = FlashTransportMode.BLE_OTA
            advanceConnectionGeneration()
            statusText = "Connected wirelessly: ${ble.label}"
            isBleConnecting = false
            showBleDialog = false
            refreshAll()
        }
    }

    private fun advanceConnectionGeneration() {
        firmwareInfo = null
        globalSession.reset()
        connectionGeneration += 1
    }

    private suspend fun refreshFirmwareInfo(): CustomFwInfoSnapshot? {
        if (connectionKind == TransportKind.DEMO || isBootloaderConnected) return null
        val generation = connectionGeneration
        val info = transport.getCustomInfo()
        if (generation != connectionGeneration) return null
        if (info != null) firmwareInfo = info
        return info
    }

    private suspend fun refreshGlobalSettings() {
        globalSession.read(transport)?.let {
            irTaps = when (it.irTapsPref) {
                2 -> 2048
                1 -> 1024
                else -> 512
            }
        }
    }

    fun retryGlobalSettings() {
        if (globalSync != GlobalSync.UNAVAILABLE || otaFlashing || isBootloaderConnected) return
        viewModelScope.launch { refreshGlobalSettings() }
    }

    fun initPrefs(context: Context) {
        val p = context.applicationContext.getSharedPreferences("opengp150_prefs", Context.MODE_PRIVATE)
        prefs = p
        val store = SharedPrefsStudioStore(p)
        prefsStore = store
        val saved = StudioPersistedState.load(store)
        selectedTheme = saved.theme
        defaultStompVisual = saved.defaultStompVisual
        settingsCollapsedMask = saved.settingsCollapsedMask
        settingsFilterIdx = saved.settingsFilterIdx
        irSampleRate = saved.irSampleRate
        irTaps = when (saved.irTapsPref) {
            2 -> 2048
            1 -> 1024
            else -> 512
        }
        lastFolderUri = saved.lastFolderUri
        globalSession.patchLocal {
            it.copy(startupView = saved.preferredStartupView, irTapsPref = saved.irTapsPref)
        }
    }

    private fun persistCurrentState() {
        val store = prefsStore ?: return
        StudioPersistedState(
            theme = selectedTheme,
            defaultStompVisual = defaultStompVisual,
            preferredStartupView = global.startupView,
            irTapsPref = global.irTapsPref,
            irSampleRate = irSampleRate,
            settingsCollapsedMask = settingsCollapsedMask,
            settingsFilterIdx = settingsFilterIdx,
            lastFolderUri = lastFolderUri,
        ).saveAll(store)
    }

    fun setSuiteTheme(theme: SuiteTheme) {
        selectedTheme = theme
        prefsStore?.putString(StudioPersistedState.KEY_THEME, theme.prefKey)
            ?: prefs?.edit()?.putString("suite_theme", theme.prefKey)?.apply()
    }

    fun updateDefaultStompVisual(visual: Boolean) {
        defaultStompVisual = visual
        prefsStore?.putBoolean(StudioPersistedState.KEY_DEFAULT_STOMP_VISUAL, visual)
            ?: prefs?.edit()?.putBoolean("default_stomp_visual", visual)?.apply()
    }

    fun updateSettingsFilter(idx: Int) {
        val next = idx.coerceIn(0, 5)
        settingsFilterIdx = next
        prefsStore?.putInt(StudioPersistedState.KEY_SETTINGS_FILTER_IDX, next)
    }

    fun recordLastFolderUri(uri: String?) {
        val clean = uri?.takeIf { it.isNotBlank() } ?: return
        lastFolderUri = clean
        prefsStore?.putString(StudioPersistedState.KEY_LAST_FOLDER_URI, clean)
    }

    fun toggleSettingsBlock(blockIdx: Int) {
        if (blockIdx !in 0..5) return
        val bit = 1 shl blockIdx
        settingsCollapsedMask = settingsCollapsedMask xor bit
        prefsStore?.putInt(StudioPersistedState.KEY_SETTINGS_COLLAPSED_MASK, settingsCollapsedMask and 0x3F)
    }

    fun setCabIrPrecision44k(use44k: Boolean) {
        val sr = if (use44k) 44_100 else 48_000
        irSampleRate = sr
        prefsStore?.putInt(StudioPersistedState.KEY_IR_SAMPLE_RATE, sr)
        viewModelScope.launch {
            transport.setAudioCfg(sr, irTaps)?.let { (rSr, rTaps) ->
                irSampleRate = rSr
                irTaps = rTaps
                prefsStore?.putInt(StudioPersistedState.KEY_IR_SAMPLE_RATE, if (rSr == 44_100) 44_100 else 48_000)
            }
        }
    }

    fun setIrLengthTaps(taps: Int) {
        val norm = when (taps) {
            in 0..768 -> 512
            in 769..1536 -> 1024
            else -> 2048
        }
        val pref = when (norm) {
            512 -> 0
            2048 -> 2
            else -> 1
        }
        irTaps = norm
        prefsStore?.putInt(StudioPersistedState.KEY_IR_TAPS_PREF, pref)
        val nextGlobal = global.copy(irTapsPref = pref)
        val generation = connectionGeneration
        val cabSlot = preset.modules.indexOfFirst {
            !BlockCatalog.isEmptyEffect(it.effectId) && BlockCatalog.categoryFromId(it.slot, it.effectId) == 6
        }.let { if (it >= 0) it else 6 }
        updateBlockParam(cabSlot, BlockCatalog.CAB_IR_RES_PARAM_IDX, pref.toFloat(), commit = true, step = 1f)
        viewModelScope.launch {
            if (globalSync == GlobalSync.READY) {
                globalSession.write(transport, nextGlobal)?.let { statusText = it }
            } else {
                globalSession.patchLocal { it.copy(irTapsPref = pref) }
            }
            if (generation != connectionGeneration) return@launch
            transport.setAudioCfg(irSampleRate, norm)?.let { (rSr, rTaps) ->
                if (generation != connectionGeneration) return@launch
                irSampleRate = rSr
                irTaps = rTaps
            }
        }
    }

    fun updateCtrlMap(next: org.opengp150.suite.protocol.PresetControlMap) {
        ctrlMap = next
        viewModelScope.launch {
            transport.setCtrlMap(next)?.let { ctrlMap = it }
        }
    }

    fun applyQuickVolWahExp() {
        val volSlot = preset.modules.indexOfFirst {
            !BlockCatalog.isEmptyEffect(it.effectId) && BlockCatalog.categoryFromId(it.slot, it.effectId) == 11
        }.let { if (it >= 0) it else 11 }
        val wahSlot = preset.modules.indexOfFirst {
            !BlockCatalog.isEmptyEffect(it.effectId) && BlockCatalog.categoryFromId(it.slot, it.effectId) == 1
        }.let { if (it >= 0) it else 1 }
        val next = ctrlMap.copy(
            exp = listOf(
                org.opengp150.suite.protocol.ExpAssign(slot = volSlot, param = 0, minVal = 0, maxVal = 100),
                org.opengp150.suite.protocol.ExpAssign(slot = wahSlot, param = 0, minVal = 0, maxVal = 100),
                ctrlMap.exp.getOrElse(2) { org.opengp150.suite.protocol.ExpAssign(slot = 9, param = 0) },
            ),
            exp1BAutoAction = 0,
        )
        updateCtrlMap(next)
        updateGlobal(global.copy(expTarget = 0))
    }

    fun refreshAll() {
        viewModelScope.launch {
            val generation = connectionGeneration
            refreshFirmwareInfo()
            if (generation != connectionGeneration) return@launch
            refreshPresetAndMidi()
            if (generation != connectionGeneration) return@launch
            refreshGlobalSettings()
            if (generation != connectionGeneration) return@launch
            transport.getTuner()?.let { tuner = it }
            for (sid in 0 until 3) {
                transport.getCustomLcdLayout(sid)?.let { lay ->
                    val next = _customLcdScreens.value.toMutableList()
                    next[sid] = lay
                    _customLcdScreens.value = next
                    if (sid == 0) _customLcdLayout.value = lay
                }
            }
            transport.getWhitebox()?.let { applyRemoteWhitebox(it) }
            transport.getNamDiag()?.let { applyRemoteNamDiag(it) }
            transport.getDrum()?.let { drum = it }
            transport.getActiveScene()?.let { activeScene = it }
            transport.getLooperStatus()?.let { looper = it }
            namSlots = transport.getLibrarySlots(isNam = true)
            cabSlots = transport.getLibrarySlots(isNam = false)
            userFxSlots = transport.listUserFx()
            startPresetNameScan()
        }
    }

    /** Automatically scans all 99 preset names in fast batched 16-slot frames without blocking UI edits. */
    fun startPresetNameScan() {
        presetScanJob?.cancel()
        presetScanJob = viewModelScope.launch {
            presetScanActive = true
            try {
                val acc = presetNames.toMutableMap()
                var slot = 1
                while (slot <= 99) {
                    val count = (100 - slot).coerceAtMost(16)
                    val batch = transport.readPresetNamesBatch(slot, count)
                    if (batch.isEmpty()) break
                    for ((s, nm) in batch) {
                        acc[s] = nm
                    }
                    presetNames = acc.toMap()
                    slot += batch.size
                }
            } finally {
                presetScanActive = false
            }
        }
    }

    private suspend fun refreshPresetAndMidi(fetchPreset: Boolean = true) {
        val generation = connectionGeneration
        if (fetchPreset) {
            transport.readPreset(null)?.let {
                if (generation != connectionGeneration) return
                preset = it
                presetDirty = false
                presetNames = presetNames + (it.slot to it.name)
            }
        }
        transport.getStompConfig()?.let { (fm, list) ->
            if (generation != connectionGeneration) return
            globalSession.setFootswitchMode(fm)
            stomps = list
        }
        transport.getCcMaps()?.let { (lrn, maps) ->
            learnState = lrn
            ccMaps = maps
        }
        transport.getCtrlMap()?.let { ctrlMap = it }
        transport.getMidiDiag()?.let { midiDiag = it }
    }

    fun switchPresetSlot(slot: Int) {
        val target = slot.coerceIn(1, 99)
        val now = System.currentTimeMillis()
        lastPresetSwitchMs = now
        pendingPresetSlot = target
        pendingPresetUntilMs = now + 3000L
        localEditCooldownUntilMs = now + 1200L
        paramPending.values.forEach { it.third?.cancel() }
        paramPending.clear()
        val prevSlot = preset.slot
        val prevName = preset.name
        val shouldAutoSave = global.autoSavePreset && presetDirty && prevSlot != target
        presetSwitchJob?.cancel()
        presetSwitchJob = viewModelScope.launch {
            if (shouldAutoSave) {
                val ok = transport.savePreset(prevSlot, prevName)
                if (ok) {
                    presetNames = presetNames + (prevSlot to prevName)
                }
            }
            transport.readPreset(target)?.let {
                preset = it
                presetDirty = false
                presetNames = presetNames + (it.slot to it.name)
                lastObservedBlocksMask = -1
            }
            pendingPresetSlot = null
            if (activeTab == 1 || activeTab == 2) {
                refreshPresetAndMidi(fetchPreset = false)
            } else {
                transport.getCtrlMap()?.let { ctrlMap = it }
            }
            transport.getActiveScene()?.let { activeScene = it }
        }
    }

    fun onExternalPresetSwitch(slot: Int) {
        val draggingNow = isUserDragging && (System.currentTimeMillis() - lastDragMs < 1500L)
        if (draggingNow || isSaving || slot !in 1..99) return
        val now = System.currentTimeMillis()
        if (pendingPresetSlot != null && now < pendingPresetUntilMs) return
        if (now < localEditCooldownUntilMs) return
        if (presetDirty && preset.slot == slot) return
        if (preset.slot == slot && now - lastPresetSwitchMs < 400L) return
        lastPresetSwitchMs = now
        paramPending.values.forEach { it.third?.cancel() }
        paramPending.clear()
        presetSwitchJob?.cancel()
        presetSwitchJob = viewModelScope.launch {
            // Silent read (null) so external notifications never send a write-switch command back to the pedal.
            transport.readPreset(null)?.let {
                preset = it
                presetDirty = false
                presetNames = presetNames + (it.slot to it.name)
                lastObservedBlocksMask = -1
                statusText = "Hardware synced: P%03d %s".format(it.slot, it.name)
            }
            if (activeTab == 1 || activeTab == 2) {
                refreshPresetAndMidi(fetchPreset = false)
            } else {
                transport.getCtrlMap()?.let { ctrlMap = it }
            }
            transport.getActiveScene()?.let { activeScene = it }
        }
    }

    fun saveCurrentPreset(targetSlot: Int = preset.slot, newName: String = preset.name) {
        if (isSaving) return
        val slot = targetSlot.coerceIn(1, 99)
        val cleanName = newName.trim().take(16).ifEmpty { "Preset %03d".format(slot) }
        isSaving = true
        localEditCooldownUntilMs = System.currentTimeMillis() + 800L
        paramPending.values.forEach { it.third?.cancel() }
        paramPending.clear()
        viewModelScope.launch {
            try {
                val ok = transport.savePreset(slot, cleanName)
                if (ok) {
                    preset = preset.copy(slot = slot, name = cleanName)
                    presetDirty = false
                    presetNames = presetNames + (slot to cleanName)
                    val msg = "Saved P%03d: %s".format(slot, cleanName)
                    statusText = msg
                    showSaveBanner(msg)
                } else {
                    val msg = "Save failed for P%03d".format(slot)
                    statusText = msg
                    showSaveBanner(msg)
                }
            } finally {
                isSaving = false
            }
        }
    }

    private fun showSaveBanner(msg: String) {
        saveStatusMessage = msg
        saveBannerJob?.cancel()
        saveBannerJob = viewModelScope.launch {
            delay(3000L)
            saveStatusMessage = null
        }
    }

    private fun applyRemoteSceneSync(
        activeScene: Int,
        bypassMask: Int,
        activeSlot: Int? = null,
        overrides: List<SceneParamOverride> = emptyList(),
        presetDirty: Boolean? = null,
        refreshFullPreset: Boolean = false,
    ) {
        val nextPreset = sceneSyncReducer.applyRemote(
            currentPreset = preset,
            activeScene = activeScene,
            bypassMask = bypassMask,
            activeSlot = activeSlot,
            overrides = overrides,
            presetDirty = presetDirty,
        )
        preset = nextPreset
        this.activeScene = activeScene.coerceIn(0, 3)
        if (presetDirty != null) this.presetDirty = presetDirty
        lastObservedBlocksMask = bypassMask and 0x0FFF
        if (refreshFullPreset) {
            val generation = connectionGeneration
            viewModelScope.launch {
                transport.readPreset(null)?.let { fresh ->
                    if (generation != connectionGeneration) return@launch
                    val merged = sceneSyncReducer.applyRemote(
                        currentPreset = fresh,
                        activeScene = this@MainViewModel.activeScene,
                        bypassMask = bypassMask,
                        activeSlot = fresh.slot,
                        overrides = overrides,
                        presetDirty = presetDirty ?: this@MainViewModel.presetDirty,
                    )
                    preset = merged
                    presetNames = presetNames + (merged.slot to merged.name)
                    lastObservedBlocksMask = bypassMask and 0x0FFF
                }
            }
        }
    }

    private fun onRemoteSceneSync(ev: SceneSyncEvent) {
        val generation = connectionGeneration
        lastSceneSyncPushMs = System.currentTimeMillis()
        viewModelScope.launch {
            if (generation != connectionGeneration) return@launch
            if (ev.activeSlot in 1..99 && ev.activeSlot != preset.slot) {
                pendingPresetSlot = null
            }
            applyRemoteSceneSync(
                activeScene = ev.activeScene,
                bypassMask = ev.bypassMask,
                activeSlot = ev.activeSlot,
                overrides = ev.overrides,
                presetDirty = ev.presetDirty,
                refreshFullPreset = ev.hasModelOverrides || ev.overridesTruncated,
            )
        }
    }

    fun toggleBlockPower(slot: Int) {
        if (sceneSyncReducer.applyingRemote) return
        val cur = preset.modules.getOrNull(slot) ?: return
        val next = !cur.enabled
        val updatedMods = preset.modules.map { if (it.slot == slot) it.copy(enabled = next) else it }
        preset = preset.copy(modules = updatedMods)
        presetDirty = true
        lastObservedBlocksMask = -1
        localEditCooldownUntilMs = System.currentTimeMillis() + 1800L
        sceneSyncReducer.syncLocal(preset, activeScene, presetDirty)
        viewModelScope.launch { transport.setBlockPower(slot, next) }
    }

    private fun syncCabMatchForAmp(ampSlot: Int, modules: List<org.opengp150.suite.protocol.ModuleSnapshot>): List<org.opengp150.suite.protocol.ModuleSnapshot> {
        val m = modules.getOrNull(ampSlot) ?: return modules
        if (BlockCatalog.isEmptyEffect(m.effectId) || BlockCatalog.categoryFromId(ampSlot, m.effectId) != 4) {
            return modules
        }
        val model = BlockCatalog.modelFromId(ampSlot, m.effectId)
        val matchIdx = BlockCatalog.ampCabMatchParamIdx(model)
        if (m.params.getOrElse(matchIdx) { 1f } < 0.5f) return modules
        val matched = BlockCatalog.matchedCabForAmp(model).toFloat()
        return modules.map { cm ->
            if (!BlockCatalog.isEmptyEffect(cm.effectId) &&
                BlockCatalog.categoryFromId(cm.slot, cm.effectId) == 6 &&
                cm.params.getOrElse(3) { 0f } < 0.5f
            ) {
                val np = cm.params.copyOf()
                np[6] = matched
                cm.copy(params = np)
            } else {
                cm
            }
        }
    }

    fun canAddUsbFxLoop(slot: Int): Boolean = supportsUsbFxLoop && preset.modules.none {
        it.slot != slot && BlockCatalog.categoryFromId(it.slot, it.effectId) == BlockCatalog.CAT_USB_FX_LOOP
    }

    fun setBlockEffect(slot: Int, effectId: Long) {
        if (preset.modules.getOrNull(slot) == null) return
        if (BlockCatalog.categoryFromId(slot, effectId) == BlockCatalog.CAT_USB_FX_LOOP && !canAddUsbFxLoop(slot)) {
            statusText = "USB FX Loop requires compatible firmware and one loop block per preset."
            return
        }
        val enabled = !BlockCatalog.isEmptyEffect(effectId)
        val updatedRaw = preset.modules.map {
            if (it.slot == slot) it.copy(effectId = effectId, enabled = enabled) else it
        }
        val updatedMods = if (enabled && BlockCatalog.categoryFromId(slot, effectId) == 4) {
            syncCabMatchForAmp(slot, updatedRaw)
        } else {
            updatedRaw
        }
        preset = preset.copy(modules = updatedMods)
        presetDirty = true
        localEditCooldownUntilMs = System.currentTimeMillis() + 800L
        paramPending.entries.removeAll { (k, v) ->
            if (k.first == slot) {
                v.third?.cancel()
                true
            } else {
                false
            }
        }
        viewModelScope.launch {
            transport.setBlockEffect(slot, effectId)
            delay(80L)
            transport.readPreset(null)?.let {
                preset = it
                presetDirty = true
                lastObservedBlocksMask = -1
            }
        }
    }

    fun namSlotDisplayName(slotParam: Int): String {
        // NAM Slot wire param is strictly 1-based (1..NAM_BANK); bank storage is 0-based (0..NAM_BANK-1).
        val idx = (slotParam - 1).coerceIn(0, BlockCatalog.NAM_BANK - 1)
        val name = namSlots.firstOrNull { it.first == idx }?.second?.trim()
        return if (
            !name.isNullOrEmpty() &&
            !name.equals("(Empty)", ignoreCase = true) &&
            !name.equals("NAM: Base", ignoreCase = true)
        ) {
            name
        } else {
            "NAM Slot ${idx + 1} (Empty)"
        }
    }

    fun cabSlotDisplayName(slotParam: Int): String {
        if (slotParam <= 0) return "Whitebox Cab"
        val name = cabSlots.firstOrNull { it.first == slotParam - 1 }?.second?.trim()
        return if (!name.isNullOrEmpty() && !name.equals("(Empty)", ignoreCase = true)) {
            name
        } else {
            "IR Slot $slotParam (Empty)"
        }
    }

    /** Optimistically updates UI immediately and coalesces BLE/USB writes to ~30 Hz with guaranteed final commit. */
    fun updateBlockParam(
        slot: Int,
        paramIdx: Int,
        value: Float,
        commit: Boolean = false,
        step: Float = 0.1f,
    ) {
        val mod = preset.modules.getOrNull(slot) ?: return
        val clean = if (!value.isFinite()) {
            0f
        } else if (step < 0.09f) {
            Math.round(value * 100f) / 100f
        } else if (step >= 0.99f && step < 4.9f && !global.fineParamStep) {
            Math.round(value).toFloat()
        } else {
            Math.round(value * 10f) / 10f
        }
        val nextParams = FloatArray(BlockCatalog.MAX_SLOT_PARAMS) { idx ->
            mod.params.getOrElse(idx) { 0f }
        }
        if (paramIdx in nextParams.indices) {
            nextParams[paramIdx] = clean
        }
        val updatedRaw = preset.modules.map { if (it.slot == slot) it.copy(params = nextParams) else it }
        val cat = BlockCatalog.categoryFromId(slot, mod.effectId)
        val ampModel = BlockCatalog.modelFromId(slot, mod.effectId)
        val updatedMods = if (cat == 4 && paramIdx == BlockCatalog.ampCabMatchParamIdx(ampModel)) {
            syncCabMatchForAmp(slot, updatedRaw)
        } else {
            updatedRaw
        }
        preset = preset.copy(modules = updatedMods)
        presetDirty = true
        if (commit) {
            isUserDragging = false
            lastDragMs = 0L
            pollGuard.endDrag(System.currentTimeMillis())
        } else {
            val nowDrag = System.currentTimeMillis()
            lastDragMs = nowDrag
            pollGuard.touchDrag(nowDrag)
        }
        localEditCooldownUntilMs = System.currentTimeMillis() + 600L
        val key = slot to paramIdx
        val now = System.currentTimeMillis()
        val last = paramLastTxMs[key] ?: 0L
        if (commit || now - last >= 33L) {
            paramPending.remove(key)?.third?.cancel()
            paramLastTxMs[key] = now
            val eid = mod.effectId
            viewModelScope.launch { transport.setBlockParam(slot, eid, paramIdx, clean) }
        } else {
            val prevJob = paramPending[key]?.third
            prevJob?.cancel()
            val eid = mod.effectId
            val delayed = viewModelScope.launch {
                delay(35L)
                paramPending.remove(key)
                paramLastTxMs[key] = System.currentTimeMillis()
                transport.setBlockParam(slot, eid, paramIdx, clean)
            }
            paramPending[key] = Triple(eid, clean, delayed)
        }
    }

    fun updateGlobal(next: GlobalSettings) {
        if (next.usbMode == GlobalSettings.USB_MODE_FX_LOOP && !supportsUsbFxLoop) {
            val msg = "USB FX Loop requires compatible firmware."
            statusText = msg
            showToast(msg)
            return
        }
        pollGuard.markGlobalEdit(System.currentTimeMillis())
        prefsStore?.putInt(StudioPersistedState.KEY_STARTUP_VIEW, next.startupView.coerceIn(0, 2))
        prefsStore?.putInt(StudioPersistedState.KEY_IR_TAPS_PREF, next.irTapsPref.coerceIn(0, 2))
        viewModelScope.launch {
            globalSession.write(transport, next)?.let {
                statusText = it
                showToast(it)
            }
        }
    }

    /** Moves chain slot from [fromPos] to [toPos] (shifting intervening slots), marking preset dirty and sending CMD_CHAIN_ORDER. */
    fun reorderChain(fromPos: Int, toPos: Int): Boolean {
        if (fromPos !in 0..11 || toPos !in 0..11 || fromPos == toPos) return false
        val next = preset.order.clone()
        val moved = next[fromPos]
        if (fromPos < toPos) {
            for (i in fromPos until toPos) next[i] = next[i + 1]
        } else {
            for (i in fromPos downTo toPos + 1) next[i] = next[i - 1]
        }
        next[toPos] = moved
        preset = preset.copy(order = next)
        presetDirty = true
        localEditCooldownUntilMs = System.currentTimeMillis() + 800L
        viewModelScope.launch { transport.setChainOrder(next) }
        return true
    }

    fun saveCustomLcdLayout(
        layout: org.opengp150.suite.protocol.CustomLcdLayout,
        activateCustom: Boolean = false,
    ) {
        val sid = layout.screenId.coerceIn(0, 2)
        val nextFlags = if (activateCustom) {
            layout.flags or org.opengp150.suite.protocol.CustomLcdLayout.FLAG_ACTIVATE_CUSTOM_VIEW or
                org.opengp150.suite.protocol.CustomLcdLayout.FLAG_SCREEN_ENABLED
        } else {
            layout.flags
        }
        val stamped = layout.copy(screenId = sid, flags = nextFlags)
        val list = _customLcdScreens.value.toMutableList()
        list[sid] = stamped
        _customLcdScreens.value = list
        if (sid == 0) _customLcdLayout.value = stamped
        if (activateCustom) {
            updateGlobal(global.copy(startupView = GlobalSettings.STARTUP_VIEW_CUSTOM))
        }
        viewModelScope.launch {
            transport.setCustomLcdLayout(stamped)?.let { ack ->
                val ackList = _customLcdScreens.value.toMutableList()
                ackList[ack.screenId.coerceIn(0, 2)] = ack
                _customLcdScreens.value = ackList
                if (ack.screenId == 0) _customLcdLayout.value = ack
            }
        }
    }

    fun resetCustomLcdLayout(templateIdx: Int, screenId: Int = 0) {
        val sid = screenId.coerceIn(0, 2)
        val fallback = org.opengp150.suite.protocol.CustomLcdLayout.factoryTemplate(templateIdx, sid)
        val list = _customLcdScreens.value.toMutableList()
        list[sid] = fallback
        _customLcdScreens.value = list
        if (sid == 0) _customLcdLayout.value = fallback
        viewModelScope.launch {
            transport.resetCustomLcdLayout(templateIdx, sid)?.let { ack ->
                val ackList = _customLcdScreens.value.toMutableList()
                ackList[sid] = ack
                _customLcdScreens.value = ackList
                if (sid == 0) _customLcdLayout.value = ack
            }
        }
    }

    /** Silent one-way telemetry apply — never echoes writes back to pedal. */
    fun applyRemoteWhitebox(spec: org.opengp150.suite.protocol.WhiteboxSpec) {
        val clean = spec.clamped()
        _whiteboxSpec.value = clean
        whiteboxNetlistText = clean.toAmpNetlist()
        if (!clean.enabled) {
            whiteboxInspectIdx = clean.activeSchematicId
        }
    }

    /** Silent one-way M7F cycle telemetry apply — never echoes writes back to pedal. */
    fun applyRemoteNamDiag(diag: org.opengp150.suite.protocol.NamDiagSnapshot) {
        _namDiag.value = diag
        _wbCycles.value = diag.wbCycles
    }

    fun refreshWhitebox() {
        val generation = connectionGeneration
        viewModelScope.launch {
            transport.getWhitebox()?.let {
                if (generation != connectionGeneration) return@launch
                if (pollGuard.isWhiteboxPollBlocked(System.currentTimeMillis())) return@launch
                applyRemoteWhitebox(it)
            }
            transport.getNamDiag()?.let {
                if (generation != connectionGeneration) return@launch
                applyRemoteNamDiag(it)
            }
        }
    }

    fun pushWhitebox(spec: org.opengp150.suite.protocol.WhiteboxSpec) {
        val clean = spec.clamped()
        pollGuard.markWhiteboxEdit(System.currentTimeMillis())
        _whiteboxSpec.value = clean
        whiteboxNetlistText = clean.toAmpNetlist()
        // Keep Slot 4 enabled when custom mode is toggled OFF so built-in schematic amp runs.
        val updatedMods = preset.modules.map { m ->
            if (m.slot == 4) m.copy(enabled = true) else m
        }
        preset = preset.copy(modules = updatedMods)
        val generation = connectionGeneration
        viewModelScope.launch {
            transport.setWhitebox(clean)?.let { ack ->
                if (generation != connectionGeneration) return@launch
                if (!pollGuard.isWhiteboxPollBlocked(System.currentTimeMillis() - 100L)) {
                    applyRemoteWhitebox(ack)
                }
            }
        }
    }

    fun selectBuiltinSchematic(ampId: Int) {
        val id = ampId.coerceIn(0, org.opengp150.suite.protocol.WhiteboxCatalog.BUILTIN_AMP_COUNT - 1)
        whiteboxInspectIdx = id
        val cur = _whiteboxSpec.value
        val next = if (whiteboxAutoSeed) {
            org.opengp150.suite.protocol.WhiteboxSpec.fromBuiltin(id, enabled = false)
                .copy(routingOrder = cur.routingOrder, midStackSplit = cur.midStackSplit)
        } else {
            cur.copy(enabled = false, activeSchematicId = id)
        }
        val ampFxId = BlockCatalog.effectIdForModel(4, id)
        val updatedMods = preset.modules.map { m ->
            if (m.slot == 4) m.copy(effectId = ampFxId, enabled = true) else m
        }
        preset = preset.copy(modules = updatedMods)
        pushWhitebox(next)
        viewModelScope.launch {
            transport.setBlockEffect(4, ampFxId)
            transport.setBlockPower(4, true)
        }
    }

    fun seedCustomFromInspected() {
        val id = whiteboxInspectIdx.coerceIn(0, org.opengp150.suite.protocol.WhiteboxCatalog.BUILTIN_AMP_COUNT - 1)
        val cur = _whiteboxSpec.value
        val seeded = org.opengp150.suite.protocol.WhiteboxSpec.fromBuiltin(id, enabled = cur.enabled)
            .copy(routingOrder = cur.routingOrder, midStackSplit = cur.midStackSplit)
        pushWhitebox(seeded)
    }

    fun applyWhiteboxNetlist(text: String) {
        whiteboxNetlistText = text
        val parsed = org.opengp150.suite.protocol.WhiteboxSpec.fromAmpNetlist(text, _whiteboxSpec.value)
        pushWhitebox(parsed)
    }

    fun resetWhiteboxNetlistFromSliders() {
        whiteboxNetlistText = _whiteboxSpec.value.toAmpNetlist()
    }

    fun updateTuner(next: TunerState) {
        tuner = next
        viewModelScope.launch { transport.setTuner(next)?.let { tuner = it } }
    }

    fun updateDrum(next: DrumState) {
        drum = next
        viewModelScope.launch { transport.setDrum(next)?.let { drum = it } }
    }

    fun loadSetlist(listIdx: Int) {
        val li = listIdx.coerceIn(0, 7)
        activeSetlistIdx = li
        viewModelScope.launch {
            val sl = transport.getSetlist(li)
            if (sl != null) {
                activeSetlist = sl
                setlistStatus = "Loaded Set ${li + 1} (${sl.songCount} songs)"
            } else {
                setlistStatus = "Failed to load Set ${li + 1}"
            }
        }
    }

    fun saveActiveSetlist() {
        val li = activeSetlistIdx.coerceIn(0, 7)
        val sl = activeSetlist
        viewModelScope.launch {
            val ok = transport.writeSetlist(li, sl)
            setlistStatus = if (ok) "Saved Set ${li + 1} to pedal flash" else "Setlist save failed"
        }
    }

    fun jumpSetlistSong(songIdx: Int) {
        val li = activeSetlistIdx.coerceIn(0, 7)
        viewModelScope.launch {
            if (transport.selectSetlistSong(li, songIdx)) {
                globalSession.patchLocal { it.copy(activeSetlistIdx = li, activeSongIdx = songIdx) }
                refreshPresetAndMidi()
            }
        }
    }

    fun startAutoInputTrimWizard() {
        autoTrimJob?.cancel()
        autoTrimActive = true
        autoTrimPeakLinear = 0f
        autoTrimLiveLinear = 0f
        autoTrimSecondsLeft = 5
        autoTrimMessage = "Strum your loudest chord for 5 seconds..."
        autoTrimJob = viewModelScope.launch {
            val endMs = System.currentTimeMillis() + 5000L
            while (true) {
                val remMs = endMs - System.currentTimeMillis()
                if (remMs <= 0L) break
                autoTrimSecondsLeft = ((remMs + 999L) / 1000L).toInt().coerceIn(1, 5)
                val ext = transport.getExtDiag()
                val rawPk = if (ext != null) {
                    ext.rawAdcPeak
                } else {
                    val trimLin = Math.pow(10.0, global.inputLevelDb.toDouble() / 20.0).toFloat().coerceAtLeast(0.05f)
                    (latestInputPeakLinear / trimLin).coerceIn(0f, 4f)
                }
                autoTrimLiveLinear = maxOf(rawPk, autoTrimLiveLinear * 0.85f)
                rawAdcPeakLinear = rawPk
                if (rawPk > autoTrimPeakLinear) {
                    autoTrimPeakLinear = rawPk
                }
                val liveDb = 20.0 * kotlin.math.log10(autoTrimLiveLinear.coerceAtLeast(1e-5f).toDouble())
                val pkDb = 20.0 * kotlin.math.log10(autoTrimPeakLinear.coerceAtLeast(1e-5f).toDouble())
                autoTrimMessage = "Strum hard! Live %.0f dBFS | Peak %.1f dBFS".format(liveDb, pkDb)
                delay(100L)
            }
            autoTrimActive = false
            autoTrimSecondsLeft = 0
            val pk = autoTrimPeakLinear
            val nextDb = recommendGainCalibrationDb(pk, global.inputLevelDb)
            if (pk < 0.001f) {
                autoTrimMessage = "Signal too quiet (<-60 dBFS); gain unchanged (${global.inputLevelDb} dB)."
            } else {
                val pkDb = 20.0 * kotlin.math.log10(pk.toDouble())
                autoTrimMessage = "Raw peak %.1f dBFS -> Applied gain %+d dB (target -6 dBFS).".format(pkDb, nextDb)
                updateGlobal(global.copy(inputLevelDb = nextDb))
            }
        }
    }

    fun cancelGainCalibration() {
        autoTrimJob?.cancel()
        autoTrimActive = false
        autoTrimSecondsLeft = 0
        autoTrimLiveLinear = 0f
        autoTrimMessage = "Gain Calibration cancelled."
    }

    fun factoryReset(scope: Int) {
        val sc = scope.coerceIn(0, 2)
        val label = when (sc) {
            0 -> "Reset Global"
            1 -> "Reset Patches"
            else -> "Full Factory Reset"
        }
        viewModelScope.launch {
            if (transport.factoryReset(sc)) {
                statusText = "$label complete."
                refreshAll()
            } else {
                statusText = "$label failed."
            }
        }
    }

    fun exportOgpShareCode(): String {
        val payload = OgpSharePayload(
            preset = preset.encode(),
            ctrlMap = ctrlMap,
            midiCfg = PresetMidiConfig(stomps = stomps, ccMaps = ccMaps),
            sceneLedColors = global.sceneLedColors,
        )
        return payload.encodeShareCode()
    }

    fun importOgpShareCode(code: String): Pair<Boolean, String> {
        val res = OgpSharePayload.decodeShareCode(code)
        val payload = res.getOrNull() ?: return false to (res.exceptionOrNull()?.message ?: "Invalid OGP1 code")
        val decodedPreset = PresetSnapshot.decode(payload.preset) ?: return false to "Invalid preset data inside OGP1"
        preset = decodedPreset
        ctrlMap = payload.ctrlMap
        stomps = payload.midiCfg.stomps
        ccMaps = payload.midiCfg.ccMaps
        globalSession.patchLocal { it.copy(sceneLedColors = payload.sceneLedColors) }
        presetDirty = true
        viewModelScope.launch {
            transport.setChainOrder(decodedPreset.order)
            for (m in decodedPreset.modules) {
                transport.setBlockEffect(m.slot, m.effectId)
                transport.setBlockPower(m.slot, m.enabled)
                if (!BlockCatalog.isEmptyEffect(m.effectId)) {
                    for (pi in m.params.indices) {
                        transport.setBlockParam(m.slot, m.effectId, pi, m.params[pi])
                    }
                }
            }
            transport.setCtrlMap(payload.ctrlMap)
            for (i in 0 until 12) {
                transport.setStompSlot(i, payload.midiCfg.stomps[i])
                transport.setCcMap(i, payload.midiCfg.ccMaps[i])
            }
            transport.setGlobal(global)
        }
        val namOcc = BooleanArray(BlockCatalog.NAM_BANK) { i ->
            val nm = namSlots.getOrNull(i)?.second.orEmpty()
            nm.isNotBlank() && nm != "(Empty)"
        }
        val irOcc = BooleanArray(10) { i ->
            val nm = cabSlots.getOrNull(i)?.second.orEmpty()
            nm.isNotBlank() && nm != "(Empty)"
        }
        val missing = payload.checkMissingAssets(namOcc, irOcc)
        val msg = if (missing.isEmpty()) {
            "Imported '${decodedPreset.name}'"
        } else {
            "Imported '${decodedPreset.name}' — Missing: ${missing.joinToString("; ")}"
        }
        statusText = msg
        return true to msg
    }

    fun setFootswitchMode(mode: Int) {
        val generation = connectionGeneration
        globalSession.setFootswitchMode(mode.coerceIn(0, 4))
        viewModelScope.launch {
            transport.setFootswitchMode(mode)?.let { (fm, list) ->
                if (generation != connectionGeneration) return@launch
                globalSession.setFootswitchMode(fm)
                stomps = list
            }
        }
    }

    fun selectScene(sceneIdx: Int) {
        if (sceneSyncReducer.applyingRemote) return
        val idx = sceneIdx.coerceIn(0, 3)
        activeScene = idx
        sceneSyncReducer.syncLocal(preset, idx, presetDirty)
        viewModelScope.launch {
            transport.selectScene(idx)?.let { activeScene = it }
            transport.readPreset(null)?.let {
                preset = it
                presetNames = presetNames + (it.slot to it.name)
                lastObservedBlocksMask = SceneSyncReducer.maskFromModules(it.modules)
                sceneSyncReducer.syncLocal(it, activeScene, presetDirty)
            }
        }
    }

    fun copySceneToNext() {
        val next = (activeScene + 1) % 4
        viewModelScope.launch {
            transport.copyScene(activeScene, next)?.let { activeScene = it }
        }
    }

    fun resetActiveScene() {
        val idx = activeScene
        viewModelScope.launch {
            transport.resetScene(idx)?.let { activeScene = it }
            transport.readPreset(null)?.let {
                preset = it
                presetNames = presetNames + (it.slot to it.name)
            }
        }
    }

    fun looperAction(op: Int) {
        viewModelScope.launch {
            transport.looperAction(op)?.let { looper = it }
        }
    }

    fun updateLooperConfig(levelPct: Int, feedbackPct: Int, postFx: Boolean) {
        looper = looper.copy(
            levelPct = levelPct.coerceIn(0, 100),
            feedbackPct = feedbackPct.coerceIn(0, 100),
            postFx = postFx,
        )
        viewModelScope.launch {
            transport.setLooperConfig(levelPct, feedbackPct, postFx)?.let { looper = it }
        }
    }

    fun triggerStomp(idx: Int) {
        val generation = connectionGeneration
        viewModelScope.launch {
            transport.triggerStomp(idx, true)?.let { (fm, list) ->
                if (generation != connectionGeneration) return@launch
                globalSession.setFootswitchMode(fm)
                stomps = list
            }
            refreshPresetAndMidi()
        }
    }

    fun saveStompSlot(idx: Int, assign: StompAssign) {
        val generation = connectionGeneration
        val next = stomps.toMutableList()
        next[idx.coerceIn(0, 11)] = assign
        stomps = next
        viewModelScope.launch {
            transport.setStompSlot(idx, assign)?.let { (fm, list) ->
                if (generation != connectionGeneration) return@launch
                globalSession.setFootswitchMode(fm)
                stomps = list
            }
        }
    }

    fun applyFourSwitchTemplate() {
        val generation = connectionGeneration
        val next = PresetMidiConfig.fourSwitchTemplate(stomps)
        stomps = next
        viewModelScope.launch {
            for (idx in 2..5) {
                transport.setStompSlot(idx, next[idx])?.let { (fm, list) ->
                    if (generation != connectionGeneration) return@launch
                    globalSession.setFootswitchMode(fm)
                    stomps = list
                }
            }
            statusText = "Applied 4-Switch MIDI (A-D) quick template across TRS, USB & BLE MIDI"
        }
    }

    fun scanBtMidiControllers(context: Context) {
        if (btBridgeScanning) return
        btBridgeJob?.cancel()
        btBridgeScanning = true
        val appCtx = context.applicationContext
        btBridgeJob = viewModelScope.launch {
            val res = BleMidiBridge.scanControllers(appCtx, durationMs = 3500L) { snap ->
                viewModelScope.launch { btBridgeDevices = snap }
            }
            btBridgeScanning = false
            res.onSuccess { btBridgeDevices = it }
                .onFailure { statusText = it.message ?: "BT MIDI scan failed" }
        }
    }

    fun connectBtMidiController(context: Context, device: DiscoveredBleDevice) {
        btBridgeJob?.cancel()
        btBridgeScanning = false
        val appCtx = context.applicationContext
        viewModelScope.launch {
            statusText = "Connecting BT MIDI controller: ${device.name}..."
            val ok = btMidiBridge.connect(appCtx, device.device, device.name)
            statusText = if (ok) {
                "BT MIDI Bridge active: ${device.name} -> GP-150"
            } else {
                "Could not connect BT MIDI controller: ${device.name}"
            }
        }
    }

    fun disconnectBtMidiController() {
        btMidiBridge.disconnect()
        statusText = "BT MIDI Controller Bridge disconnected"
    }

    override fun onCleared() {
        presetScanJob?.cancel()
        presetSwitchJob?.cancel()
        bleJob?.cancel()
        btBridgeJob?.cancel()
        autoTrimJob?.cancel()
        saveBannerJob?.cancel()
        btMidiBridge.close()
        runCatching { transport.close() }
        super.onCleared()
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
        if (uploadProgress != null) return
        viewModelScope.launch {
            uploadProgress = 0.01f
            uploadStage = "Reading file..."
            try {
                val (fileName, rawBytes) = withContext(Dispatchers.IO) {
                    val nm = context.contentResolver.query(uri, null, null, null, null)?.use { cursor ->
                        val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                        if (idx >= 0 && cursor.moveToFirst()) cursor.getString(idx) else null
                    } ?: (if (isNam) "Model.nam" else "Cab.wav")
                    val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                    nm to bytes
                }
                if (rawBytes == null || rawBytes.isEmpty()) {
                    statusText = "Could not read $fileName (empty or permission denied)."
                    return@launch
                }
                val cleanName = String(
                    org.opengp150.suite.protocol.AssetPrep.sanitizeDisplayName48(fileName),
                    Charsets.UTF_8,
                ).trimEnd('\u0000').ifEmpty { fileName.substringBeforeLast('.') }

                val lowerName = fileName.lowercase()
                val targetRate = irSampleRate
                if (isNam || lowerName.endsWith(".nam")) {
                    val seqRes = withContext(Dispatchers.Default) {
                        org.opengp150.suite.protocol.AssetPrep.parseSequentialNam(rawBytes, targetRate)
                    }
                    val seq = seqRes.getOrNull()
                    if (seq != null) {
                        pendingSequentialRig = cleanName to seq
                        val cabIdx = preset.modules.indexOfFirst {
                            !BlockCatalog.isEmptyEffect(it.effectId) && BlockCatalog.categoryFromId(it.slot, it.effectId) == 6
                        }.let { if (it >= 0) it else 6 }
                        val cabSlot = ((preset.modules.getOrNull(cabIdx)?.params?.getOrNull(3)?.roundToInt() ?: 1) - 1)
                            .coerceIn(0, 9)
                        val ok0 = transport.uploadLibraryAsset(true, slot, cleanName, seq.stage0Opnm) { pct, msg ->
                            uploadProgress = (pct * 0.5f).coerceIn(0f, 1f)
                            uploadStage = "NAM: $msg"
                        }
                        if (!ok0) {
                            statusText = "Sequential Stage 0 failed: ${transport.lastErrorMessage() ?: "retry"}"
                            return@launch
                        }
                        val ok1 = transport.uploadLibraryAsset(false, cabSlot, "${cleanName}_Cab", seq.stage1Cab) { pct, msg ->
                            uploadProgress = (0.5f + pct * 0.5f).coerceIn(0f, 1f)
                            uploadStage = "CAB: $msg"
                        }
                        if (!ok1) {
                            statusText = "Sequential Stage 1 failed: ${transport.lastErrorMessage() ?: "retry"}"
                            return@launch
                        }
                        val cabEid = preset.modules.getOrNull(cabIdx)?.effectId ?: BlockCatalog.effectIdForModel(6, 0)
                        transport.setBlockPower(cabIdx, true)
                        transport.setBlockParam(cabIdx, cabEid, 3, (cabSlot + 1).toFloat())
                        if (seq.stage1Summary.outChannels == 2) {
                            transport.setBlockParam(cabIdx, cabEid, 15, 1f)
                        }
                        namSlots = transport.getLibrarySlots(true)
                        cabSlots = transport.getLibrarySlots(false)
                        transport.readPreset(null)?.let { preset = it; presetDirty = false }
                        statusText = "Loaded Sequential Rig: A2-Lite -> NAM, Cab -> CAB"
                        return@launch
                    }
                    if (seqRes.isFailure) {
                        statusText = "Sequential import failed for $fileName: ${seqRes.exceptionOrNull()?.message ?: "invalid"}"
                        return@launch
                    }
                }

                uploadProgress = 0.03f
                uploadStage = if (isNam) "Compiling NAM '$cleanName'..." else "Preparing 2048-tap IR '$cleanName'..."
                var cabNamStereo = false
                val compiledRes = withContext(Dispatchers.Default) {
                    if (isNam) {
                        org.opengp150.suite.protocol.AssetPrep.prepareNamA2Lite(rawBytes)
                    } else if (lowerName.endsWith(".nam") || lowerName.endsWith(".opnm")) {
                        org.opengp150.suite.protocol.AssetPrep.prepareCabNam(rawBytes, targetRate).map { (b, info) ->
                            cabNamStereo = info.outChannels == 2
                            b
                        }
                    } else {
                        org.opengp150.suite.protocol.AssetPrep.prepareIrWav(rawBytes, targetRate)
                    }
                }
                val preparedBytes = compiledRes.getOrElse { err ->
                    statusText = "Import failed for $fileName: ${err.message ?: "unsupported format"}"
                    return@launch
                }
                val ok = transport.uploadLibraryAsset(isNam, slot, cleanName, preparedBytes) { pct, msg ->
                    uploadProgress = pct.coerceIn(0f, 1f)
                    uploadStage = msg
                }
                if (ok && !isNam && cabNamStereo) {
                    val cabIdx = preset.modules.indexOfFirst {
                        !BlockCatalog.isEmptyEffect(it.effectId) && BlockCatalog.categoryFromId(it.slot, it.effectId) == 6
                    }.let { if (it >= 0) it else 6 }
                    val cabEid = preset.modules.getOrNull(cabIdx)?.effectId ?: BlockCatalog.effectIdForModel(6, 0)
                    transport.setBlockParam(cabIdx, cabEid, 15, 1f)
                }
                statusText = if (ok) {
                    "Uploaded '$cleanName' to ${if (isNam) "NAM" else "IR"} #${slot + 1}"
                } else {
                    val reason = transport.lastErrorMessage() ?: "check connection & retry"
                    "Upload failed for '$cleanName': $reason"
                }
                if (ok) {
                    namSlots = transport.getLibrarySlots(true)
                    cabSlots = transport.getLibrarySlots(false)
                    transport.readPreset(null)?.let {
                        preset = it
                        presetDirty = false
                    }
                }
            } finally {
                uploadProgress = null
                uploadStage = ""
            }
        }
    }

    fun refreshUserFx() {
        viewModelScope.launch {
            userFxSlots = transport.listUserFx()
        }
    }

    fun importUserFxFile(context: Context, uri: Uri, slot: Int, catOverride: Int? = null) {
        if (uploadProgress != null) return
        val s = slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1)
        viewModelScope.launch {
            uploadProgress = 0.05f
            uploadStage = "Reading .ogfx plugin..."
            try {
                val rawBytes = withContext(Dispatchers.IO) {
                    context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                }
                if (rawBytes == null || rawBytes.size < 256) {
                    statusText = "Invalid .ogfx file (empty or too small)."
                    return@launch
                }
                val payload = if (catOverride != null) {
                    UserFxSlot.reclassifyOgfxBytes(rawBytes, catOverride) ?: run {
                        statusText = "Invalid .ogfx header magic."
                        return@launch
                    }
                } else {
                    rawBytes
                }
                val res = transport.uploadUserFx(s, payload) { pct, msg ->
                    uploadProgress = pct.coerceIn(0f, 1f)
                    uploadStage = msg
                }
                res.onSuccess {
                    userFxSlots = transport.listUserFx()
                    val catName = userFxSlots.getOrNull(s)?.categoryLabel ?: "OTHR"
                    statusText = "Uploaded Custom FX #${s + 1} [$catName]"
                }.onFailure { err ->
                    statusText = "Custom FX upload failed: ${err.message ?: "unknown error"}"
                }
            } finally {
                uploadProgress = null
                uploadStage = ""
            }
        }
    }

    fun classifyUserFx(slot: Int, newCat: Int) {
        val s = slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1)
        viewModelScope.launch {
            val upd = transport.classifyUserFx(s, newCat)
            if (upd != null) {
                userFxSlots = userFxSlots.map { if (it.slot == s) upd else it }
                statusText = "FX #${s + 1} classified as ${upd.categoryLabel}"
            } else {
                statusText = "Failed to classify FX #${s + 1}"
            }
        }
    }

    fun assignUserFx(slot: Int, chainSlot0Based: Int) {
        val s = slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1)
        val ch = chainSlot0Based.coerceIn(0, 11)
        viewModelScope.launch {
            val upd = transport.assignUserFx(s, ch)
            if (upd != null) {
                transport.readPreset(null)?.let {
                    preset = it
                    presetDirty = false
                }
                statusText = "Assigned FX #${s + 1} to chain slot ${ch + 1}"
            } else {
                statusText = "Failed to assign FX #${s + 1}"
            }
        }
    }

    fun deleteUserFx(slot: Int) {
        val s = slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1)
        viewModelScope.launch {
            val upd = transport.deleteUserFx(s)
            if (upd != null) {
                userFxSlots = userFxSlots.map { if (it.slot == s) upd else it }
                statusText = "Cleared Custom FX #${s + 1}"
            } else {
                statusText = "Failed to clear Custom FX #${s + 1}"
            }
        }
    }

    fun checkForUpdates(silent: Boolean = false) {
        if (otaChecking || otaFlashing) return
        if (silent && otaStartupChecked) return
        otaStartupChecked = true
        otaChecking = true
        if (!silent) {
            otaCheckError = null
        }
        viewModelScope.launch {
            try {
                val res = runCatching { withContext(Dispatchers.IO) { OtaUpdater.fetchLatestGithubRelease() } }
                res.onSuccess { rel ->
                    latestOtaRelease = rel
                    otaCheckError = null
                }.onFailure { err ->
                    if (!silent) {
                        otaCheckError = err.message ?: "Unknown error"
                    }
                }
            } finally {
                otaChecking = false
            }
        }
    }

    fun startOtaFlash(context: Context, binBytes: ByteArray, expectedVersion: String? = null) {
        if (otaFlashing || uploadProgress != null) return
        if (connectionKind == TransportKind.DEMO) {
            otaFlashError = "Connect GP-150 via BLE or USB-C OTG before flashing."
            return
        }
        otaFlashError = null
        otaCompleteVersion = null

        // Mandatory host-side HTFW safety preflight before transmitting byte 0
        val verifiedPkg = UsbFirmwareUpdater.verifyFirmwarePackage(binBytes).getOrElse { err ->
            val errMsg = err.message ?: "Unsafe firmware image rejected"
            otaFlashError = errMsg
            statusText = errMsg
            return
        }

        val useUsbOtg = (flashTransportMode == FlashTransportMode.USB_OTG) && (transport is UsbMidiTransport)
        if (!useUsbOtg && connectionKind == TransportKind.USB_OTG && transport.isBootloaderMode) {
            val errMsg = "GP-150 is in USB Bootloader — switch flash method to USB-C OTG."
            otaFlashError = errMsg
            statusText = errMsg
            return
        }

        val wasBle = !useUsbOtg && connectionKind == TransportKind.BLE_MIDI
        val appContext = context.applicationContext
        otaFlashing = true
        otaFlashProgress = 0.01f
        otaFlashMessage = "Verifying ${verifiedPkg.deviceName} ${verifiedPkg.version} (${verifiedPkg.appRegion.size / 1024} KiB)..."

        viewModelScope.launch {
            try {
                if (useUsbOtg) {
                    val usb = transport as UsbMidiTransport
                    val usbRes = UsbFirmwareUpdater.flashOverUsbOtg(usb, binBytes) { pct, msg ->
                        otaFlashProgress = pct.coerceIn(0f, 1f)
                        otaFlashMessage = msg
                    }
                    usbRes.getOrElse { err ->
                        otaFlashError = err.message ?: "USB-C OTG flash failed"
                        otaFlashMessage = "USB Flash failed: $otaFlashError"
                        statusText = otaFlashMessage
                        return@launch
                    }
                } else {
                    val res = transport.bulkTransfer(BulkTarget.OTA_APP, 0, verifiedPkg.appRegion) { pct, msg ->
                        otaFlashProgress = pct.coerceIn(0f, 1f)
                        otaFlashMessage = msg
                    }
                    res.getOrElse { err ->
                        otaFlashError = err.message ?: "OTA transfer failed"
                        otaFlashMessage = "OTA failed: ${otaFlashError}"
                        statusText = otaFlashMessage
                        return@launch
                    }
                }

                // Expected reboot disconnect: wait up to 30s for normal app mode + verified live version
                otaFlashProgress = 0.99f
                otaFlashMessage = "Flashing verified firmware & rebooting GP-150..."
                statusText = otaFlashMessage
                transport.close()
                advanceConnectionGeneration()

                delay(3500L)
                val deadline = System.currentTimeMillis() + 30_000L
                var reconnected = false
                while (System.currentTimeMillis() < deadline) {
                    if (wasBle) {
                        val dev = lastBleDevice
                        if (dev != null) {
                            val ble = BleMidiTransport.connect(appContext, dev, lastBleDisplayName)
                            if (ble.awaitReady(timeoutMs = 5000L) && ble.openSession()) {
                                ble.onHardwarePresetChanged = { slot -> onExternalPresetSwitch(slot) }
                                ble.onSceneSync = { ev -> onRemoteSceneSync(ev) }
                                transport = ble
                                connectionKind = TransportKind.BLE_MIDI
                                connectionLabel = ble.label
                                reconnected = true
                                break
                            }
                            ble.close()
                        }
                    } else {
                        val dev = UsbMidiTransport.findDevice(appContext)
                        val usb = dev?.let { UsbMidiTransport.open(appContext, it) }
                        if (usb != null && !usb.isBootloaderMode) {
                            usb.onHardwarePresetChanged = { slot -> onExternalPresetSwitch(slot) }
                            usb.onSceneSync = { ev -> onRemoteSceneSync(ev) }
                            transport = usb
                            usb.openSession()
                            connectionKind = TransportKind.USB_OTG
                            connectionLabel = usb.label
                            reconnected = true
                            break
                        }
                        usb?.close()
                    }
                    delay(1200L)
                }

                if (reconnected) {
                    lastObservedBlocksMask = -1
                    advanceConnectionGeneration()
                    val generation = connectionGeneration
                    val info = refreshFirmwareInfo()
                    if (generation != connectionGeneration) return@launch
                    refreshGlobalSettings()
                    if (generation != connectionGeneration) return@launch
                    if (info == null) {
                        otaCompleteVersion = null
                        val errMsg = "Device did not boot into new firmware — recover via USB-C --flash-fw"
                        otaFlashError = errMsg
                        otaFlashMessage = errMsg
                        statusText = errMsg
                    } else {
                        val liveVer = info.displayVersion
                        val pkgBid = verifiedPkg.buildIdentity?.buildId?.takeIf { it > 0L }
                        val verOk = when {
                            pkgBid != null && info.buildId > 0L -> info.buildId >= pkgBid
                            expectedVersion != null -> OtaUpdater.compareSemver(liveVer, expectedVersion) >= 0
                            else -> true
                        }
                        refreshPresetAndMidi()
                        if (generation != connectionGeneration) return@launch
                        if (verOk) {
                            otaFlashError = null
                            otaCompleteVersion = liveVer
                            otaFlashMessage = "OTA Update Succeeded — Now running v$liveVer"
                            statusText = otaFlashMessage
                        } else {
                            otaCompleteVersion = null
                            val errMsg = "Device did not boot into new firmware (running v$liveVer, expected v$expectedVersion) — recover via USB-C --flash-fw"
                            otaFlashError = errMsg
                            otaFlashMessage = errMsg
                            statusText = errMsg
                        }
                    }
                } else {
                    connectionKind = TransportKind.DEMO
                    transport = DemoTransport()
                    connectionLabel = transport.label
                    advanceConnectionGeneration()
                    refreshGlobalSettings()
                    otaCompleteVersion = null
                    val errMsg = "Device did not boot into new firmware — recover via USB-C --flash-fw"
                    otaFlashError = errMsg
                    otaFlashMessage = errMsg
                    statusText = errMsg
                }
            } finally {
                otaFlashing = false
                otaFlashProgress = null
            }
        }
    }
}
