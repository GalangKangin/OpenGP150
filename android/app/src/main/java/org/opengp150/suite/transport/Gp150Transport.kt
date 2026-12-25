// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.transport

import org.opengp150.suite.protocol.BlockCatalog
import org.opengp150.suite.protocol.BulkError
import org.opengp150.suite.protocol.BulkState
import org.opengp150.suite.protocol.BulkStatus
import org.opengp150.suite.protocol.BulkTarget
import org.opengp150.suite.protocol.CmdBuilders
import org.opengp150.suite.protocol.CustomFwInfoSnapshot
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.protocol.LooperStatus
import org.opengp150.suite.protocol.MidiCcParamMap
import org.opengp150.suite.protocol.MidiDiagSnapshot
import org.opengp150.suite.protocol.MidiLearnState
import org.opengp150.suite.protocol.ModuleSnapshot
import org.opengp150.suite.protocol.PresetMidiConfig
import org.opengp150.suite.protocol.PresetSnapshot
import org.opengp150.suite.protocol.ProtocolConst
import org.opengp150.suite.protocol.StompAssign
import org.opengp150.suite.protocol.TelemetrySnapshot
import org.opengp150.suite.protocol.TunerState

enum class TransportKind(val label: String) {
    DEMO("Demo Simulator"),
    USB_OTG("USB-C OTG"),
    BLE_MIDI("BLE MIDI"),
}

interface Gp150Transport {
    val kind: TransportKind
    val label: String
    val isConnected: Boolean
    val isBootloaderMode: Boolean get() = false
    var onHardwarePresetChanged: ((Int) -> Unit)?

    suspend fun openSession(): Boolean
    suspend fun readPreset(slot: Int? = null): PresetSnapshot?
    suspend fun savePreset(slot: Int, name: String): Boolean
    suspend fun renamePreset(slot: Int, name: String): Boolean
    suspend fun setBlockPower(slot: Int, enabled: Boolean)
    suspend fun setBlockEffect(slot: Int, effectId: Long)
    suspend fun setBlockParam(slot: Int, effectId: Long, paramIdx: Int, value: Float)
    suspend fun setChainOrder(order: IntArray)
    suspend fun getGlobal(): GlobalSettings?
    suspend fun setGlobal(g: GlobalSettings): GlobalSettings?
    suspend fun getCtrlMap(): org.opengp150.suite.protocol.PresetControlMap? = null
    suspend fun setCtrlMap(m: org.opengp150.suite.protocol.PresetControlMap): org.opengp150.suite.protocol.PresetControlMap? = null
    suspend fun factoryReset(scope: Int): Boolean = false
    suspend fun getTuner(): TunerState?
    suspend fun setTuner(t: TunerState): TunerState?
    suspend fun getDrum(): org.opengp150.suite.protocol.DrumState? = null
    suspend fun setDrum(d: org.opengp150.suite.protocol.DrumState): org.opengp150.suite.protocol.DrumState? = null
    suspend fun getSetlist(listIdx: Int): org.opengp150.suite.protocol.Setlist? = null
    suspend fun writeSetlist(listIdx: Int, sl: org.opengp150.suite.protocol.Setlist): Boolean = false
    suspend fun selectSetlistSong(listIdx: Int, songIdx: Int): Boolean = false
    suspend fun getStompConfig(): Pair<Int, List<StompAssign>>?
    suspend fun setStompSlot(idx: Int, assign: StompAssign): Pair<Int, List<StompAssign>>?
    suspend fun setFootswitchMode(mode: Int): Pair<Int, List<StompAssign>>?
    suspend fun triggerStomp(idx: Int, pressed: Boolean): Pair<Int, List<StompAssign>>?
    suspend fun getCcMaps(): Pair<MidiLearnState, List<MidiCcParamMap>>?
    suspend fun setCcMap(idx: Int, map: MidiCcParamMap): Pair<MidiLearnState, List<MidiCcParamMap>>?
    suspend fun armMidiLearnStomp(slot: Int): Pair<MidiLearnState, List<MidiCcParamMap>>?
    suspend fun armMidiLearnParam(mapIdx: Int, blockSlot: Int, paramIdx: Int): Pair<MidiLearnState, List<MidiCcParamMap>>?
    suspend fun cancelMidiLearn(): Pair<MidiLearnState, List<MidiCcParamMap>>?
    suspend fun getActiveScene(): Int?
    suspend fun selectScene(sceneIdx: Int): Int?
    suspend fun copyScene(srcIdx: Int, dstIdx: Int): Int?
    suspend fun resetScene(sceneIdx: Int): Int?
    suspend fun getLooperStatus(): LooperStatus?
    suspend fun looperAction(op: Int): LooperStatus?
    suspend fun setLooperConfig(levelPct: Int, feedbackPct: Int, postFx: Boolean): LooperStatus?
    suspend fun getMidiDiag(): MidiDiagSnapshot?
    suspend fun getCustomInfo(): CustomFwInfoSnapshot?
    suspend fun getTelemetry(grSlot: Int? = null): TelemetrySnapshot?
    suspend fun readPresetNamesBatch(startSlot: Int, count: Int = 16): List<Pair<Int, String>>
    suspend fun getLibrarySlots(isNam: Boolean): List<Pair<Int, String>>
    suspend fun setAudioCfg(sampleRate: Int, irTaps: Int): Pair<Int, Int>? = null
    /** [onProgress] receives 0..1 and a short stage message while frames stream to the pedal. */
    suspend fun uploadLibraryAsset(
        isNam: Boolean,
        slot: Int,
        name: String,
        rawBytes: ByteArray,
        onProgress: (Float, String) -> Unit = { _, _ -> },
    ): Boolean
    suspend fun bulkTransfer(
        target: BulkTarget,
        slot: Int,
        data: ByteArray,
        onProgress: (Float, String) -> Unit = { _, _ -> },
    ): Result<BulkStatus>
    suspend fun sendRawMidi(bytes: ByteArray): Boolean = false
    fun lastErrorMessage(): String? = null
    fun close()
}

