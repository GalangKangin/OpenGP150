// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import java.nio.ByteBuffer
import java.nio.ByteOrder

data class GlobalEqBand(
    val freqHz: Int = 1000,
    val gainDb10: Int = 0, // tenths of dB (-120..+120)
    val qX10: Int = 14,    // Q * 10 (3..100)
) {
    companion object {
        fun defaults(): List<GlobalEqBand> = listOf(
            GlobalEqBand(100, 0, 10),
            GlobalEqBand(400, 0, 14),
            GlobalEqBand(1600, 0, 14),
            GlobalEqBand(5000, 0, 10),
        )
    }
}

data class GlobalSettings(
    val inputLevelDb: Int = 0,
    val outputVol: Int = 80,
    val noCabLeft: Boolean = false,
    val noCabRight: Boolean = false,
    val usbAudioVol: Int = 80,
    val usbRecVol: Int = 80,
    val usbMode: Int = 0,
    val btVol: Int = 80,
    val midiChannel: Int = 0,     // 0=Omni, 1..16
    val midiInSource: Int = 3,    // 0=TRS, 1=USB, 2=BLE, 3=All
    val midiCcProfile: Int = 0,   // 0=Factory CC Map, 1=Custom
    val eqEnabled: Boolean = false,
    val eqPost: Boolean = true,
    val eqLowCutHz: Int = 0,      // 0=Off, else 20..500 Hz
    val eqHighCutHz: Int = 0,     // 0=Off, else 2000..20000 Hz
    val eqBandTypes: Int = 0,     // bit0: B1 (0=LowShelf,1=Peak); bit1: B4 (0=HighShelf,1=Peak)
    val eqBands: List<GlobalEqBand> = GlobalEqBand.defaults(),
    val hpMode: Int = 0,          // 0=TRS, 1=TRRS
    val mainOutMode: Int = 0,     // 0=Stereo, 1=Mono Sum (L+R), 2=Left Only
    val usbCharge: Int = 0,       // 0=Charge, 1=NoPower, 2=Reverse
    val expCalMin: Int = 32,
    val expCalMax: Int = 4060,
    val expTarget: Int = 0,
    val cpuMode: Int = 0,         // 0=Auto
    val lcdBrightness: Int = 75,
    val expSource: Int = 0,
    val extJackMode: Int = 0,     // 0=DualFS, 1=ExtEXP, 2=TRSMidi
    val exp2Target: Int = 0,
    val exp2CalMin: Int = 32,
    val exp2CalMax: Int = 4060,
    val expCurve: Int = 0,
    val expInvert: Boolean = false,
    val expAutoEngage: Int = 0,
    val exp2AutoEngage: Int = 5,
    val footswitchMode: Int = 0,  // 0=Patch, 1=Stomp
    val midiTxFeedback: Boolean = true,
    val midiClockSync: Boolean = true,
    val autoSavePreset: Boolean = false,
    val fineParamStep: Boolean = false,
    val globalCcVol: Int = 0xFF,
    val globalCcGain: Int = 0xFF,
    val globalCcStompMode: Int = 0xFF,
) {
    fun encode(): ByteArray {
        val out = ByteArray(WIRE_LEN)
        out[0] = inputLevelDb.coerceIn(-20, 20).toByte()
        out[1] = outputVol.coerceIn(0, 100).toByte()
        out[2] = if (noCabLeft) 1 else 0
        out[3] = if (noCabRight) 1 else 0
        out[4] = usbAudioVol.coerceIn(0, 100).toByte()
        out[5] = usbRecVol.coerceIn(0, 100).toByte()
        out[6] = usbMode.coerceIn(0, USB_MODE_FX_LOOP).toByte()
        out[7] = btVol.coerceIn(0, 100).toByte()
        out[8] = midiChannel.coerceIn(0, 16).toByte()
        out[9] = midiInSource.coerceIn(0, 3).toByte()
        out[10] = if (eqEnabled) 1 else 0
        out[11] = if (eqPost) 1 else 0
        out[12] = mainOutMode.coerceIn(0, 2).toByte()
        out[13] = midiCcProfile.coerceIn(0, 1).toByte()
        out[14] = 0
        out[15] = hpMode.coerceIn(0, 1).toByte()
        out[16] = (expCalMin and 0xFF).toByte()
        out[17] = ((expCalMin ushr 8) and 0xFF).toByte()
        out[18] = (expCalMax and 0xFF).toByte()
        out[19] = ((expCalMax ushr 8) and 0xFF).toByte()
        out[20] = usbCharge.coerceIn(0, 2).toByte()
        out[21] = expTarget.coerceIn(0, 7).toByte()
        out[22] = cpuMode.coerceIn(0, 5).toByte()
        out[23] = lcdBrightness.coerceIn(10, 100).toByte()
        out[24] = expSource.coerceIn(0, 2).toByte()
        out[25] = extJackMode.coerceIn(0, 2).toByte()
        out[26] = exp2Target.coerceIn(0, 7).toByte()
        val e2Min = exp2CalMin.coerceIn(0, 4095)
        val e2Max = exp2CalMax.coerceIn(0, 4095)
        out[27] = (e2Min and 0xFF).toByte()
        out[28] = ((e2Min ushr 8) and 0xFF).toByte()
        out[29] = (e2Max and 0xFF).toByte()
        out[30] = ((e2Max ushr 8) and 0xFF).toByte()
        out[31] = expCurve.coerceIn(0, 3).toByte()
        out[32] = if (expInvert) 1 else 0
        out[33] = expAutoEngage.coerceIn(0, 100).toByte()
        out[34] = footswitchMode.coerceIn(0, 3).toByte()
        out[35] = if (midiTxFeedback) 1 else 0
        out[36] = if (midiClockSync) 1 else 0
        out[37] = (if (globalCcVol == 0xFF) 0xFF else globalCcVol and 0x7F).toByte()
        out[38] = (if (globalCcGain == 0xFF) 0xFF else globalCcGain and 0x7F).toByte()
        out[39] = (if (globalCcStompMode == 0xFF) 0xFF else globalCcStompMode and 0x7F).toByte()
        val lcut = if (eqLowCutHz == 0) 0 else eqLowCutHz.coerceIn(20, 500)
        val hcut = if (eqHighCutHz == 0) 0 else eqHighCutHz.coerceIn(2000, 20000)
        out[40] = (lcut and 0xFF).toByte()
        out[41] = ((lcut ushr 8) and 0xFF).toByte()
        out[42] = (hcut and 0xFF).toByte()
        out[43] = ((hcut ushr 8) and 0xFF).toByte()
        out[44] = (eqBandTypes and 0x03).toByte()
        val defBands = GlobalEqBand.defaults()
        for (i in 0 until 4) {
            val b = eqBands.getOrElse(i) { defBands[i] }
            val base = 45 + i * 4
            val f = b.freqHz.coerceIn(20, 20000)
            val g = b.gainDb10.coerceIn(-120, 120)
            val q = b.qX10.coerceIn(3, 100)
            out[base] = (f and 0xFF).toByte()
            out[base + 1] = ((f ushr 8) and 0xFF).toByte()
            out[base + 2] = g.toByte()
            out[base + 3] = q.toByte()
        }
        out[61] = if (autoSavePreset) 1 else 0
        out[62] = if (fineParamStep) 1 else 0
        out[63] = if (exp2AutoEngage <= 0) 0xFF.toByte() else exp2AutoEngage.coerceIn(1, 100).toByte()
        return out
    }

    companion object {
        const val WIRE_LEN = 64
        const val USB_MODE_FX_LOOP = 3

        fun decode(bytes: ByteArray): GlobalSettings? {
            if (bytes.size < 21) return null
            val rawBrt = if (bytes.size > 23) bytes[23].toInt() and 0xFF else 0
            val brt = if (rawBrt == 0) 75 else rawBrt.coerceIn(10, 100)
            val rawE2Min = if (bytes.size >= 29) leU16(bytes, 27) else 0
            val rawE2Max = if (bytes.size >= 31) leU16(bytes, 29) else 0
            val (e2Min, e2Max) = if (rawE2Min == 0 && rawE2Max == 0) 32 to 4060 else {
                rawE2Min.coerceIn(0, 4095) to rawE2Max.coerceIn(0, 4095)
            }
            fun optCc(idx: Int): Int = if (idx >= bytes.size) 0xFF else {
                val v = bytes[idx].toInt() and 0xFF
                if (v == 0xFF) 0xFF else v and 0x7F
            }
            val midiSrc = if (bytes.size < 35) 3 else (bytes[9].toInt() and 0xFF).coerceIn(0, 3)
            val lcut: Int
            val hcut: Int
            val btypes: Int
            val bands: List<GlobalEqBand>
            if (bytes.size >= 61) {
                val rL = leU16(bytes, 40)
                val rH = leU16(bytes, 42)
                lcut = if (rL == 0) 0 else rL.coerceIn(20, 500)
                hcut = if (rH == 0) 0 else rH.coerceIn(2000, 20000)
                btypes = bytes[44].toInt() and 0x03
                bands = (0 until 4).map { i ->
                    val base = 45 + i * 4
                    GlobalEqBand(
                        freqHz = leU16(bytes, base).coerceIn(20, 20000),
                        gainDb10 = bytes[base + 2].toInt().coerceIn(-120, 120),
                        qX10 = (bytes[base + 3].toInt() and 0xFF).coerceIn(3, 100),
                    )
                }
            } else {
                val low = bytes[12].toInt().coerceIn(-12, 12) * 10
                val mid = bytes[13].toInt().coerceIn(-12, 12) * 10
                val high = bytes[14].toInt().coerceIn(-12, 12) * 10
                val def = GlobalEqBand.defaults().toMutableList()
                def[0] = GlobalEqBand(250, low, 10)
                def[2] = GlobalEqBand(1100, mid, 14)
                def[3] = GlobalEqBand(2200, high, 10)
                lcut = 0
                hcut = 0
                btypes = 0
                bands = def
            }
            return GlobalSettings(
                inputLevelDb = bytes[0].toInt().coerceIn(-20, 20),
                outputVol = (bytes[1].toInt() and 0xFF).coerceIn(0, 100),
                noCabLeft = bytes[2].toInt() != 0,
                noCabRight = bytes[3].toInt() != 0,
                usbAudioVol = (bytes[4].toInt() and 0xFF).coerceIn(0, 100),
                usbRecVol = (bytes[5].toInt() and 0xFF).coerceIn(0, 100),
                usbMode = (bytes[6].toInt() and 0xFF).coerceIn(0, USB_MODE_FX_LOOP),
                btVol = (bytes[7].toInt() and 0xFF).coerceIn(0, 100),
                midiChannel = (bytes[8].toInt() and 0xFF).coerceIn(0, 16),
                midiInSource = midiSrc,
                midiCcProfile = if (bytes.size >= 61) (bytes[13].toInt() and 0xFF).coerceIn(0, 1) else 0,
                eqEnabled = bytes[10].toInt() != 0,
                eqPost = bytes[11].toInt() != 0,
                eqLowCutHz = lcut,
                eqHighCutHz = hcut,
                eqBandTypes = btypes,
                eqBands = bands,
                hpMode = if (bytes[15].toInt() != 0) 1 else 0,
                mainOutMode = if (bytes.size >= 61) (bytes[12].toInt() and 0xFF).coerceIn(0, 2) else 0,
                usbCharge = (bytes[20].toInt() and 0xFF).coerceIn(0, 2),
                expCalMin = leU16(bytes, 16),
                expCalMax = leU16(bytes, 18),
                expTarget = if (bytes.size > 21) (bytes[21].toInt() and 0xFF).coerceIn(0, 7) else 0,
                cpuMode = if (bytes.size > 22) (bytes[22].toInt() and 0xFF).coerceIn(0, 5) else 0,
                lcdBrightness = brt,
                expSource = if (bytes.size > 24) (bytes[24].toInt() and 0xFF).coerceIn(0, 2) else 0,
                extJackMode = if (bytes.size > 25) (bytes[25].toInt() and 0xFF).coerceIn(0, 2) else 0,
                exp2Target = if (bytes.size > 26) (bytes[26].toInt() and 0xFF).coerceIn(0, 7) else 0,
                exp2CalMin = e2Min,
                exp2CalMax = e2Max,
                expCurve = if (bytes.size > 31) (bytes[31].toInt() and 0xFF).coerceIn(0, 3) else 0,
                expInvert = bytes.size > 32 && bytes[32].toInt() != 0,
                expAutoEngage = if (bytes.size > 33) (bytes[33].toInt() and 0xFF).coerceIn(0, 100) else 0,
                exp2AutoEngage = if (bytes.size <= 63) {
                    5
                } else {
                    when (val v = bytes[63].toInt() and 0xFF) {
                        0 -> 5
                        0xFF -> 0
                        else -> v.coerceIn(0, 100)
                    }
                },
                footswitchMode = if (bytes.size > 34) (bytes[34].toInt() and 0xFF).coerceIn(0, 3) else 0,
                midiTxFeedback = bytes.size <= 35 || bytes[35].toInt() != 0,
                midiClockSync = bytes.size <= 36 || bytes[36].toInt() != 0,
                autoSavePreset = bytes.size > 61 && bytes[61].toInt() != 0,
                fineParamStep = bytes.size > 62 && bytes[62].toInt() != 0,
                globalCcVol = optCc(37),
                globalCcGain = optCc(38),
                globalCcStompMode = optCc(39),
            )
        }
    }
}

