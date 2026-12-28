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

data class UserFxSlot(
    val slot: Int,
    val occupied: Boolean = false,
    val category: Int = 13,
    val paramCount: Int = 0,
    val flags: Long = 0L,
    val codeLen: Long = 0L,
    val stateBytes: Long = 0L,
    val name: String = "",
    val author: String = "",
) {
    val categoryLabel: String get() = BlockCatalog.userFxCatShortName(category)
    val isStereo: Boolean get() = (flags and BlockCatalog.OGFX_FLAG_STEREO) != 0L
    val isFaulted: Boolean get() = (flags and BlockCatalog.OGFX_STATUS_FLAG_FAULTED) != 0L

    companion object {
        const val WIRE_LEN = 56

        fun empty(slot: Int): UserFxSlot = UserFxSlot(slot = slot)

        fun decode(bytes: ByteArray, offset: Int = 0): UserFxSlot? {
            if (bytes.size - offset < WIRE_LEN) return null
            fun u32le(p: Int): Long =
                (bytes[p].toLong() and 0xFFL) or
                    ((bytes[p + 1].toLong() and 0xFFL) shl 8) or
                    ((bytes[p + 2].toLong() and 0xFFL) shl 16) or
                    ((bytes[p + 3].toLong() and 0xFFL) shl 24)
            val name = String(bytes, offset + 16, 24, Charsets.UTF_8).substringBefore('\u0000').trim()
            val author = String(bytes, offset + 40, 16, Charsets.UTF_8).substringBefore('\u0000').trim()
            return UserFxSlot(
                slot = bytes[offset].toInt() and 0xFF,
                occupied = bytes[offset + 1].toInt() != 0,
                category = BlockCatalog.userFxCatNormalize(bytes[offset + 2].toInt() and 0xFF),
                paramCount = (bytes[offset + 3].toInt() and 0xFF).coerceIn(0, 8),
                flags = u32le(offset + 4),
                codeLen = u32le(offset + 8),
                stateBytes = u32le(offset + 12),
                name = name,
                author = author,
            )
        }

        /** Updates category byte (offset 6) inside an `.ogfx` package and recomputes IEEE CRC-32 header checksum (offset 36..40). */
        fun reclassifyOgfxBytes(pkg: ByteArray, newCat: Int): ByteArray? {
            if (pkg.size < 256) return null
            if (pkg[0] != 'O'.code.toByte() || pkg[1] != 'G'.code.toByte() ||
                pkg[2] != 'F'.code.toByte() || pkg[3] != 'X'.code.toByte()
            ) {
                return null
            }
            val copy = pkg.copyOf()
            copy[6] = BlockCatalog.userFxCatNormalize(newCat).toByte()
            copy[36] = 0; copy[37] = 0; copy[38] = 0; copy[39] = 0
            val crc = org.opengp150.suite.protocol.crc32Ieee(copy.copyOfRange(0, 256))
            org.opengp150.suite.protocol.putLeU32(copy, 36, crc)
            return copy
        }
    }
}