class DemoTransport : Gp150Transport {
    override val kind: TransportKind = TransportKind.DEMO
    override val label: String = "Offline GP-150 Simulator"
    override val isConnected: Boolean = true
    override var onHardwarePresetChanged: ((Int) -> Unit)? = null

    private var global = GlobalSettings()
    private var tuner = TunerState(enabled = false, noteIdx = 4, octave = 2, cents = -3, freqHz = 82.41f)
    private var drum = org.opengp150.suite.protocol.DrumState()
    private val demoSetlists = MutableList(8) { i -> org.opengp150.suite.protocol.Setlist(name = "Set ${i + 1}") }
    private var midiCfg = PresetMidiConfig()
    private var learn: MidiLearnState = MidiLearnState.Idle
    private var stompMask = 0b0000_0000_0101
    private var activeSlot = 1
    private var chainOrder = IntArray(12) { it }
    private val presetNamesMap = MutableList(100) { idx ->
        if (idx == 1) "OpenGP150 Clean" else "Preset %03d".format(idx)
    }
    private var modules = List(12) { s ->
        val eid = when (s) {
            2 -> 0xE402_0001L
            3 -> 0xE403_0001L
            4 -> 0xE404_0003L
            6 -> 0xE406_0001L
            9 -> 0xE409_0001L
            10 -> 0xE40A_0002L
            else -> BlockCatalog.EFFECT_ID_EMPTY
        }
        ModuleSnapshot(
            slot = s,
            enabled = s in listOf(2, 4, 6, 10),
            effectId = eid,
            params = FloatArray(BlockCatalog.MAX_SLOT_PARAMS) { p -> BlockCatalog.paramSpecs(s, eid).firstOrNull { it.idx == p }?.min?.let { mn ->
                val mx = BlockCatalog.paramSpecs(s, eid).firstOrNull { it.idx == p }?.max ?: mn
                if (mn < 0f && mx > 0f) 0f else (mn + mx) * 0.5f
            } ?: 0f },
        )
    }.toMutableList()

    private val namBank = MutableList(BlockCatalog.NAM_BANK) { i -> if (i == 0) "DblCal Edge A2" else "(Empty)" }
    private val cabBank = MutableList(10) { i -> if (i == 0) "Brit V-Cone 4x12" else "(Empty)" }