data class StompTarget(
    val kind: Int = 0,
    val slot: Int = 0,
    val param: Int = 0,
    val invert: Boolean = false,
) {
    fun encodeTo(out: ByteArray, off: Int) {
        out[off] = kind.coerceIn(0, 17).toByte()
        out[off + 1] = slot.coerceIn(0, 11).toByte()
        out[off + 2] = param.coerceIn(0, 17).toByte()
        out[off + 3] = if (invert) 1 else 0
    }

    companion object {
        const val WIRE_LEN = 4
        fun decode(bytes: ByteArray, off: Int): StompTarget = StompTarget(
            kind = (bytes[off].toInt() and 0xFF).coerceIn(0, 17),
            slot = (bytes[off + 1].toInt() and 0xFF).coerceIn(0, 11),
            param = (bytes[off + 2].toInt() and 0xFF).coerceIn(0, 17),
            invert = bytes[off + 3].toInt() != 0,
        )
    }
}

data class StompAssign(
    val enabled: Boolean = false,
    val triggerKind: Int = 1, // 0=HW FS, 1=MIDI CC, 2=MIDI Note
    val midiCh: Int = 0,
    val triggerNum: Int = 20,
    val behavior: Int = 0,    // 0=Toggle on Press, 1=Momentary, 2=Follow CC Threshold
    val ledColor: Int = 0,    // 0=AutoCat, 1=Red, 2=Green, 3=Amber, 4=Blue, 5=Magenta, 6=Cyan
    val blockMask: Int = 0,   // Multi-block toggle bitmask (bits 0..11)
    val targets: List<StompTarget> = listOf(StompTarget(), StompTarget(), StompTarget()),
) {
    fun encode(): ByteArray {
        val out = ByteArray(WIRE_LEN)
        out[0] = if (enabled) 1 else 0
        out[1] = triggerKind.coerceIn(0, 2).toByte()
        out[2] = midiCh.coerceIn(0, 16).toByte()
        out[3] = (triggerNum and 0x7F).toByte()
        out[4] = behavior.coerceIn(0, 2).toByte()
        out[5] = ledColor.coerceIn(0, 6).toByte()
        val masked = blockMask and 0x0FFF
        out[6] = (masked and 0xFF).toByte()
        out[7] = ((masked ushr 8) and 0x0F).toByte()
        for (i in 0 until 3) {
            (targets.getOrNull(i) ?: StompTarget()).encodeTo(out, 8 + i * StompTarget.WIRE_LEN)
        }
        return out
    }

    companion object {
        const val WIRE_LEN = 20
        fun decode(bytes: ByteArray, off: Int = 0): StompAssign? {
            if (off + WIRE_LEN > bytes.size) return null
            val t = List(3) { StompTarget.decode(bytes, off + 8 + it * StompTarget.WIRE_LEN) }
            val mask = leU16(bytes, off + 6) and 0x0FFF
            return StompAssign(
                enabled = bytes[off].toInt() != 0,
                triggerKind = (bytes[off + 1].toInt() and 0xFF).coerceIn(0, 2),
                midiCh = (bytes[off + 2].toInt() and 0xFF).coerceIn(0, 16),
                triggerNum = bytes[off + 3].toInt() and 0x7F,
                behavior = (bytes[off + 4].toInt() and 0xFF).coerceIn(0, 2),
                ledColor = (bytes[off + 5].toInt() and 0xFF).coerceIn(0, 6),
                blockMask = mask,
                targets = t,
            )
        }
    }
}