interface Gp150Transport {
    val kind: TransportKind
    val label: String
    val isConnected: Boolean
    val isBootloaderMode: Boolean get() = false
    var onHardwarePresetChanged: ((Int) -> Unit)?
    var onSceneSync: ((org.opengp150.suite.protocol.SceneSyncEvent) -> Unit)? get() = null; set(_) {}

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
    suspend fun getSceneSync(): org.opengp150.suite.protocol.SceneSyncEvent? = null
    suspend fun selectScene(sceneIdx: Int): Int?
    suspend fun copyScene(srcIdx: Int, dstIdx: Int): Int?
    suspend fun resetScene(sceneIdx: Int): Int?
    suspend fun getLooperStatus(): LooperStatus?
    suspend fun looperAction(op: Int): LooperStatus?
    suspend fun setLooperConfig(levelPct: Int, feedbackPct: Int, postFx: Boolean): LooperStatus?
    suspend fun getMidiDiag(): MidiDiagSnapshot?
    suspend fun getCustomInfo(): CustomFwInfoSnapshot?
    suspend fun getTelemetry(grSlot: Int? = null): TelemetrySnapshot?
    suspend fun getExtDiag(): org.opengp150.suite.protocol.ExtDiagSnapshot? = null
    suspend fun getCustomLcdLayout(screenId: Int = 0): org.opengp150.suite.protocol.CustomLcdLayout? = null
    suspend fun setCustomLcdLayout(layout: org.opengp150.suite.protocol.CustomLcdLayout): org.opengp150.suite.protocol.CustomLcdLayout? = null
    suspend fun resetCustomLcdLayout(templateIdx: Int, screenId: Int = 0): org.opengp150.suite.protocol.CustomLcdLayout? = null
    suspend fun getWhitebox(): org.opengp150.suite.protocol.WhiteboxSpec? = null
    suspend fun setWhitebox(spec: org.opengp150.suite.protocol.WhiteboxSpec): org.opengp150.suite.protocol.WhiteboxSpec? = null
    suspend fun getNamDiag(): org.opengp150.suite.protocol.NamDiagSnapshot? = null
    suspend fun readPresetNamesBatch(startSlot: Int, count: Int = 16): List<Pair<Int, String>>
    suspend fun getLibrarySlots(isNam: Boolean): List<Pair<Int, String>>
    suspend fun listUserFx(): List<UserFxSlot> = List(BlockCatalog.USER_FX_SLOTS) { UserFxSlot.empty(it) }
    suspend fun uploadUserFx(
        slot: Int,
        ogfxBytes: ByteArray,
        onProgress: (Float, String) -> Unit = { _, _ -> },
    ): Result<BulkStatus> = bulkTransfer(BulkTarget.USER_FX, slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1), ogfxBytes, onProgress)
    suspend fun classifyUserFx(slot: Int, newCat: Int): UserFxSlot? = null
    suspend fun assignUserFx(slot: Int, chainSlot0Based: Int): UserFxSlot? = null
    suspend fun deleteUserFx(slot: Int): UserFxSlot? = null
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
    override var onSceneSync: ((org.opengp150.suite.protocol.SceneSyncEvent) -> Unit)? = null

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
    private val userFxBank = MutableList(BlockCatalog.USER_FX_SLOTS) { UserFxSlot.empty(it) }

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

    override suspend fun getExtDiag(): org.opengp150.suite.protocol.ExtDiagSnapshot =
        org.opengp150.suite.protocol.ExtDiagSnapshot(rawAdcPeak = 0.22f)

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

    override suspend fun listUserFx(): List<UserFxSlot> = userFxBank.toList()

    override suspend fun uploadUserFx(
        slot: Int,
        ogfxBytes: ByteArray,
        onProgress: (Float, String) -> Unit,
    ): Result<BulkStatus> {
        val s = slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1)
        if (ogfxBytes.size < 256 || ogfxBytes[0] != 'O'.code.toByte() || ogfxBytes[1] != 'G'.code.toByte()) {
            return Result.failure(IllegalArgumentException("Invalid .ogfx package"))
        }
        val cat = BlockCatalog.userFxCatNormalize(ogfxBytes[6].toInt() and 0xFF)
        val pcnt = (ogfxBytes[7].toInt() and 0xFF).coerceIn(0, 8)
        val name = String(ogfxBytes, 40, 24, Charsets.UTF_8).substringBefore('\u0000').trim().ifEmpty { "Custom FX #${s + 1}" }
        val author = String(ogfxBytes, 64, 16, Charsets.UTF_8).substringBefore('\u0000').trim()
        userFxBank[s] = UserFxSlot(slot = s, occupied = true, category = cat, paramCount = pcnt, name = name, author = author)
        return bulkTransfer(BulkTarget.USER_FX, s, ogfxBytes, onProgress)
    }

    override suspend fun classifyUserFx(slot: Int, newCat: Int): UserFxSlot? {
        val s = slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1)
        val cur = userFxBank[s]
        if (!cur.occupied) return null
        val upd = cur.copy(category = BlockCatalog.userFxCatNormalize(newCat))
        userFxBank[s] = upd
        return upd
    }

    override suspend fun assignUserFx(slot: Int, chainSlot0Based: Int): UserFxSlot? {
        val s = slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1)
        val cur = userFxBank[s]
        if (!cur.occupied) return null
        val ch = chainSlot0Based.coerceIn(0, 11)
        modules[ch] = modules[ch].copy(enabled = true, effectId = BlockCatalog.userFxEffectId(cur.category, s))
        return cur
    }

    override suspend fun deleteUserFx(slot: Int): UserFxSlot? {
        val s = slot.coerceIn(0, BlockCatalog.USER_FX_SLOTS - 1)
        userFxBank[s] = UserFxSlot.empty(s)
        return userFxBank[s]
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
    private var demoCustomLcdScreens = MutableList(3) { sid ->
        org.opengp150.suite.protocol.CustomLcdLayout.factoryTemplate(if (sid == 0) 0 else if (sid == 1) 2 else 4, sid)
    }
    private var demoWhitebox = org.opengp150.suite.protocol.WhiteboxSpec()

    override suspend fun getWhitebox(): org.opengp150.suite.protocol.WhiteboxSpec = demoWhitebox
    override suspend fun setWhitebox(spec: org.opengp150.suite.protocol.WhiteboxSpec): org.opengp150.suite.protocol.WhiteboxSpec {
        demoWhitebox = spec.clamped()
        return demoWhitebox
    }
    override suspend fun getNamDiag(): org.opengp150.suite.protocol.NamDiagSnapshot =
        org.opengp150.suite.protocol.NamDiagSnapshot(cpuMhz = 600, wbCycles = 28300L, dieTempC = 48)

    override suspend fun getCustomLcdLayout(screenId: Int): org.opengp150.suite.protocol.CustomLcdLayout =
        demoCustomLcdScreens[screenId.coerceIn(0, 2)]
    override suspend fun setCustomLcdLayout(layout: org.opengp150.suite.protocol.CustomLcdLayout): org.opengp150.suite.protocol.CustomLcdLayout {
        val sid = layout.screenId.coerceIn(0, 2)
        val stamped = layout.copy(screenId = sid)
        demoCustomLcdScreens[sid] = stamped
        return stamped
    }
    override suspend fun resetCustomLcdLayout(templateIdx: Int, screenId: Int): org.opengp150.suite.protocol.CustomLcdLayout {
        val sid = screenId.coerceIn(0, 2)
        val reset = org.opengp150.suite.protocol.CustomLcdLayout.factoryTemplate(templateIdx, sid)
        demoCustomLcdScreens[sid] = reset
        return reset
    }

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