    override suspend fun openSession(): Boolean = true

    override suspend fun readPreset(slot: Int?): PresetSnapshot {
        slot?.let { activeSlot = it.coerceIn(1, 99) }
        return PresetSnapshot(
            slot = activeSlot,
            name = presetNamesMap.getOrElse(activeSlot) { "Preset $activeSlot" },
            order = chainOrder.clone(),
            routes = IntArray(12) { 0 },
            modules = modules.map { it.copy(params = it.params.clone()) },
        )
    }

    override suspend fun savePreset(slot: Int, name: String): Boolean {
        val s = slot.coerceIn(1, 99)
        activeSlot = s
        presetNamesMap[s] = name.trim().take(16).ifEmpty { "Preset %03d".format(s) }
        return true
    }

    override suspend fun renamePreset(slot: Int, name: String): Boolean = savePreset(slot, name)

    override suspend fun setBlockPower(slot: Int, enabled: Boolean) {
        val m = modules.getOrNull(slot) ?: return
        modules[slot] = m.copy(enabled = enabled)
    }

    override suspend fun setBlockEffect(slot: Int, effectId: Long) {
        val m = modules.getOrNull(slot) ?: return
        modules[slot] = m.copy(effectId = effectId, enabled = !BlockCatalog.isEmptyEffect(effectId))
    }

    override suspend fun setBlockParam(slot: Int, effectId: Long, paramIdx: Int, value: Float) {
        val m = modules.getOrNull(slot) ?: return
        if (paramIdx in m.params.indices) {
            m.params[paramIdx] = value
        }
    }

    override suspend fun setChainOrder(order: IntArray) {
        if (order.size == 12) {
            chainOrder = order.clone()
        }
    }

    override suspend fun getGlobal(): GlobalSettings = global
    private var demoCtrlMap = org.opengp150.suite.protocol.PresetControlMap()
    override suspend fun setGlobal(g: GlobalSettings): GlobalSettings {
        global = g
        return global
    }

    override suspend fun getCtrlMap(): org.opengp150.suite.protocol.PresetControlMap = demoCtrlMap
    override suspend fun setCtrlMap(m: org.opengp150.suite.protocol.PresetControlMap): org.opengp150.suite.protocol.PresetControlMap {
        demoCtrlMap = m
        return demoCtrlMap
    }

    override suspend fun getTuner(): TunerState = tuner
    override suspend fun setTuner(t: TunerState): TunerState {
        tuner = t
        return tuner
    }

    override suspend fun getDrum(): org.opengp150.suite.protocol.DrumState = drum
    override suspend fun setDrum(d: org.opengp150.suite.protocol.DrumState): org.opengp150.suite.protocol.DrumState {
        drum = d
        return drum
    }

    override suspend fun getSetlist(listIdx: Int): org.opengp150.suite.protocol.Setlist =
        demoSetlists[listIdx.coerceIn(0, 7)]

    override suspend fun writeSetlist(listIdx: Int, sl: org.opengp150.suite.protocol.Setlist): Boolean {
        demoSetlists[listIdx.coerceIn(0, 7)] = sl
        return true
    }

    override suspend fun selectSetlistSong(listIdx: Int, songIdx: Int): Boolean {
        val sl = demoSetlists[listIdx.coerceIn(0, 7)]
        if (sl.songCount <= 0) return false
        val song = sl.songs[songIdx.coerceIn(0, sl.songCount - 1)]
        activeSlot = song.presetIdx.coerceIn(1, 99)
        global = global.copy(activeSetlistIdx = listIdx.coerceIn(0, 7), activeSongIdx = songIdx.coerceIn(0, sl.songCount - 1))
        return true
    }

    override suspend fun factoryReset(scope: Int): Boolean {
        val sc = scope.coerceIn(0, 2)
        if (sc == 0 || sc >= 2) {
            global = GlobalSettings()
        }
        if (sc >= 1) {
            activeSlot = 1
            midiCfg = PresetMidiConfig()
            for (i in 0 until 8) {
                demoSetlists[i] = org.opengp150.suite.protocol.Setlist()
            }
        }
        return true
    }