data class MidiCcParamMap(
    val enabled: Boolean = false,
    val ccNum: Int = 16,
    val ccLsb: Int = 0xFF,
    val midiCh: Int = 0,
    val blockSlot: Int = 0, // 0..11, 0xFE=Global Vol, 0xFF=Input Gain
    val paramIdx: Int = 0,
    val minPct: Int = 0,
    val maxPct: Int = 100,
    val curve: Int = 0,     // 0=Linear, 1=Log, 2=Exp
    val invert: Boolean = false,
    val mode: Int = 0,      // 0=Absolute, 1=Rel2sComp, 2=RelOffset64
) {
    fun encode(): ByteArray = byteArrayOf(
        if (enabled) 1 else 0,
        (ccNum and 0x7F).toByte(),
        (if (ccLsb == 0xFF) 0xFF else ccLsb and 0x7F).toByte(),
        midiCh.coerceIn(0, 16).toByte(),
        (if (blockSlot >= SLOT_GLOBAL_PARAM) blockSlot else blockSlot.coerceIn(0, 11)).toByte(),
        paramIdx.coerceIn(0, 17).toByte(),
        minPct.coerceIn(0, 100).toByte(),
        maxPct.coerceIn(0, 100).toByte(),
        curve.coerceIn(0, 2).toByte(),
        if (invert) 1 else 0,
        mode.coerceIn(0, 2).toByte(),
        0,
    )

    companion object {
        const val WIRE_LEN = 12
        const val SLOT_GLOBAL_PARAM = 0xFB
        const val SLOT_LOOPER_LEVEL = 0xFC
        const val SLOT_SCENE_SELECT = 0xFD
        const val SLOT_GLOBAL_VOL = 0xFE
        const val SLOT_GLOBAL_INPUT = 0xFF

        fun decode(bytes: ByteArray, off: Int = 0): MidiCcParamMap? {
            if (off + WIRE_LEN > bytes.size) return null
            val rawLsb = bytes[off + 2].toInt() and 0xFF
            val rawSlot = bytes[off + 4].toInt() and 0xFF
            return MidiCcParamMap(
                enabled = bytes[off].toInt() != 0,
                ccNum = bytes[off + 1].toInt() and 0x7F,
                ccLsb = if (rawLsb == 0xFF) 0xFF else rawLsb and 0x7F,
                midiCh = (bytes[off + 3].toInt() and 0xFF).coerceIn(0, 16),
                blockSlot = if (rawSlot >= SLOT_GLOBAL_PARAM) rawSlot else rawSlot.coerceIn(0, 11),
                paramIdx = (bytes[off + 5].toInt() and 0xFF).coerceIn(0, 17),
                minPct = (bytes[off + 6].toInt() and 0xFF).coerceIn(0, 100),
                maxPct = (bytes[off + 7].toInt() and 0xFF).coerceIn(0, 100),
                curve = (bytes[off + 8].toInt() and 0xFF).coerceIn(0, 2),
                invert = bytes[off + 9].toInt() != 0,
                mode = (bytes[off + 10].toInt() and 0xFF).coerceIn(0, 2),
            )
        }
    }
}

sealed class MidiLearnState {
    data object Idle : MidiLearnState()
    data class ArmedStomp(val slot: Int) : MidiLearnState()
    data class ArmedParam(val mapIdx: Int, val blockSlot: Int, val paramIdx: Int) : MidiLearnState()
    data class Captured(
        val mode: Int,
        val slotOrMap: Int,
        val blockSlot: Int,
        val paramIdx: Int,
        val transport: Int,
        val ch: Int,
        val num: Int,
        val isNote: Boolean,
    ) : MidiLearnState()

    companion object {
        const val WIRE_LEN = 8
        fun decode(bytes: ByteArray, off: Int = 0): MidiLearnState? {
            if (off + WIRE_LEN > bytes.size) return null
            return when (bytes[off].toInt() and 0xFF) {
                1 -> ArmedStomp(bytes[off + 1].toInt() and 0xFF)
                2 -> ArmedParam(
                    mapIdx = bytes[off + 1].toInt() and 0xFF,
                    blockSlot = bytes[off + 2].toInt() and 0xFF,
                    paramIdx = bytes[off + 3].toInt() and 0xFF,
                )
                3 -> {
                    val flags = bytes[off + 6].toInt() and 0xFF
                    Captured(
                        mode = (flags ushr 4) and 0x03,
                        slotOrMap = bytes[off + 1].toInt() and 0xFF,
                        blockSlot = bytes[off + 2].toInt() and 0xFF,
                        paramIdx = bytes[off + 3].toInt() and 0xFF,
                        transport = flags and 0x03,
                        ch = (bytes[off + 4].toInt() and 0xFF).coerceIn(1, 16),
                        num = bytes[off + 5].toInt() and 0x7F,
                        isNote = (flags and 0x04) != 0,
                    )
                }
                else -> Idle
            }
        }
    }
}