    override suspend fun getStompConfig() = global.footswitchMode to midiCfg.stomps

    override suspend fun setStompSlot(idx: Int, assign: StompAssign): Pair<Int, List<StompAssign>> {
        val list = midiCfg.stomps.toMutableList()
        list[idx.coerceIn(0, 11)] = assign
        midiCfg = midiCfg.copy(stomps = list)
        return global.footswitchMode to midiCfg.stomps
    }

    override suspend fun setFootswitchMode(mode: Int): Pair<Int, List<StompAssign>> {
        global = global.copy(footswitchMode = mode.coerceIn(0, 4))
        return global.footswitchMode to midiCfg.stomps
    }

    override suspend fun triggerStomp(idx: Int, pressed: Boolean): Pair<Int, List<StompAssign>> {
        if (pressed) {
            stompMask = stompMask xor (1 shl idx.coerceIn(0, 11))
            midiCfg.stomps.getOrNull(idx)?.targets?.forEach { t ->
                if (t.kind == 1 && t.slot in 0..11) {
                    val on = ((stompMask ushr idx) and 1) != 0
                    modules[t.slot] = modules[t.slot].copy(enabled = on xor t.invert)
                }
            }
        }
        return global.footswitchMode to midiCfg.stomps
    }

    override suspend fun getCcMaps() = learn to midiCfg.ccMaps

    override suspend fun setCcMap(idx: Int, map: MidiCcParamMap): Pair<MidiLearnState, List<MidiCcParamMap>> {
        val list = midiCfg.ccMaps.toMutableList()
        list[idx.coerceIn(0, 11)] = map
        midiCfg = midiCfg.copy(ccMaps = list)
        return learn to midiCfg.ccMaps
    }

    override suspend fun armMidiLearnStomp(slot: Int): Pair<MidiLearnState, List<MidiCcParamMap>> {
        learn = MidiLearnState.ArmedStomp(slot)
        return learn to midiCfg.ccMaps
    }

    override suspend fun armMidiLearnParam(mapIdx: Int, blockSlot: Int, paramIdx: Int): Pair<MidiLearnState, List<MidiCcParamMap>> {
        learn = MidiLearnState.ArmedParam(mapIdx, blockSlot, paramIdx)
        return learn to midiCfg.ccMaps
    }

    override suspend fun cancelMidiLearn(): Pair<MidiLearnState, List<MidiCcParamMap>> {
        learn = MidiLearnState.Idle
        return learn to midiCfg.ccMaps
    }

    override suspend fun getMidiDiag(): MidiDiagSnapshot = MidiDiagSnapshot(
        midiCh = global.midiChannel,
        midiInSource = global.midiInSource,
        jackMode = global.extJackMode,
        footswitchMode = global.footswitchMode,
        stompActiveMask = stompMask,
        clockBpm = 120,
        clockLocked = false,
        learn = learn,
    )

    override suspend fun getCustomInfo(): CustomFwInfoSnapshot? = null

    override suspend fun getTelemetry(grSlot: Int?): TelemetrySnapshot = TelemetrySnapshot(
        activeSlot = activeSlot,
        dspLoadPct = 18.0f,
        inputPeak = 0.22f,
        outputPeak = 0.25f,
        grDb = if (grSlot == 0 || grSlot == 1) -4.2f else 0f,
        presetDirty = false,
        outputClip = false,
    )

    override suspend fun readPresetNamesBatch(startSlot: Int, count: Int): List<Pair<Int, String>> {
        val s = startSlot.coerceIn(1, 99)
        val n = count.coerceIn(1, 16).coerceAtMost(100 - s)
        return List(n) { i ->
            val slot = s + i
            slot to presetNamesMap.getOrElse(slot) { "Preset %03d".format(slot) }
        }
    }

    override suspend fun getLibrarySlots(isNam: Boolean): List<Pair<Int, String>> {
        val list = if (isNam) namBank else cabBank
        return list.mapIndexed { idx, nm -> idx to nm }
    }