data class PresetMidiConfig(
    val stomps: List<StompAssign> = defaultStomps(),
    val ccMaps: List<MidiCcParamMap> = List(12) { MidiCcParamMap() },
) {
    fun encode(): ByteArray {
        val out = ByteArray(WIRE_LEN)
        out[0] = 'P'.code.toByte(); out[1] = 'M'.code.toByte(); out[2] = 'D'.code.toByte(); out[3] = '1'.code.toByte()
        var pos = 4
        for (i in 0 until 12) {
            val enc = (stomps.getOrNull(i) ?: StompAssign()).encode()
            System.arraycopy(enc, 0, out, pos, StompAssign.WIRE_LEN)
            pos += StompAssign.WIRE_LEN
        }
        for (i in 0 until 12) {
            val enc = (ccMaps.getOrNull(i) ?: MidiCcParamMap()).encode()
            System.arraycopy(enc, 0, out, pos, MidiCcParamMap.WIRE_LEN)
            pos += MidiCcParamMap.WIRE_LEN
        }
        val crc = Crc.crc16Modbus(out, 0, WIRE_LEN - 2)
        out[WIRE_LEN - 2] = (crc and 0xFF).toByte()
        out[WIRE_LEN - 1] = ((crc ushr 8) and 0xFF).toByte()
        return out
    }

    companion object {
        const val WIRE_LEN = 392
        fun defaultStomps(): List<StompAssign> = List(12) { i ->
            when (i) {
                0 -> StompAssign(enabled = true, triggerKind = 0, triggerNum = 0, targets = listOf(StompTarget(1, 2), StompTarget(), StompTarget()))
                1 -> StompAssign(enabled = true, triggerKind = 0, triggerNum = 1, targets = listOf(StompTarget(1, 9), StompTarget(), StompTarget()))
                else -> StompAssign(enabled = false, triggerKind = 1, triggerNum = 20 + i)
            }
        }

        /** Quick Setup: 4-Switch MIDI (A-D) across TRS, USB, and BLE MIDI. */
        fun fourSwitchTemplate(base: List<StompAssign> = defaultStomps()): List<StompAssign> {
            val out = List(12) { i -> base.getOrNull(i) ?: defaultStomps()[i] }.toMutableList()
            val emptyTargets = listOf(StompTarget(), StompTarget(), StompTarget())
            // SW A -> CC#20 Tuner Toggle
            out[2] = StompAssign(
                enabled = true,
                triggerKind = 1,
                midiCh = 0,
                triggerNum = 20,
                behavior = 0,
                ledColor = 6,
                blockMask = 0,
                targets = listOf(StompTarget(kind = 5, slot = 0, param = 0), StompTarget(), StompTarget()),
            )
            // SW B -> CC#21 Tap Tempo
            out[3] = StompAssign(
                enabled = true,
                triggerKind = 1,
                midiCh = 0,
                triggerNum = 21,
                behavior = 0,
                ledColor = 3,
                blockMask = 0,
                targets = listOf(StompTarget(kind = 4, slot = 0, param = 0), StompTarget(), StompTarget()),
            )
            // SW C -> CC#22 Exclusive AMP (4) <-> NAM (3) A/B Swap
            out[4] = StompAssign(
                enabled = true,
                triggerKind = 1,
                midiCh = 0,
                triggerNum = 22,
                behavior = 0,
                ledColor = 1,
                blockMask = 0,
                targets = listOf(StompTarget(kind = 16, slot = 4, param = 3), StompTarget(), StompTarget()),
            )
            // SW D -> CC#23 Multi-Block Toggle DLY (9) + RVB (10)
            val dlyRvbMask = (1 shl 9) or (1 shl 10)
            out[5] = StompAssign(
                enabled = true,
                triggerKind = 1,
                midiCh = 0,
                triggerNum = 23,
                behavior = 0,
                ledColor = 4,
                blockMask = dlyRvbMask,
                targets = listOf(StompTarget(kind = 15, slot = 9, param = 0)) + emptyTargets.drop(1),
            )
            return out
        }

        fun decode(bytes: ByteArray): PresetMidiConfig? {
            if (bytes.size < WIRE_LEN) return null
            if (bytes[0] != 'P'.code.toByte() || bytes[1] != 'M'.code.toByte() || bytes[2] != 'D'.code.toByte() || bytes[3] != '1'.code.toByte()) {
                return null
            }
            val expected = leU16(bytes, WIRE_LEN - 2)
            if (Crc.crc16Modbus(bytes, 0, WIRE_LEN - 2) != expected) return null
            val stomps = List(12) { i -> StompAssign.decode(bytes, 4 + i * StompAssign.WIRE_LEN) ?: return null }
            val maps = List(12) { i -> MidiCcParamMap.decode(bytes, 244 + i * MidiCcParamMap.WIRE_LEN) ?: return null }
            return PresetMidiConfig(stomps, maps)
        }
    }
}

data class MidiDiagSnapshot(
    val usbMidiRx: Long = 0,
    val bleMidiRx: Long = 0,
    val trsMidiRx: Long = 0,
    val usbMidiTx: Long = 0,
    val lastTransport: Int = 0xFF,
    val lastStatus: Int = 0,
    val lastD1: Int = 0,
    val lastD2: Int = 0,
    val midiCh: Int = 0,
    val midiInSource: Int = 3,
    val jackMode: Int = 0,
    val footswitchMode: Int = 0,
    val stompActiveMask: Int = 0,
    val clockBpm: Int = 0,
    val clockLocked: Boolean = false,
    val bankMsb: Int = 0,
    val learn: MidiLearnState = MidiLearnState.Idle,
) {
    companion object {
        const val WIRE_LEN = 36
        fun decode(bytes: ByteArray): MidiDiagSnapshot? {
            if (bytes.size < WIRE_LEN) return null
            return MidiDiagSnapshot(
                usbMidiRx = leU32(bytes, 0),
                bleMidiRx = leU32(bytes, 4),
                trsMidiRx = leU32(bytes, 8),
                usbMidiTx = leU32(bytes, 12),
                lastTransport = bytes[16].toInt() and 0xFF,
                lastStatus = bytes[17].toInt() and 0xFF,
                lastD1 = bytes[18].toInt() and 0xFF,
                lastD2 = bytes[19].toInt() and 0xFF,
                midiCh = bytes[20].toInt() and 0xFF,
                midiInSource = bytes[21].toInt() and 0xFF,
                jackMode = bytes[22].toInt() and 0xFF,
                footswitchMode = bytes[23].toInt() and 0xFF,
                stompActiveMask = leU16(bytes, 24),
                clockBpm = leU16(bytes, 26),
                clockLocked = bytes[28].toInt() != 0,
                bankMsb = bytes[29].toInt() and 0xFF,
                learn = MidiLearnState.decode(bytes, 30)?.let {
                    if (bytes.size >= 38) it else MidiLearnState.Idle
                } ?: MidiLearnState.decode(bytes.copyOfRange(28, 36)) ?: MidiLearnState.Idle,
            )
        }
    }
}

data class TunerState(
    val enabled: Boolean = false,
    val mode: Int = 0,
    val a4Hz: Int = 440,
    val inputSrc: Int = 0,
    val noteIdx: Int = 255,
    val octave: Int = 0,
    val cents: Int = 0,
    val freqHz: Float = 0f,
) {
    fun encode(): ByteArray {
        val out = ByteArray(12)
        out[0] = if (enabled) 1 else 0
        out[1] = mode.coerceIn(0, 2).toByte()
        val hz = a4Hz.coerceIn(435, 445)
        out[2] = (hz and 0xFF).toByte()
        out[3] = ((hz ushr 8) and 0xFF).toByte()
        out[4] = inputSrc.coerceIn(0, 1).toByte()
        return out
    }

    companion object {
        fun decode(bytes: ByteArray): TunerState? = if (bytes.size < 12) null else TunerState(
            enabled = bytes[0].toInt() != 0,
            mode = (bytes[1].toInt() and 0xFF).coerceIn(0, 2),
            a4Hz = leU16(bytes, 2).coerceIn(435, 445),
            inputSrc = (bytes[4].toInt() and 0xFF).coerceIn(0, 1),
            noteIdx = bytes[5].toInt() and 0xFF,
            octave = bytes[6].toInt(),
            cents = bytes[7].toInt().coerceIn(-50, 50),
            freqHz = leF32(bytes, 8),
        )
    }
}

data class ModuleSnapshot(
    val slot: Int,
    val enabled: Boolean,
    val effectId: Long,
    val params: FloatArray,
)

data class PresetSnapshot(
    val slot: Int,
    val name: String,
    val order: IntArray,
    val routes: IntArray,
    val modules: List<ModuleSnapshot>,
) {
    companion object {
        fun decode(body: ByteArray): PresetSnapshot? {
            if (body.size != ProtocolConst.PRESET_LEN) return null
            if (leU16(body, 0) != 0x3011 || leU16(body, 8) != 0x3010) return null
            val slot = leU16(body, 4).coerceIn(1, 99)
            val rawName = body.copyOfRange(0x2C, 0x3C)
            val nul = rawName.indexOf(0).let { if (it < 0) 16 else it }
            val name = String(rawName, 0, nul, Charsets.UTF_8).trim().ifEmpty { "P%03d".format(slot) }
            val routes = IntArray(12) { (body[0x6C + it].toInt() and 0xFF).coerceIn(0, 2) }
            val order = IntArray(12) { (body[0x78 + it].toInt() and 0xFF).coerceIn(0, 11) }
            val mods = List(12) { s ->
                val base = 0x84 + s * 0x44
                val en = body[base].toInt() != 0
                val eid = leU32(body, base + 4)
                val p = FloatArray(BlockCatalog.MAX_SLOT_PARAMS) { k ->
                    if (k < 15) leF32(body, base + 8 + k * 4)
                    else leF32(body, 0x3B4 + s * 12 + (k - 15) * 4)
                }
                ModuleSnapshot(s, en, eid, p)
            }
            return PresetSnapshot(slot, name, order, routes, mods)
        }
    }
}