    override suspend fun uploadLibraryAsset(
        isNam: Boolean,
        slot: Int,
        name: String,
        rawBytes: ByteArray,
        onProgress: (Float, String) -> Unit,
    ): Boolean {
        onProgress(1f, "Staged in demo mode")
        val bank = if (isNam) namBank else cabBank
        val idx = slot.coerceIn(0, if (isNam) BlockCatalog.NAM_BANK - 1 else 9)
        bank[idx] = name.ifBlank { BlockCatalog.SLOT_NAMES[if (isNam) 3 else 6] + " #$idx" }
        return true
    }

    override suspend fun setAudioCfg(sampleRate: Int, irTaps: Int): Pair<Int, Int> {
        val sr = if (sampleRate < 46_000) 44_100 else 48_000
        val taps = when (irTaps) {
            in 0..768 -> 512
            in 769..1536 -> 1024
            else -> 2048
        }
        return sr to taps
    }

    override suspend fun bulkTransfer(
        target: BulkTarget,
        slot: Int,
        data: ByteArray,
        onProgress: (Float, String) -> Unit,
    ): Result<BulkStatus> {
        onProgress(1f, "Demo bulk transfer complete")
        return Result.success(
            BulkStatus(
                state = if (target == BulkTarget.OTA_APP) BulkState.READY_TO_REBOOT else BulkState.DONE,
                error = BulkError.NONE,
                progressPct = 100,
                target = target,
                confirmedOffset = data.size.toLong(),
                totalLen = data.size.toLong(),
            ),
        )
    }

    override suspend fun sendRawMidi(bytes: ByteArray): Boolean = bytes.isNotEmpty()

    private var demoScene = 0
    private var demoLooper = org.opengp150.suite.protocol.LooperStatus()

    override suspend fun getActiveScene(): Int = demoScene
    override suspend fun selectScene(sceneIdx: Int): Int {
        demoScene = sceneIdx.coerceIn(0, 3)
        return demoScene
    }
    override suspend fun copyScene(srcIdx: Int, dstIdx: Int): Int = demoScene
    override suspend fun resetScene(sceneIdx: Int): Int = demoScene
    override suspend fun getLooperStatus(): org.opengp150.suite.protocol.LooperStatus = demoLooper
    override suspend fun looperAction(op: Int): org.opengp150.suite.protocol.LooperStatus {
        val next = when (op) {
            0 -> when (demoLooper.state) {
                org.opengp150.suite.protocol.LooperState.EMPTY -> demoLooper.copy(state = org.opengp150.suite.protocol.LooperState.RECORDING, lenMs = 4000L)
                org.opengp150.suite.protocol.LooperState.RECORDING -> demoLooper.copy(state = org.opengp150.suite.protocol.LooperState.PLAYING, lenMs = 4000L)
                org.opengp150.suite.protocol.LooperState.PLAYING -> demoLooper.copy(state = org.opengp150.suite.protocol.LooperState.OVERDUBBING, undoAvail = true)
                org.opengp150.suite.protocol.LooperState.OVERDUBBING -> demoLooper.copy(state = org.opengp150.suite.protocol.LooperState.PLAYING)
                org.opengp150.suite.protocol.LooperState.STOPPED -> demoLooper.copy(state = org.opengp150.suite.protocol.LooperState.PLAYING)
            }
            1 -> if (demoLooper.lenMs > 0L) demoLooper.copy(state = org.opengp150.suite.protocol.LooperState.STOPPED) else demoLooper
            2 -> demoLooper.copy(undoAvail = false)
            3 -> org.opengp150.suite.protocol.LooperStatus(postFx = demoLooper.postFx, levelPct = demoLooper.levelPct, feedbackPct = demoLooper.feedbackPct)
            else -> demoLooper
        }
        demoLooper = next
        return demoLooper
    }
    override suspend fun setLooperConfig(levelPct: Int, feedbackPct: Int, postFx: Boolean): org.opengp150.suite.protocol.LooperStatus {
        demoLooper = demoLooper.copy(
            levelPct = levelPct.coerceIn(0, 100),
            feedbackPct = feedbackPct.coerceIn(0, 100),
            postFx = postFx,
        )
        return demoLooper
    }

    override fun close() {}
}