data class CustomFwInfoSnapshot(
    val major: Int,
    val minor: Int,
    val patch: Int,
    val versionStr: String?,
    val sampleRate: Int,
    val blockSamples: Int,
    val banner: String,
    val buildId: Long = 0L,
    val gitHash: String? = null,
    val supportsUsbFxLoop: Boolean = false,
) {
    val displayVersion: String
        get() = versionStr?.takeIf { it.isNotBlank() } ?: "$major.$minor.$patch"

    companion object {
        const val LEGACY_WIRE_LEN = 44
        const val V2_WIRE_LEN = 64
        const val WIRE_LEN = 76
        private const val CAP_USB_FX_LOOP = 1 shl 1

        fun decode(bytes: ByteArray): CustomFwInfoSnapshot? {
            if (bytes.size < LEGACY_WIRE_LEN) return null
            if (bytes[0] != 'O'.code.toByte() ||
                bytes[1] != 'G'.code.toByte() ||
                bytes[2] != 'P'.code.toByte() ||
                bytes[3] != 'F'.code.toByte()
            ) {
                return null
            }
            val major = bytes[4].toInt() and 0xFF
            val minor = bytes[5].toInt() and 0xFF
            val patch = bytes[6].toInt() and 0xFF
            val sr = leU32(bytes, 8).toInt()
            val bs = leU16(bytes, 12)
            val rawBanner = bytes.copyOfRange(14, 30)
            val bannerNul = rawBanner.indexOf(0).let { if (it < 0) rawBanner.size else it }
            val banner = String(rawBanner, 0, bannerNul, Charsets.UTF_8).trim()
            val versionStr = if (bytes.size >= V2_WIRE_LEN) {
                val rawVer = bytes.copyOfRange(44, 64)
                val verNul = rawVer.indexOf(0).let { if (it < 0) rawVer.size else it }
                String(rawVer, 0, verNul, Charsets.UTF_8).trim().ifEmpty { null }
            } else {
                null
            }
            val buildId = if (bytes.size >= WIRE_LEN) leU32(bytes, 64) else 0L
            val gitHash = if (bytes.size >= WIRE_LEN) {
                val rawHash = bytes.copyOfRange(68, 76)
                val hashNul = rawHash.indexOf(0).let { if (it < 0) rawHash.size else it }
                String(rawHash, 0, hashNul, Charsets.UTF_8).trim().ifEmpty { null }
            } else {
                null
            }
            return CustomFwInfoSnapshot(
                major = major,
                minor = minor,
                patch = patch,
                versionStr = versionStr,
                sampleRate = sr,
                blockSamples = bs,
                banner = banner,
                buildId = buildId,
                gitHash = gitHash,
                supportsUsbFxLoop = bytes[7].toInt() and CAP_USB_FX_LOOP != 0,
            )
        }
    }
}

data class TelemetrySnapshot(
    val activeSlot: Int = 1,
    val activeBlocksMask: Int = 0,
    val dspLoadPct: Float = 0f,
    val inputPeak: Float = 0f,
    val outputPeak: Float = 0f,
    val grDb: Float = 0f,
    val presetDirty: Boolean = false,
    val outputClip: Boolean = false,
    val batteryPct: Int = 255,
    val batteryCharging: Boolean = false,
) {
    companion object {
        private fun cleanPeak(v: Float): Float = if (v.isFinite()) v.coerceIn(0f, 4f) else 0f

        fun decode(bytes: ByteArray): TelemetrySnapshot? {
            if (bytes.size < 36) return null
            val flags = bytes[24].toInt() and 0xFF
            val batteryPct = if (bytes.size >= 37) (bytes[36].toInt() and 0xFF) else 255
            val batteryCharging = bytes.size >= 37 && (flags and 0x08) != 0
            val grRaw = if (bytes.size >= 38) (bytes[37].toInt() and 0xFF).coerceAtMost(240) else 0
            return TelemetrySnapshot(
                activeSlot = leU16(bytes, 20).coerceIn(1, 99),
                activeBlocksMask = leU16(bytes, 22),
                dspLoadPct = (bytes[27].toInt() and 0xFF) * 0.5f,
                inputPeak = cleanPeak(leF32(bytes, 28)),
                outputPeak = cleanPeak(leF32(bytes, 32)),
                grDb = -grRaw * 0.125f,
                presetDirty = (flags and 0x10) != 0,
                outputClip = (flags and 0x20) != 0,
                batteryPct = batteryPct,
                batteryCharging = batteryCharging,
            )
        }

        fun decodePresetNamesBatch(body: ByteArray): List<Pair<Int, String>> {
            if (body.size < 4) return emptyList()
            val start = (body[0].toInt() and 0xFF).coerceIn(1, 99)
            val count = (body[1].toInt() and 0xFF).coerceIn(0, 16)
            if (body.size < 4 + count * 16) return emptyList()
            return List(count) { i ->
                val off = 4 + i * 16
                val slice = body.copyOfRange(off, off + 16)
                val nul = slice.indexOf(0).let { if (it < 0) 16 else it }
                val nm = String(slice, 0, nul, Charsets.UTF_8).trim()
                val slotId = start + i
                slotId to nm.ifEmpty { "Preset %03d".format(slotId) }
            }
        }
    }
}

object CmdBuilders {
    fun presetRead(slot: Int?): ByteArray {
        val clamped = slot?.coerceIn(1, 99)
        val lo = clamped?.let { it and 0xFF } ?: 0xFF
        val hi = clamped?.let { (it ushr 8) and 0xFF } ?: 0xFF
        val cur = if (clamped == null) 1 else 0
        return byteArrayOf(0x11, 0x30, 0x02, 0x00, lo.toByte(), hi.toByte(), cur.toByte())
    }

    /** Matches `src/protocol.rs::build_preset_save` (`0x00181020` LE, slot LE, ASCII name[8..24]). */
    fun presetSave(slot: Int, name: String): ByteArray {
        val out = ByteArray(24)
        out[0] = 0x20; out[1] = 0x10; out[2] = 0x18; out[3] = 0x00
        val s = slot.coerceIn(1, 99)
        out[4] = (s and 0xFF).toByte()
        out[5] = ((s ushr 8) and 0xFF).toByte()
        val clean = sanitizeAsciiName(name, s)
        System.arraycopy(clean, 0, out, 8, clean.size)
        return out
    }

    /** Matches `src/protocol.rs::build_preset_rename` (`['!', '0', 0x18, 0x00]`, slot LE, name[6..22]). */
    fun presetRename(slot: Int, name: String): ByteArray {
        val out = ByteArray(24)
        out[0] = '!'.code.toByte(); out[1] = '0'.code.toByte(); out[2] = 0x18; out[3] = 0x00
        val s = slot.coerceIn(1, 99)
        out[4] = (s and 0xFF).toByte()
        out[5] = ((s ushr 8) and 0xFF).toByte()
        val clean = sanitizeAsciiName(name, s)
        System.arraycopy(clean, 0, out, 6, clean.size)
        return out
    }

    private fun sanitizeAsciiName(name: String, slot: Int): ByteArray {
        val filtered = name.trim()
            .filter { it.code in 0x20..0x7E }
            .take(16)
            .ifEmpty { "Preset %03d".format(slot) }
        return filtered.toByteArray(Charsets.US_ASCII)
    }

    fun fxPower(slot: Int, enabled: Boolean): ByteArray = byteArrayOf(
        0x31, 0x30, 0x08, 0x00, slot.toByte(), if (enabled) 1 else 0, 0, 0
    )

    /** Matches `src/protocol.rs::build_fx_select` (`0x000c3032` LE, effectId LE at 4..8, slot at 8). */
    fun fxSelect(slot: Int, effectId: Long): ByteArray = byteArrayOf(
        0x32, 0x30, 0x0C, 0x00,
        (effectId and 0xFF).toByte(),
        ((effectId ushr 8) and 0xFF).toByte(),
        ((effectId ushr 16) and 0xFF).toByte(),
        ((effectId ushr 24) and 0xFF).toByte(),
        slot.coerceIn(0, 11).toByte(),
        0, 0, 0,
    )

    fun fxParam(slot: Int, effectId: Long, paramIdx: Int, value: Float): ByteArray {
        val out = ByteArray(16)
        out[0] = 0x33; out[1] = 0x30; out[2] = 0x10; out[3] = 0x00
        out[4] = ((effectId ushr 24) and 0xFF).toByte()
        out[5] = ((effectId ushr 16) and 0xFF).toByte()
        out[6] = ((effectId ushr 8) and 0xFF).toByte()
        out[7] = (effectId and 0xFF).toByte()
        ByteBuffer.wrap(out, 8, 4).order(ByteOrder.LITTLE_ENDIAN).putFloat(value)
        out[12] = slot.toByte()
        out[13] = paramIdx.toByte()
        return out
    }

    /** Matches `src/protocol.rs::build_chain_order` (`0x00103034` LE, 12 slot permutation at 4..16). */
    fun chainOrder(order: IntArray): ByteArray {
        require(order.size == 12) { "chainOrder expects 12 slots" }
        val seen = BooleanArray(12)
        val out = ByteArray(16)
        out[0] = 0x34; out[1] = 0x30; out[2] = 0x10; out[3] = 0x00
        for (i in 0 until 12) {
            val s = order[i]
            require(s in 0..11 && !seen[s]) { "invalid chain permutation slot $s" }
            seen[s] = true
            out[4 + i] = s.toByte()
        }
        return out
    }
}

enum class LooperState(val code: Int, val tag: String) {
    EMPTY(0, "EMPTY"),
    RECORDING(1, "REC"),
    PLAYING(2, "PLAY"),
    OVERDUBBING(3, "ODUB"),
    STOPPED(4, "STOP");

    companion object {
        fun fromCode(v: Int): LooperState = entries.firstOrNull { it.code == v } ?: EMPTY
    }
}

data class LooperStatus(
    val state: LooperState = LooperState.EMPTY,
    val postFx: Boolean = true,
    val levelPct: Int = 85,
    val feedbackPct: Int = 100,
    val undoAvail: Boolean = false,
    val stereoHw: Boolean = false,
    val clip: Boolean = false,
    val posMs: Long = 0L,
    val lenMs: Long = 0L,
    val maxMs: Long = 180_000L,
) {
    companion object {
        const val WIRE_LEN = 20

        fun decode(bytes: ByteArray): LooperStatus? {
            if (bytes.size < WIRE_LEN) return null
            val bb = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
            return LooperStatus(
                state = LooperState.fromCode(bytes[0].toInt() and 0xFF),
                postFx = bytes[1].toInt() != 0,
                levelPct = (bytes[2].toInt() and 0xFF).coerceIn(0, 100),
                feedbackPct = (bytes[3].toInt() and 0xFF).coerceIn(0, 100),
                undoAvail = bytes[4].toInt() != 0,
                stereoHw = bytes[5].toInt() != 0,
                clip = bytes[6].toInt() != 0,
                posMs = bb.getInt(8).toLong() and 0xFFFF_FFFFL,
                lenMs = bb.getInt(12).toLong() and 0xFFFF_FFFFL,
                maxMs = (bb.getInt(16).toLong() and 0xFFFF_FFFFL).coerceAtLeast(1000L),
            )
        }
    }
}

object PresetScenesWire {
    const val WIRE_LEN = 580

    fun decodeActiveScene(bytes: ByteArray): Int? {
        if (bytes.size < WIRE_LEN) return null
        if (bytes[0] != 'O'.code.toByte() || bytes[1] != 'G'.code.toByte() || bytes[2] != 'S'.code.toByte() || bytes[3] != '1'.code.toByte()) {
            return null
        }
        return (bytes[5].toInt() and 0xFF).coerceIn(0, 3)
    }
}
