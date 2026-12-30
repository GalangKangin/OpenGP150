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
    val exp1BTarget: Int = 1,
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
    val exp1ToeThresh: Int = 60,   // 0=Off, 1..100 heavy toe-press sensitivity
    val exp1ToeCalRaw: Int = 0,
    val irTapsPref: Int = 0,       // 0=512, 1=1024, 2=2048
    val sceneLedColors: List<Int> = listOf(2, 3, 5, 6), // Green, Amber, Magenta, Cyan
    val reampDryMonitor: Boolean = false,
    val presetSpillover: Boolean = false,
    val exp1AutoEngageMode: Int = 0,    // 0=Off, 1=Heel-Off, 2=Toe-Off
    val exp2AutoEngageMode: Int = 0,    // 0=Off, 1=Heel-Off, 2=Toe-Off
    val expDisengageDelay10Ms: Int = 35,// 25..60 (250..600 ms)
    val expAutoDeadzone: Int = 6,       // 2..20 (%)
    val activeSetlistIdx: Int = 0,      // 0..7
    val activeSongIdx: Int = 0,         // 0..31
    val setlistInCycle: Boolean = false,
    val drumPhonesOnly: Boolean = false,
    val looperBarSync: Boolean = false,
    val drumTone: Int = 50,             // 0..100
    val trrsMicEnabled: Boolean = false,
    val trrsMicVol: Int = 80,           // 0..100
    val trrsMicRoute: Int = TRRS_MIC_ROUTE_PHONE_CAM, // 0=Phone/Cam, 1=Monitor Live, 2=USB Ch 3-4 Only
    val startupView: Int = STARTUP_VIEW_SIMPLIFIED, // 0=Original, 1=Simplified (default for new users), 2=Custom
    val fssdQuickKnobs: List<Int> = DEFAULT_FSSD_QUICK_KNOBS,
    val homeQuickKnobs: List<Int> = DEFAULT_HOME_QUICK_KNOBS,
    val fsAbHoldMode: Int = FS_AB_HOLD_DIRECT_LOOPER, // 0=Direct Looper, 1=Cycle Modes
    val enabledFsModes: Int = DEFAULT_ENABLED_FS_MODES, // 5-bit mask: bit0=Preset,1=Stomp,2=Scene,3=Hybrid,4=Setlist
    val hybridLayout: Int = HYBRID_LAYOUT_CLASSIC, // 0=Classic, 1=Preset-First, 2=Scene+Preset
    val adcInputMode: Int = ADC_INPUT_MODE_DUAL_AUTO, // 0=Dual Auto, 1=Left 0dB, 2=Right +20dB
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
        out[21] = ((expTarget.coerceIn(0, 7)) or ((exp1BTarget.coerceIn(0, 7) + 1) shl 4)).toByte()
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
        out[34] = footswitchMode.coerceIn(0, 4).toByte()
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
        out[64] = if (exp1ToeThresh <= 0) 0xFF.toByte() else exp1ToeThresh.coerceIn(1, 100).toByte()
        val calRaw = exp1ToeCalRaw.coerceIn(0, 4095)
        out[65] = (calRaw and 0xFF).toByte()
        out[66] = ((calRaw ushr 8) and 0xFF).toByte()
        out[67] = irTapsPref.coerceIn(0, 2).toByte()
        val sc0 = sceneLedColors.getOrElse(0) { 2 }.coerceIn(0, FS_LED_MAX)
        val sc1 = sceneLedColors.getOrElse(1) { 3 }.coerceIn(0, FS_LED_MAX)
        val sc2 = sceneLedColors.getOrElse(2) { 5 }.coerceIn(0, FS_LED_MAX)
        val sc3 = sceneLedColors.getOrElse(3) { 6 }.coerceIn(0, FS_LED_MAX)
        out[68] = (sc0 or (sc1 shl 4)).toByte()
        out[69] = (sc2 or (sc3 shl 4)).toByte()
        out[70] = ((if (reampDryMonitor) 1 else 0) or
            ((if (presetSpillover) 1 else 0) shl 1) or
            (exp1AutoEngageMode.coerceIn(0, 2) shl 2) or
            (exp2AutoEngageMode.coerceIn(0, 2) shl 4) or
            ((if (drumPhonesOnly) 1 else 0) shl 6) or
            ((if (looperBarSync) 1 else 0) shl 7)).toByte()
        out[71] = expDisengageDelay10Ms.coerceIn(25, 60).toByte()
        out[72] = expAutoDeadzone.coerceIn(2, 20).toByte()
        out[73] = activeSetlistIdx.coerceIn(0, 7).toByte()
        out[74] = activeSongIdx.coerceIn(0, 31).toByte()
        out[75] = if (setlistInCycle) 1 else 0
        out[76] = drumTone.coerceIn(0, 100).toByte()
        out[77] = if (trrsMicEnabled) 1 else 0
        out[78] = (trrsMicVol.coerceIn(0, 100) + 1).toByte()
        out[79] = trrsMicRoute.coerceIn(0, 2).toByte()
        out[80] = startupView.coerceIn(0, STARTUP_VIEW_CUSTOM).toByte()
        for (i in 0 until 3) {
            val f = fssdQuickKnobs.getOrElse(i) { DEFAULT_FSSD_QUICK_KNOBS[i] }.coerceIn(0, QK_DIRECT_MAX)
            val h = homeQuickKnobs.getOrElse(i) { DEFAULT_HOME_QUICK_KNOBS[i] }.coerceIn(0, QK_DIRECT_MAX)
            out[81 + i] = (f + 1).toByte()
            out[84 + i] = (h + 1).toByte()
        }
        out[87] = fsAbHoldMode.coerceIn(0, FS_AB_HOLD_CYCLE_MODES).toByte()
        out[88] = sanitizeEnabledFsModes(enabledFsModes).toByte()
        out[89] = hybridLayout.coerceIn(0, HYBRID_LAYOUT_SCENE_PRESET).toByte()
        out[90] = adcInputMode.coerceIn(0, ADC_INPUT_MODE_RIGHT_20DB).toByte()
        return out
    }

    companion object {
        const val WIRE_LEN = 91
        const val ADC_INPUT_MODE_DUAL_AUTO = 0
        const val ADC_INPUT_MODE_LEFT_0DB = 1
        const val ADC_INPUT_MODE_RIGHT_20DB = 2
        val ADC_INPUT_MODE_LABELS = listOf("Dual Auto", "Left 0 dB", "Right +20 dB")
        const val FS_AB_HOLD_DIRECT_LOOPER = 0
        const val FS_AB_HOLD_CYCLE_MODES = 1
        const val DEFAULT_ENABLED_FS_MODES = 0x1F
        const val HYBRID_LAYOUT_CLASSIC = 0
        const val HYBRID_LAYOUT_PRESET_FIRST = 1
        const val HYBRID_LAYOUT_SCENE_PRESET = 2
        val FS_MODE_LABELS = listOf("Preset", "Stomp", "Scene", "Hybrid", "Setlist")
        val HYBRID_LAYOUT_LABELS = listOf("Classic", "Preset-First", "Scene + Preset")
        val HYBRID_LAYOUT_SUMMARIES = listOf(
            "Tap A: Preset+  ·  Hold A: Tap Tempo  ·  Tap B: Scene+  ·  Hold B: Cycle Mode",
            "Tap A: Preset+  ·  Hold A: Preset-  ·  Tap B: Stomp/Scene  ·  Hold B: Tap Tempo",
            "Tap A: Scene-  ·  Hold A: Preset-  ·  Tap B: Scene+  ·  Hold B: Preset+",
        )

        fun sanitizeEnabledFsModes(mask: Int): Int {
            val masked = mask and 0x1F
            return if (masked == 0) 0x01 else masked
        }

        fun nextEnabledFsMode(current: Int, enabledMask: Int): Int {
            val mask = sanitizeEnabledFsModes(enabledMask)
            val cur = current.coerceIn(0, 4)
            for (step in 1..5) {
                val cand = (cur + step) % 5
                if ((mask and (1 shl cand)) != 0) return cand
            }
            return 0
        }
        const val FS_LED_WHITE = 7
        const val FS_LED_MAX = 7
        const val USB_MODE_FX_LOOP = 3
        const val TRRS_MIC_ROUTE_PHONE_CAM = 0
        const val TRRS_MIC_ROUTE_MONITOR_LIVE = 1
        const val TRRS_MIC_ROUTE_USB_34 = 2
        const val STARTUP_VIEW_RIG_VIEW = 0
        const val STARTUP_VIEW_SIMPLIFIED = 1
        const val STARTUP_VIEW_CUSTOM = 2
        val VIEW_MODE_CYCLE_ORDER: List<Int> = listOf(
            STARTUP_VIEW_SIMPLIFIED,
            STARTUP_VIEW_RIG_VIEW,
            STARTUP_VIEW_CUSTOM,
        )

        fun startupViewLabel(view: Int): String = when (view) {
            STARTUP_VIEW_SIMPLIFIED -> "Simplified"
            STARTUP_VIEW_CUSTOM -> "Custom"
            else -> "Original"
        }

        fun nextStartupView(cur: Int): Int = when (cur) {
            STARTUP_VIEW_SIMPLIFIED -> STARTUP_VIEW_RIG_VIEW
            STARTUP_VIEW_RIG_VIEW -> STARTUP_VIEW_CUSTOM
            else -> STARTUP_VIEW_SIMPLIFIED
        }
        const val QUICK_KNOB_TARGET_COUNT = 20
        const val QK_DIRECT_BASE = 20
        const val QK_DIRECT_MAX = 235
        val DEFAULT_FSSD_QUICK_KNOBS: List<Int> = listOf(0, 1, 2)
        val DEFAULT_HOME_QUICK_KNOBS: List<Int> = listOf(14, 15, 16)
        val QUICK_KNOB_NAMES: List<String> = listOf(
            "P-VOL", "BPM", "Gain", "In dB", "Amp Vol",
            "Bass", "Mid", "Treble", "Cab Vol", "Dly Mix",
            "DlyTime", "Rvb Mix", "Mod Mix", "NR Thr",
            "Blk P1", "Blk P2", "Blk P3", "Blk P4", "Blk P5", "Blk P6",
        )

        fun encodeSlotParam(slot: Int, paramIdx: Int): Int {
            val s = slot.coerceIn(0, 11)
            val p = paramIdx.coerceIn(0, 17)
            return QK_DIRECT_BASE + s * 18 + p
        }

        fun decodeSlotParam(id: Int): Pair<Int, Int>? {
            if (id !in QK_DIRECT_BASE..QK_DIRECT_MAX) return null
            val off = id - QK_DIRECT_BASE
            return (off / 18) to (off % 18)
        }

        fun isValidQuickKnobId(id: Int): Boolean = id in 0..QK_DIRECT_MAX

        /** Recommends hardware input trim (`-20..+12 dB`) targeting `-6.0 dBFS` peak headroom. */
        fun recommendInputTrimDb(peakLinear: Float, currentTrimDb: Int): Int {
            if (!peakLinear.isFinite() || peakLinear < 0.001f) {
                return currentTrimDb.coerceIn(-20, 12)
            }
            val db = 20.0 * kotlin.math.log10(peakLinear.coerceIn(0.001f, 4.0f).toDouble())
            val delta = kotlin.math.round(-6.0 - db).toInt()
            return (currentTrimDb + delta).coerceIn(-20, 12)
        }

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
                expTarget = if (bytes.size > 21) (bytes[21].toInt() and 0x0F).coerceIn(0, 7) else 0,
                exp1BTarget = if (bytes.size > 21) {
                    val hi = (bytes[21].toInt() ushr 4) and 0x0F
                    if (hi == 0) 1 else (hi - 1).coerceIn(0, 7)
                } else 1,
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
                footswitchMode = if (bytes.size > 34) (bytes[34].toInt() and 0xFF).coerceIn(0, 4) else 0,
                midiTxFeedback = bytes.size <= 35 || bytes[35].toInt() != 0,
                midiClockSync = bytes.size <= 36 || bytes[36].toInt() != 0,
                autoSavePreset = bytes.size > 61 && bytes[61].toInt() != 0,
                fineParamStep = bytes.size > 62 && bytes[62].toInt() != 0,
                globalCcVol = optCc(37),
                globalCcGain = optCc(38),
                globalCcStompMode = optCc(39),
                exp1ToeThresh = if (bytes.size <= 64) {
                    60
                } else {
                    when (val v = bytes[64].toInt() and 0xFF) {
                        0 -> 60
                        0xFF -> 0
                        else -> v.coerceIn(1, 100)
                    }
                },
                exp1ToeCalRaw = if (bytes.size >= 67) leU16(bytes, 65).coerceIn(0, 4095) else 0,
                irTapsPref = if (bytes.size >= 68) (bytes[67].toInt() and 0xFF).coerceIn(0, 2) else 0,
                sceneLedColors = if (bytes.size >= 70) {
                    listOf(
                        (bytes[68].toInt() and 0x0F).coerceIn(0, FS_LED_MAX),
                        ((bytes[68].toInt() ushr 4) and 0x0F).coerceIn(0, FS_LED_MAX),
                        (bytes[69].toInt() and 0x0F).coerceIn(0, FS_LED_MAX),
                        ((bytes[69].toInt() ushr 4) and 0x0F).coerceIn(0, FS_LED_MAX),
                    )
                } else {
                    listOf(2, 3, 5, 6)
                },
                reampDryMonitor = bytes.size > 70 && ((bytes[70].toInt() and 0x01) != 0),
                presetSpillover = bytes.size > 70 && ((bytes[70].toInt() and 0x02) != 0),
                exp1AutoEngageMode = if (bytes.size > 70) ((bytes[70].toInt() ushr 2) and 0x03).coerceIn(0, 2) else 0,
                exp2AutoEngageMode = if (bytes.size > 70) ((bytes[70].toInt() ushr 4) and 0x03).coerceIn(0, 2) else 0,
                drumPhonesOnly = bytes.size > 70 && ((bytes[70].toInt() and 0x40) != 0),
                looperBarSync = bytes.size > 70 && ((bytes[70].toInt() and 0x80) != 0),
                expDisengageDelay10Ms = if (bytes.size > 71) {
                    val v = bytes[71].toInt() and 0xFF
                    if (v == 0) 35 else v.coerceIn(25, 60)
                } else 35,
                expAutoDeadzone = if (bytes.size > 72) {
                    val v = bytes[72].toInt() and 0xFF
                    if (v == 0) 6 else v.coerceIn(2, 20)
                } else 6,
                activeSetlistIdx = if (bytes.size > 73) (bytes[73].toInt() and 0xFF).coerceIn(0, 7) else 0,
                activeSongIdx = if (bytes.size > 74) (bytes[74].toInt() and 0xFF).coerceIn(0, 31) else 0,
                setlistInCycle = bytes.size > 75 && bytes[75].toInt() != 0,
                drumTone = if (bytes.size >= 77) (bytes[76].toInt() and 0xFF).coerceIn(0, 100) else 50,
                trrsMicEnabled = bytes.size > 77 && bytes[77].toInt() != 0,
                trrsMicVol = if (bytes.size <= 78) {
                    80
                } else {
                    val v = bytes[78].toInt() and 0xFF
                    if (v == 0) 80 else (v - 1).coerceIn(0, 100)
                },
                trrsMicRoute = if (bytes.size > 79) (bytes[79].toInt() and 0xFF).coerceIn(0, 2) else TRRS_MIC_ROUTE_PHONE_CAM,
                startupView = if (bytes.size > 80) (bytes[80].toInt() and 0xFF).coerceIn(0, STARTUP_VIEW_CUSTOM) else STARTUP_VIEW_RIG_VIEW,
                fssdQuickKnobs = List(3) { i ->
                    val idx = 81 + i
                    val raw = if (bytes.size > idx) (bytes[idx].toInt() and 0xFF) else 0
                    if (raw == 0) DEFAULT_FSSD_QUICK_KNOBS[i] else (raw - 1).coerceIn(0, QK_DIRECT_MAX)
                },
                homeQuickKnobs = List(3) { i ->
                    val idx = 84 + i
                    val raw = if (bytes.size > idx) (bytes[idx].toInt() and 0xFF) else 0
                    if (raw == 0) DEFAULT_HOME_QUICK_KNOBS[i] else (raw - 1).coerceIn(0, QK_DIRECT_MAX)
                },
                fsAbHoldMode = if (bytes.size > 87) {
                    (bytes[87].toInt() and 0xFF).coerceIn(0, FS_AB_HOLD_CYCLE_MODES)
                } else {
                    FS_AB_HOLD_DIRECT_LOOPER
                },
                enabledFsModes = if (bytes.size > 88) {
                    sanitizeEnabledFsModes(bytes[88].toInt() and 0xFF)
                } else {
                    val legacySetlist = bytes.size > 75 && bytes[75].toInt() != 0
                    0x0F or (if (legacySetlist) 0x10 else 0)
                },
                hybridLayout = if (bytes.size > 89) {
                    (bytes[89].toInt() and 0xFF).coerceIn(0, HYBRID_LAYOUT_SCENE_PRESET)
                } else {
                    HYBRID_LAYOUT_CLASSIC
                },
                adcInputMode = if (bytes.size > 90) {
                    (bytes[90].toInt() and 0xFF).coerceIn(0, ADC_INPUT_MODE_RIGHT_20DB)
                } else {
                    ADC_INPUT_MODE_DUAL_AUTO
                },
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
    val ledColor: Int = 0,    // 0=AutoCat, 1=Red, 2=Green, 3=Amber, 4=Blue, 5=Magenta, 6=Cyan, 7=White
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
        out[5] = ledColor.coerceIn(0, GlobalSettings.FS_LED_MAX).toByte()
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
                ledColor = (bytes[off + 5].toInt() and 0xFF).coerceIn(0, GlobalSettings.FS_LED_MAX),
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
        out[4] = 1 // version matching Rust `crates/opengp150-core/src/midi.rs`
        var pos = 8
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
        val crc = Crc.crc16Modbus(out, 8, WIRE_LEN - 8)
        out[6] = (crc and 0xFF).toByte()
        out[7] = ((crc ushr 8) and 0xFF).toByte()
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
            val expected = leU16(bytes, 6)
            if (Crc.crc16Modbus(bytes, 8, WIRE_LEN - 8) != expected) return null
            val stomps = List(12) { i -> StompAssign.decode(bytes, 8 + i * StompAssign.WIRE_LEN) ?: return null }
            val maps = List(12) { i -> MidiCcParamMap.decode(bytes, 248 + i * MidiCcParamMap.WIRE_LEN) ?: return null }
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
    fun encode(): ByteArray {
        val out = ByteArray(ProtocolConst.PRESET_LEN)
        val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        bb.putShort(0, 0x3011.toShort())
        bb.putShort(4, slot.coerceIn(1, 99).toShort())
        bb.putShort(8, 0x3010.toShort())
        val nameBytes = name.toByteArray(Charsets.UTF_8)
        for (i in 0 until 16) out[0x2C + i] = if (i < nameBytes.size) nameBytes[i] else 0
        for (i in 0 until 12) out[0x6C + i] = routes.getOrElse(i) { 0 }.coerceIn(0, 2).toByte()
        for (i in 0 until 12) out[0x78 + i] = order.getOrElse(i) { i }.coerceIn(0, 11).toByte()
        for (s in 0 until 12) {
            val m = modules.getOrNull(s) ?: continue
            val base = 0x84 + s * 0x44
            out[base] = if (m.enabled) 1 else 0
            bb.putInt(base + 4, m.effectId.toInt())
            for (k in 0 until m.params.size.coerceAtMost(BlockCatalog.MAX_SLOT_PARAMS)) {
                val v = if (m.params[k].isFinite()) m.params[k] else 0f
                if (k < 15) bb.putFloat(base + 8 + k * 4, v)
                else bb.putFloat(0x3B4 + s * 12 + (k - 15) * 4, v)
            }
        }
        return out
    }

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

data class ExtDiagSnapshot(
    val rawAdcPeak: Float = 0f,
) {
    companion object {
        fun decode(bytes: ByteArray): ExtDiagSnapshot? {
            if (bytes.size < 70) return null
            val pk = leF32(bytes, 66)
            return ExtDiagSnapshot(rawAdcPeak = if (pk.isFinite()) pk.coerceIn(0f, 4f) else 0f)
        }
    }
}

enum class LcdWidgetKind(val code: Int, val label: String) {
    TopMeter(0, "Top Meter"),
    BodyMeter(1, "Body Meter"),
    PresetTitle(2, "Preset Title"),
    StatusIcons(3, "Status Icons"),
    ScenePills(4, "Scene Pills"),
    SignalChain(5, "Signal Chain"),
    StompTiles(6, "Stomp Tiles"),
    QuickKnobDock(7, "Knob Dock"),
    SingleParam(8, "Single Param"),
    BpmBadge(9, "BPM Badge"),
    ExpVolBadge(10, "EXP/VOL Badge"),
    ActiveModel(11, "Active Model"),
    FooterHints(12, "Footer Hints"),
    TunerStrip(13, "Tuner Strip"),
    CustomText(14, "Custom Text"),
    RotaryKnob(15, "Rotary Knob"),
    LooperMini(16, "Looper Mini"),
    ShapePrim(17, "Shape / Divider");

    companion object {
        fun fromCode(code: Int): LcdWidgetKind =
            entries.firstOrNull { it.code == code } ?: PresetTitle
    }
}

data class LcdWidget(
    val kind: LcdWidgetKind = LcdWidgetKind.PresetTitle,
    val x: Int = 0,
    val y: Int = 0,
    val w: Int = 100,
    val h: Int = 24,
    val arg0: Int = 0,
    val arg1: Int = 0,
    val arg2: Int = 0,
    val zOrder: Int = 0,
) {
    val colorIdx: Int get() = arg1 and 0x0F
    val fontScale: Int get() = (arg1 ushr 4) and 0x03
    val hasFill: Boolean get() = (arg1 and 0x40) != 0
    val hasBorder: Boolean get() = (arg1 and 0x80) != 0
    val align: Int get() = arg2 and 0x03
    val radius: Int get() = (arg2 ushr 2) and 0x03
    val hidden: Boolean get() = (arg2 and 0x10) != 0
    /** 0 = All pages, 1..7 = Page 0..6. */
    val page: Int get() = (arg2 ushr 5) and 0x07

    fun withStyle(
        colorIdx: Int = this.colorIdx,
        fontScale: Int = this.fontScale,
        fill: Boolean = this.hasFill,
        border: Boolean = this.hasBorder,
    ): LcdWidget {
        val nextArg1 = (colorIdx.coerceIn(0, 15)) or
            ((fontScale.coerceIn(0, 3)) shl 4) or
            (if (fill) 0x40 else 0) or
            (if (border) 0x80 else 0)
        return copy(arg1 = nextArg1)
    }

    fun withLayoutFlags(
        align: Int = this.align,
        radius: Int = this.radius,
        hidden: Boolean = this.hidden,
        page: Int = this.page,
    ): LcdWidget {
        val nextArg2 = (align.coerceIn(0, 3)) or
            ((radius.coerceIn(0, 3)) shl 2) or
            (if (hidden) 0x10 else 0) or
            ((page.coerceIn(0, 7)) shl 5)
        return copy(arg2 = nextArg2)
    }

    fun encodeToV2(out: ByteArray, off: Int) {
        val cx = x.coerceIn(0, 320)
        val cy = y.coerceIn(0, 240)
        val cw = w.coerceIn(4, 320)
        val ch = h.coerceIn(2, 240)
        out[off] = kind.code.toByte()
        out[off + 1] = (cx and 0xFF).toByte()
        out[off + 2] = ((cx ushr 8) and 0xFF).toByte()
        out[off + 3] = (cy and 0xFF).toByte()
        out[off + 4] = ((cy ushr 8) and 0xFF).toByte()
        out[off + 5] = (cw and 0xFF).toByte()
        out[off + 6] = ((cw ushr 8) and 0xFF).toByte()
        out[off + 7] = (ch and 0xFF).toByte()
        out[off + 8] = ((ch ushr 8) and 0xFF).toByte()
        out[off + 9] = (arg0 and 0xFF).toByte()
        out[off + 10] = (arg1 and 0xFF).toByte()
        out[off + 11] = (arg2 and 0xFF).toByte()
        out[off + 12] = (zOrder and 0xFF).toByte()
    }

    companion object {
        const val V1_WIRE_LEN = 12
        const val WIRE_LEN = 13

        fun decodeV1(bytes: ByteArray, off: Int, idx: Int): LcdWidget = LcdWidget(
            kind = LcdWidgetKind.fromCode(bytes[off].toInt() and 0xFF),
            x = leU16(bytes, off + 1).coerceIn(0, 320),
            y = leU16(bytes, off + 3).coerceIn(0, 240),
            w = leU16(bytes, off + 5).coerceIn(4, 320),
            h = leU16(bytes, off + 7).coerceIn(2, 240),
            arg0 = bytes[off + 9].toInt() and 0xFF,
            arg1 = bytes[off + 10].toInt() and 0xFF,
            arg2 = 0,
            zOrder = idx,
        )

        fun decodeV2(bytes: ByteArray, off: Int): LcdWidget = LcdWidget(
            kind = LcdWidgetKind.fromCode(bytes[off].toInt() and 0xFF),
            x = leU16(bytes, off + 1).coerceIn(0, 320),
            y = leU16(bytes, off + 3).coerceIn(0, 240),
            w = leU16(bytes, off + 5).coerceIn(4, 320),
            h = leU16(bytes, off + 7).coerceIn(2, 240),
            arg0 = bytes[off + 9].toInt() and 0xFF,
            arg1 = bytes[off + 10].toInt() and 0xFF,
            arg2 = bytes[off + 11].toInt() and 0xFF,
            zOrder = bytes[off + 12].toInt() and 0xFF,
        )
    }
}

enum class CustomBtnAction(val code: Int, val label: String) {
    Auto(0, "Auto"),
    FxGrid2x6(1, "FX Grid (2x6)"),
    QuickKnobEdit(2, "Quick-Knob Edit"),
    OriginalView(3, "Original View"),
    StompDeckFssd(4, "Stomp Deck / FSSD"),
    Tuner(5, "Tuner"),
    Looper(6, "Looper"),
    GlobalSettings(7, "Global Settings"),
    CustomPageNext(8, "Custom Page Next"),
    CustomPagePrev(9, "Custom Page Prev");

    companion object {
        const val MAX_CODE = 9
        fun fromCode(code: Int): CustomBtnAction =
            entries.firstOrNull { it.code == code } ?: Auto
    }
}

data class CustomLcdLayout(
    val screenId: Int = 0, // 0=Home, 1=FX Edit, 2=Stomp Deck
    val flags: Int = FLAG_SCREEN_ENABLED,
    val bgRgb565: Int = 0x0842,
    val accentRgb565: Int = 0x053D,
    val knobTargets: List<Int> = GlobalSettings.DEFAULT_FSSD_QUICK_KNOBS,
    val customBanner: String = "",
    val widgets: List<LcdWidget> = emptyList(),
    val btnMap: List<Int> = DEFAULT_BTN_MAP, // [EDIT, PARA_PRESS, BACK, GLOBAL]
) {
    val screenEnabled: Boolean get() = (flags and FLAG_SCREEN_ENABLED) != 0
    val activateCustomView: Boolean get() = (flags and FLAG_ACTIVATE_CUSTOM_VIEW) != 0

    fun encode(): ByteArray {
        val out = ByteArray(WIRE_LEN)
        out[0] = 'O'.code.toByte(); out[1] = 'G'.code.toByte(); out[2] = 'L'.code.toByte(); out[3] = '3'.code.toByte()
        out[4] = VERSION.toByte()
        out[5] = screenId.coerceIn(0, SCREEN_COUNT - 1).toByte()
        out[6] = (flags and 0xFF).toByte()
        val bg = bgRgb565 and 0xFFFF
        val ac = accentRgb565 and 0xFFFF
        out[7] = (bg and 0xFF).toByte()
        out[8] = ((bg ushr 8) and 0xFF).toByte()
        out[9] = (ac and 0xFF).toByte()
        out[10] = ((ac ushr 8) and 0xFF).toByte()
        for (i in 0 until 3) {
            val k = knobTargets.getOrElse(i) { GlobalSettings.DEFAULT_FSSD_QUICK_KNOBS[i] }
                .coerceIn(0, GlobalSettings.QK_DIRECT_MAX)
            out[11 + i] = k.toByte()
        }
        val bannerBytes = customBanner.take(16).toByteArray(Charsets.US_ASCII)
        System.arraycopy(bannerBytes, 0, out, 14, bannerBytes.size.coerceAtMost(16))
        val wc = widgets.size.coerceAtMost(MAX_WIDGETS)
        out[30] = wc.toByte()
        for (i in 0 until wc) {
            widgets[i].encodeToV2(out, 31 + i * LcdWidget.WIRE_LEN)
        }
        for (i in 0 until 4) {
            val b = btnMap.getOrElse(i) { DEFAULT_BTN_MAP[i] }.coerceIn(0, CustomBtnAction.MAX_CODE)
            out[250 + i] = b.toByte()
        }
        val crc = Crc.crc16Modbus(out, 0, WIRE_LEN - 2)
        out[WIRE_LEN - 2] = (crc and 0xFF).toByte()
        out[WIRE_LEN - 1] = ((crc ushr 8) and 0xFF).toByte()
        return out
    }

    companion object {
        const val VERSION = 3
        const val V1_WIRE_LEN = 223
        const val V2_WIRE_LEN = 252
        const val WIRE_LEN = 256
        const val SCREEN_COUNT = 3
        const val MAX_WIDGETS = 16
        const val FLAG_SCREEN_ENABLED = 0x01
        const val FLAG_ACTIVATE_CUSTOM_VIEW = 0x02
        val DEFAULT_BTN_MAP = listOf(
            CustomBtnAction.FxGrid2x6.code,
            CustomBtnAction.QuickKnobEdit.code,
            CustomBtnAction.Auto.code,
            CustomBtnAction.GlobalSettings.code,
        )
        val SCREEN_NAMES = listOf("Home", "FX Edit", "Stomp Deck")
        val TEMPLATE_NAMES = listOf(
            "Compact 3-Knob",
            "Block Matrix",
            "FX Chain Grid",
            "Classic Rig",
            "Stage Deck",
            "Big Stage",
            "Blank Canvas",
        )

        private fun decodeV2Body(bytes: ByteArray, btnMap: List<Int>): CustomLcdLayout? {
            val wc = bytes[30].toInt() and 0xFF
            if (wc > MAX_WIDGETS) return null
            val rawBanner = bytes.copyOfRange(14, 30)
            val nul = rawBanner.indexOf(0).let { if (it < 0) rawBanner.size else it }
            return CustomLcdLayout(
                screenId = (bytes[5].toInt() and 0xFF).coerceIn(0, SCREEN_COUNT - 1),
                flags = bytes[6].toInt() and 0xFF,
                bgRgb565 = leU16(bytes, 7),
                accentRgb565 = leU16(bytes, 9),
                knobTargets = List(3) { i -> (bytes[11 + i].toInt() and 0xFF).coerceIn(0, GlobalSettings.QK_DIRECT_MAX) },
                customBanner = String(rawBanner, 0, nul, Charsets.US_ASCII).trim(),
                widgets = List(wc) { i -> LcdWidget.decodeV2(bytes, 31 + i * LcdWidget.WIRE_LEN) },
                btnMap = btnMap,
            )
        }

        fun decode(bytes: ByteArray): CustomLcdLayout? {
            // OGL3 (256 B) with btn_map[0..4] at 250..254
            if (bytes.size >= WIRE_LEN &&
                bytes[0] == 'O'.code.toByte() && bytes[1] == 'G'.code.toByte() &&
                bytes[2] == 'L'.code.toByte() && bytes[3] == '3'.code.toByte()
            ) {
                if ((bytes[4].toInt() and 0xFF) != VERSION) return null
                val expectedCrc = leU16(bytes, WIRE_LEN - 2)
                if (Crc.crc16Modbus(bytes, 0, WIRE_LEN - 2) != expectedCrc) return null
                val bm = List(4) { i -> (bytes[250 + i].toInt() and 0xFF).coerceIn(0, CustomBtnAction.MAX_CODE) }
                return decodeV2Body(bytes, bm)
            }
            // Backward-compatible decode of legacy OGL2 (252 B) -> default btnMap
            if (bytes.size >= V2_WIRE_LEN &&
                bytes[0] == 'O'.code.toByte() && bytes[1] == 'G'.code.toByte() &&
                bytes[2] == 'L'.code.toByte() && bytes[3] == '2'.code.toByte()
            ) {
                if ((bytes[4].toInt() and 0xFF) != 2) return null
                val expectedCrc = leU16(bytes, V2_WIRE_LEN - 2)
                if (Crc.crc16Modbus(bytes, 0, V2_WIRE_LEN - 2) != expectedCrc) return null
                return decodeV2Body(bytes, DEFAULT_BTN_MAP)
            }
            // Backward-compatible decode of legacy OGL1 (223 B) -> Screen 0 OGL3 + default btnMap
            if (bytes.size >= V1_WIRE_LEN &&
                bytes[0] == 'O'.code.toByte() && bytes[1] == 'G'.code.toByte() &&
                bytes[2] == 'L'.code.toByte() && bytes[3] == '1'.code.toByte()
            ) {
                if ((bytes[4].toInt() and 0xFF) != 1) return null
                val expectedCrc = leU16(bytes, V1_WIRE_LEN - 2)
                if (Crc.crc16Modbus(bytes, 0, V1_WIRE_LEN - 2) != expectedCrc) return null
                val wc = bytes[28].toInt() and 0xFF
                if (wc > MAX_WIDGETS) return null
                val rawBanner = bytes.copyOfRange(12, 28)
                val nul = rawBanner.indexOf(0).let { if (it < 0) rawBanner.size else it }
                return CustomLcdLayout(
                    screenId = 0,
                    flags = FLAG_SCREEN_ENABLED,
                    bgRgb565 = leU16(bytes, 5),
                    accentRgb565 = leU16(bytes, 7),
                    knobTargets = List(3) { i -> (bytes[9 + i].toInt() and 0xFF).coerceIn(0, GlobalSettings.QK_DIRECT_MAX) },
                    customBanner = String(rawBanner, 0, nul, Charsets.US_ASCII).trim(),
                    widgets = List(wc) { i -> LcdWidget.decodeV1(bytes, 29 + i * LcdWidget.V1_WIRE_LEN, i) },
                    btnMap = DEFAULT_BTN_MAP,
                )
            }
            return null
        }

        fun factoryTemplate(idx: Int, screenId: Int = 0): CustomLcdLayout {
            val sid = screenId.coerceIn(0, SCREEN_COUNT - 1)
            return when (idx.coerceIn(0, 6)) {
                0 -> CustomLcdLayout( // Compact 3-Knob
                    screenId = sid, bgRgb565 = 0x0842, accentRgb565 = 0x053D,
                    knobTargets = GlobalSettings.DEFAULT_FSSD_QUICK_KNOBS,
                    widgets = listOf(
                        LcdWidget(LcdWidgetKind.TopMeter, 0, 0, 320, 4, zOrder = 0),
                        LcdWidget(LcdWidgetKind.PresetTitle, 8, 8, 206, 24, arg0 = 2, zOrder = 1),
                        LcdWidget(LcdWidgetKind.StatusIcons, 218, 8, 94, 22, zOrder = 2),
                        LcdWidget(LcdWidgetKind.ActiveModel, 8, 40, 82, 114, arg1 = 0x86, zOrder = 3),
                        LcdWidget(LcdWidgetKind.RotaryKnob, 98, 44, 68, 102, arg0 = 2, arg1 = 0x83, zOrder = 4),
                        LcdWidget(LcdWidgetKind.RotaryKnob, 172, 44, 68, 102, arg0 = 0, arg1 = 0x84, zOrder = 5),
                        LcdWidget(LcdWidgetKind.RotaryKnob, 246, 44, 68, 102, arg0 = 1, arg1 = 0x82, zOrder = 6),
                        LcdWidget(LcdWidgetKind.SignalChain, 8, 166, 304, 64, arg0 = 0, arg1 = 0x80, zOrder = 7),
                    ),
                )
                1 -> CustomLcdLayout( // Block Matrix
                    screenId = sid, bgRgb565 = 0x0842, accentRgb565 = 0x2673,
                    knobTargets = listOf(2, 9, 11), customBanner = "MATRIX",
                    widgets = listOf(
                        LcdWidget(LcdWidgetKind.TopMeter, 0, 0, 320, 4, zOrder = 0),
                        LcdWidget(LcdWidgetKind.PresetTitle, 8, 10, 200, 22, arg0 = 2, zOrder = 1),
                        LcdWidget(LcdWidgetKind.ActiveModel, 212, 10, 100, 22, arg1 = 0x86, zOrder = 2),
                        LcdWidget(LcdWidgetKind.SingleParam, 8, 40, 98, 60, arg0 = 2, arg1 = 0x83, zOrder = 3),
                        LcdWidget(LcdWidgetKind.SingleParam, 111, 40, 98, 60, arg0 = 4, arg1 = 0x84, zOrder = 4),
                        LcdWidget(LcdWidgetKind.SingleParam, 214, 40, 98, 60, arg0 = 9, arg1 = 0x82, zOrder = 5),
                        LcdWidget(LcdWidgetKind.SingleParam, 8, 108, 98, 60, arg0 = 11, arg1 = 0x85, zOrder = 6),
                        LcdWidget(LcdWidgetKind.BpmBadge, 111, 108, 98, 60, arg1 = 0x81, zOrder = 7),
                        LcdWidget(LcdWidgetKind.LooperMini, 214, 108, 98, 60, arg1 = 0x86, zOrder = 8),
                        LcdWidget(LcdWidgetKind.QuickKnobDock, 0, 177, 320, 62, arg0 = 0, zOrder = 9),
                    ),
                )
                2 -> CustomLcdLayout( // FX Chain Grid
                    screenId = sid, bgRgb565 = 0x0842, accentRgb565 = 0x053D,
                    knobTargets = GlobalSettings.DEFAULT_HOME_QUICK_KNOBS,
                    widgets = listOf(
                        LcdWidget(LcdWidgetKind.TopMeter, 0, 0, 320, 4, zOrder = 0),
                        LcdWidget(LcdWidgetKind.PresetTitle, 8, 8, 212, 22, arg0 = 2, zOrder = 1),
                        LcdWidget(LcdWidgetKind.StatusIcons, 222, 8, 90, 20, zOrder = 2),
                        LcdWidget(LcdWidgetKind.SignalChain, 8, 36, 304, 134, arg0 = 1, arg1 = 0x80, zOrder = 3),
                        LcdWidget(LcdWidgetKind.QuickKnobDock, 0, 176, 320, 62, arg0 = 2, zOrder = 4),
                    ),
                )
                3 -> CustomLcdLayout( // Classic Rig
                    screenId = sid, bgRgb565 = 0x0000, accentRgb565 = 0x053D,
                    knobTargets = GlobalSettings.DEFAULT_HOME_QUICK_KNOBS,
                    widgets = listOf(
                        LcdWidget(LcdWidgetKind.PresetTitle, 8, 6, 204, 24, arg0 = 2, zOrder = 0),
                        LcdWidget(LcdWidgetKind.StatusIcons, 218, 6, 94, 22, zOrder = 1),
                        LcdWidget(LcdWidgetKind.BodyMeter, 8, 34, 210, 14, arg1 = 0x80, zOrder = 2),
                        LcdWidget(LcdWidgetKind.ExpVolBadge, 224, 34, 88, 16, zOrder = 3),
                        LcdWidget(LcdWidgetKind.SignalChain, 8, 56, 304, 110, arg0 = 0, zOrder = 4),
                        LcdWidget(LcdWidgetKind.QuickKnobDock, 0, 174, 320, 44, arg0 = 1, zOrder = 5),
                        LcdWidget(LcdWidgetKind.FooterHints, 0, 222, 320, 18, zOrder = 6),
                    ),
                )
                4 -> CustomLcdLayout( // Stage Deck
                    screenId = sid, bgRgb565 = 0x0842, accentRgb565 = 0x053D,
                    knobTargets = GlobalSettings.DEFAULT_FSSD_QUICK_KNOBS,
                    widgets = listOf(
                        LcdWidget(LcdWidgetKind.TopMeter, 0, 0, 320, 4, zOrder = 0),
                        LcdWidget(LcdWidgetKind.PresetTitle, 8, 10, 210, 26, arg0 = 2, zOrder = 1),
                        LcdWidget(LcdWidgetKind.StatusIcons, 222, 10, 90, 22, zOrder = 2),
                        LcdWidget(LcdWidgetKind.ScenePills, 8, 40, 220, 22, zOrder = 3),
                        LcdWidget(LcdWidgetKind.BpmBadge, 236, 40, 76, 22, arg1 = 0x83, zOrder = 4),
                        LcdWidget(LcdWidgetKind.StompTiles, 8, 68, 304, 102, zOrder = 5),
                        LcdWidget(LcdWidgetKind.QuickKnobDock, 0, 177, 320, 62, arg0 = 0, zOrder = 6),
                    ),
                )
                5 -> CustomLcdLayout( // Big Stage
                    screenId = sid, bgRgb565 = 0x0000, accentRgb565 = 0xF2A0,
                    knobTargets = listOf(0, 1, 2), customBanner = "LIVE STAGE",
                    widgets = listOf(
                        LcdWidget(LcdWidgetKind.TopMeter, 0, 0, 320, 6, zOrder = 0),
                        LcdWidget(LcdWidgetKind.CustomText, 8, 10, 140, 16, arg0 = 1, arg1 = 3, zOrder = 1),
                        LcdWidget(LcdWidgetKind.StatusIcons, 216, 10, 96, 18, zOrder = 2),
                        LcdWidget(LcdWidgetKind.PresetTitle, 8, 34, 304, 42, arg0 = 3, zOrder = 3),
                        LcdWidget(LcdWidgetKind.ScenePills, 8, 86, 304, 36, arg1 = 0x83, zOrder = 4),
                        LcdWidget(LcdWidgetKind.TunerStrip, 8, 132, 304, 30, arg1 = 0x80, zOrder = 5),
                        LcdWidget(LcdWidgetKind.QuickKnobDock, 0, 176, 320, 64, arg0 = 0, zOrder = 6),
                    ),
                )
                else -> CustomLcdLayout( // Blank Canvas
                    screenId = sid, bgRgb565 = 0x0842, accentRgb565 = 0x053D,
                    knobTargets = GlobalSettings.DEFAULT_FSSD_QUICK_KNOBS,
                    widgets = emptyList(),
                )
            }
        }
    }
}

data class SceneParamOverride(
    val slot: Int,
    val param: Int,
    val valueTenths: Int,
) {
    val value: Float get() = valueTenths * 0.1f
}

data class SceneSyncEvent(
    val version: Int = 1,
    val activeScene: Int = 0,
    val activeSlot: Int = 1,
    val bypassMask: Int = 0,
    val hasModelOverrides: Boolean = false,
    val presetDirty: Boolean = false,
    val overridesTruncated: Boolean = false,
    val overrides: List<SceneParamOverride> = emptyList(),
) {
    companion object {
        const val MIN_WIRE_LEN = 8
        const val MAX_WIRE_LEN = 136
        const val MAX_OVERRIDES = 32

        fun decode(bytes: ByteArray): SceneSyncEvent? {
            if (bytes.size < MIN_WIRE_LEN) return null
            val version = bytes[0].toInt() and 0xFF
            if (version != 1) return null
            val activeScene = (bytes[1].toInt() and 0xFF).coerceIn(0, 3)
            val activeSlot = leU16(bytes, 2).coerceIn(1, 99)
            val bypassMask = leU16(bytes, 4) and 0x0FFF
            val flags = bytes[6].toInt() and 0xFF
            val count = (bytes[7].toInt() and 0xFF).coerceAtMost(MAX_OVERRIDES)
            val need = MIN_WIRE_LEN + count * 4
            if (bytes.size < need) return null
            val overrides = List(count) { i ->
                val off = MIN_WIRE_LEN + i * 4
                val lo = bytes[off + 2].toInt() and 0xFF
                val hi = bytes[off + 3].toInt()
                val raw = (hi shl 8) or lo
                SceneParamOverride(
                    slot = (bytes[off].toInt() and 0xFF).coerceIn(0, 11),
                    param = bytes[off + 1].toInt() and 0xFF,
                    valueTenths = raw,
                )
            }
            return SceneSyncEvent(
                version = version,
                activeScene = activeScene,
                activeSlot = activeSlot,
                bypassMask = bypassMask,
                hasModelOverrides = (flags and 0x01) != 0,
                presetDirty = (flags and 0x02) != 0,
                overridesTruncated = (flags and 0x04) != 0,
                overrides = overrides,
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
    val exp1BActive: Boolean = false,
    val activeScene: Int = 0,
    val sceneValid: Boolean = false,
    val usbLoopSendPeak: Float = 0f,
    val usbLoopReturnPeak: Float = 0f,
    val usbLoopSendClip: Boolean = false,
    val usbLoopReturnClip: Boolean = false,
) {
    companion object {
        const val WIRE_LEN = 44
        private fun cleanPeak(v: Float): Float = if (v.isFinite()) v.coerceIn(0f, 4f) else 0f

        fun decode(bytes: ByteArray): TelemetrySnapshot? {
            if (bytes.size < 36) return null
            val flags = bytes[24].toInt() and 0xFF
            val batteryPct = if (bytes.size >= 37) (bytes[36].toInt() and 0xFF) else 255
            val batteryCharging = bytes.size >= 37 && (flags and 0x08) != 0
            val grRaw = if (bytes.size >= 38) (bytes[37].toInt() and 0xFF).coerceAtMost(240) else 0
            val activeScene = if (bytes.size >= 39) (bytes[38].toInt() and 0xFF).coerceIn(0, 3) else 0
            val flags39 = if (bytes.size >= 40) (bytes[39].toInt() and 0xFF) else 0
            val sceneValid = (flags39 and 0x01) != 0
            val usbLoopSendClip = bytes.size >= 44 && (flags39 and 0x02) != 0
            val usbLoopReturnClip = bytes.size >= 44 && (flags39 and 0x04) != 0
            val usbLoopSendPeak = if (bytes.size >= 42) (leU16(bytes, 40) / 16383f).coerceIn(0f, 4f) else 0f
            val usbLoopReturnPeak = if (bytes.size >= 44) (leU16(bytes, 42) / 16383f).coerceIn(0f, 4f) else 0f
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
                exp1BActive = (flags and 0x40) != 0,
                activeScene = activeScene,
                sceneValid = sceneValid,
                usbLoopSendPeak = usbLoopSendPeak,
                usbLoopReturnPeak = usbLoopReturnPeak,
                usbLoopSendClip = usbLoopSendClip,
                usbLoopReturnClip = usbLoopReturnClip,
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

    /** Encodes a valid 580-byte `OGS1` scenes payload matching Rust `PresetScenes::encode`. */
    fun defaultEncoded(presetBytes: ByteArray? = null): ByteArray {
        val out = ByteArray(WIRE_LEN)
        out[0] = 'O'.code.toByte(); out[1] = 'G'.code.toByte(); out[2] = 'S'.code.toByte(); out[3] = '1'.code.toByte()
        out[4] = 1
        out[5] = 0
        var mask = 0
        if (presetBytes != null && presetBytes.size >= ProtocolConst.PRESET_LEN) {
            for (s in 0 until 12) {
                if (presetBytes[0x84 + s * 0x44].toInt() != 0) mask = mask or (1 shl s)
            }
        }
        var off = 6
        val stride = 2 + 12 + 1 + 32 * 4 // 143 B per scene
        for (sc in 0 until 4) {
            out[off] = (mask and 0xFF).toByte()
            out[off + 1] = ((mask ushr 8) and 0xFF).toByte()
            off += stride
        }
        val crc = Crc.crc16Modbus(out, 0, WIRE_LEN - 2)
        out[WIRE_LEN - 2] = (crc and 0xFF).toByte()
        out[WIRE_LEN - 1] = ((crc ushr 8) and 0xFF).toByte()
        return out
    }

    fun decodeActiveScene(bytes: ByteArray): Int? {
        if (bytes.size < WIRE_LEN) return null
        if (bytes[0] != 'O'.code.toByte() || bytes[1] != 'G'.code.toByte() || bytes[2] != 'S'.code.toByte() || bytes[3] != '1'.code.toByte()) {
            return null
        }
        return (bytes[5].toInt() and 0xFF).coerceIn(0, 3)
    }
}

data class ExpAssign(
    val slot: Int = 11,
    val param: Int = 0,
    val minVal: Int = 0,
    val maxVal: Int = 100,
)

data class CtrlAssign(
    val mode: Int = 1,
    val targetSlot: Int = 2,
)

data class ExpMorphTarget(
    val slot: Int = 0,
    val param: Int = 0,
    val minTenths: Int = 0,
    val maxTenths: Int = 1000,
    val curve: Int = 0, // 0=Linear, 1=Log, 2=Exp
    val enabled: Boolean = false,
) {
    fun encodeTo(out: ByteArray, off: Int) {
        val lo = minTenths.coerceIn(0, 1000)
        val hi = maxTenths.coerceIn(0, 1000)
        out[off] = slot.coerceIn(0, 11).toByte()
        out[off + 1] = param.coerceIn(0, 17).toByte()
        out[off + 2] = (lo and 0xFF).toByte()
        out[off + 3] = ((lo ushr 8) and 0xFF).toByte()
        out[off + 4] = (hi and 0xFF).toByte()
        out[off + 5] = ((hi ushr 8) and 0xFF).toByte()
        out[off + 6] = (curve.coerceIn(0, 2) or (if (enabled) 0x80 else 0)).toByte()
    }

    companion object {
        const val WIRE_LEN = 7
        fun fromAssign(a: ExpAssign): ExpMorphTarget = ExpMorphTarget(
            slot = a.slot,
            param = a.param,
            minTenths = a.minVal * 10,
            maxTenths = a.maxVal * 10,
            curve = 0,
            enabled = true,
        )

        fun decodeFrom(bytes: ByteArray, off: Int): ExpMorphTarget {
            val lo = ((bytes[off + 2].toInt() and 0xFF) or ((bytes[off + 3].toInt() and 0xFF) shl 8)).coerceIn(0, 1000)
            val hi = ((bytes[off + 4].toInt() and 0xFF) or ((bytes[off + 5].toInt() and 0xFF) shl 8)).coerceIn(0, 1000)
            val flags = bytes[off + 6].toInt() and 0xFF
            return ExpMorphTarget(
                slot = (bytes[off].toInt() and 0xFF).coerceIn(0, 11),
                param = (bytes[off + 1].toInt() and 0xFF).coerceIn(0, 17),
                minTenths = lo,
                maxTenths = hi,
                curve = (flags and 0x03).coerceIn(0, 2),
                enabled = (flags and 0x80) != 0,
            )
        }
    }
}

data class SongEntry(
    val name: String = "",
    val presetIdx: Int = 1,
    val defaultScene: Int = 0,
    val bpmTenths: Int = 0,
) {
    fun encodeTo(out: ByteArray, off: Int) {
        val raw = name.toByteArray(Charsets.UTF_8)
        for (i in 0 until 16) out[off + i] = if (i < raw.size) raw[i] else 0
        out[off + 16] = presetIdx.coerceIn(1, 99).toByte()
        out[off + 17] = defaultScene.coerceIn(0, 3).toByte()
        val bpm = if (bpmTenths == 0) 0 else bpmTenths.coerceIn(400, 3000)
        out[off + 18] = (bpm and 0xFF).toByte()
        out[off + 19] = ((bpm ushr 8) and 0xFF).toByte()
    }

    companion object {
        const val WIRE_LEN = 20
        fun decodeFrom(bytes: ByteArray, off: Int): SongEntry {
            val end = (0 until 16).firstOrNull { bytes[off + it].toInt() == 0 } ?: 16
            val nm = String(bytes, off, end, Charsets.UTF_8)
            val bpm = ((bytes[off + 18].toInt() and 0xFF) or ((bytes[off + 19].toInt() and 0xFF) shl 8))
            return SongEntry(
                name = nm,
                presetIdx = (bytes[off + 16].toInt() and 0xFF).coerceIn(1, 99),
                defaultScene = (bytes[off + 17].toInt() and 0xFF).coerceIn(0, 3),
                bpmTenths = if (bpm == 0) 0 else bpm.coerceIn(400, 3000),
            )
        }
    }
}

data class PresetControlMap(
    val exp: List<ExpAssign> = listOf(
        ExpAssign(slot = 11, param = 0, minVal = 0, maxVal = 100),
        ExpAssign(slot = 1, param = 0, minVal = 0, maxVal = 100),
        ExpAssign(slot = 9, param = 0, minVal = 0, maxVal = 100),
    ),
    val ctrl: List<CtrlAssign> = listOf(
        CtrlAssign(mode = 1, targetSlot = 2),
        CtrlAssign(mode = 1, targetSlot = 8),
        CtrlAssign(mode = 2, targetSlot = 9),
    ),
    val quickKnobs: List<Int> = listOf(3, 9, 10),
    val exp1BAutoAction: Int = 0,  // 0=Toggle EXP 1-B slot, 1=Custom Mask, 2=None
    val exp1BToggleMask: Int = 0,  // 12-bit slot mask
    val exp1AMorph: List<ExpMorphTarget> = listOf(
        ExpMorphTarget.fromAssign(ExpAssign(slot = 11, param = 0, minVal = 0, maxVal = 100)),
        ExpMorphTarget(), ExpMorphTarget(), ExpMorphTarget(),
    ),
    val exp1BMorph: List<ExpMorphTarget> = listOf(
        ExpMorphTarget.fromAssign(ExpAssign(slot = 1, param = 0, minVal = 0, maxVal = 100)),
        ExpMorphTarget(), ExpMorphTarget(), ExpMorphTarget(),
    ),
) {
    fun encode(): ByteArray {
        val out = ByteArray(WIRE_LEN)
        for (i in 0 until 3) {
            val e = exp.getOrElse(i) { ExpAssign() }
            val off = i * 4
            out[off] = e.slot.coerceIn(0, 11).toByte()
            out[off + 1] = e.param.coerceIn(0, 17).toByte()
            out[off + 2] = e.minVal.coerceIn(0, 100).toByte()
            out[off + 3] = e.maxVal.coerceIn(0, 100).toByte()
        }
        for (i in 0 until 3) {
            val c = ctrl.getOrElse(i) { CtrlAssign() }
            val off = 12 + i * 2
            out[off] = c.mode.coerceIn(0, 8).toByte()
            out[off + 1] = c.targetSlot.coerceIn(0, 11).toByte()
        }
        for (i in 0 until 3) {
            out[18 + i] = quickKnobs.getOrElse(i) { 0 }.coerceIn(0, 11).toByte()
        }
        out[24] = exp1BAutoAction.coerceIn(0, 2).toByte()
        val mask = exp1BToggleMask and 0x0FFF
        out[25] = (mask and 0xFF).toByte()
        out[26] = ((mask ushr 8) and 0xFF).toByte()
        for (i in 0 until 4) {
            exp1AMorph.getOrElse(i) { ExpMorphTarget() }.encodeTo(out, 28 + i * 7)
        }
        for (i in 0 until 4) {
            exp1BMorph.getOrElse(i) { ExpMorphTarget() }.encodeTo(out, 56 + i * 7)
        }
        return out
    }

    companion object {
        const val LEGACY_WIRE_LEN = 28
        const val WIRE_LEN = 84

        fun decode(bytes: ByteArray): PresetControlMap? {
            if (bytes.size < 24) return null
            val expList = List(3) { i ->
                val off = i * 4
                ExpAssign(
                    slot = (bytes[off].toInt() and 0xFF).coerceIn(0, 11),
                    param = (bytes[off + 1].toInt() and 0xFF).coerceIn(0, 17),
                    minVal = (bytes[off + 2].toInt() and 0xFF).coerceIn(0, 100),
                    maxVal = (bytes[off + 3].toInt() and 0xFF).coerceIn(0, 100),
                )
            }
            val ctrlList = List(3) { i ->
                val off = 12 + i * 2
                CtrlAssign(
                    mode = (bytes[off].toInt() and 0xFF).coerceIn(0, 8),
                    targetSlot = (bytes[off + 1].toInt() and 0xFF).coerceIn(0, 11),
                )
            }
            val qk = List(3) { i -> (bytes[18 + i].toInt() and 0xFF).coerceIn(0, 11) }
            val action = if (bytes.size >= 27) (bytes[24].toInt() and 0xFF).coerceIn(0, 2) else 0
            val mask = if (bytes.size >= 27) leU16(bytes, 25) and 0x0FFF else 0
            val m1a = if (bytes.size >= WIRE_LEN) {
                List(4) { i -> ExpMorphTarget.decodeFrom(bytes, 28 + i * 7) }
            } else {
                listOf(ExpMorphTarget.fromAssign(expList[0]), ExpMorphTarget(), ExpMorphTarget(), ExpMorphTarget())
            }
            val m1b = if (bytes.size >= WIRE_LEN) {
                List(4) { i -> ExpMorphTarget.decodeFrom(bytes, 56 + i * 7) }
            } else {
                listOf(ExpMorphTarget.fromAssign(expList[1]), ExpMorphTarget(), ExpMorphTarget(), ExpMorphTarget())
            }
            return PresetControlMap(
                exp = expList,
                ctrl = ctrlList,
                quickKnobs = qk,
                exp1BAutoAction = action,
                exp1BToggleMask = mask,
                exp1AMorph = m1a,
                exp1BMorph = m1b,
            )
        }
    }
}

data class DrumState(
    val enabled: Boolean = false,
    val bpm: Int = 120,
    val style: Int = 0,
    val volume: Int = 65,
    val sync: Boolean = false,
    val subdivision: Int = 0,
) {
    fun encode(): ByteArray {
        val out = ByteArray(WIRE_LEN)
        out[0] = if (enabled) 1 else 0
        val b = bpm.coerceIn(40, 250)
        out[1] = (b and 0xFF).toByte()
        out[2] = ((b ushr 8) and 0xFF).toByte()
        out[3] = style.coerceIn(0, 99).toByte()
        out[4] = volume.coerceIn(0, 100).toByte()
        out[5] = if (sync) 1 else 0
        out[6] = subdivision.coerceIn(0, 4).toByte()
        return out
    }

    companion object {
        const val WIRE_LEN = 8
        val STYLE_NAMES = listOf(
            "Rock (4/4)", "Funk (4/4)", "DnB (4/4)", "Metal (4/4)",
            "Pop (4/4)", "Click (4/4)", "Punk (4/4)", "Ballad (4/4)",
            "Indie (4/4)", "Swing (4/4)", "Bossa (4/4)", "Waltz (3/4)",
            "Blues (6/8)", "Rock (6/8)", "Odd (5/4)", "Prog (7/8)",
        )
        val SUBDIV_NAMES = listOf("1/4", "1/8", "1/2", "1/8T", "1/16")

        fun decode(bytes: ByteArray): DrumState? {
            if (bytes.size < WIRE_LEN) return null
            val bpm = (bytes[1].toInt() and 0xFF) or ((bytes[2].toInt() and 0xFF) shl 8)
            return DrumState(
                enabled = bytes[0].toInt() != 0,
                bpm = bpm.coerceIn(40, 250),
                style = (bytes[3].toInt() and 0xFF).coerceIn(0, 99),
                volume = (bytes[4].toInt() and 0xFF).coerceIn(0, 100),
                sync = bytes[5].toInt() != 0,
                subdivision = (bytes[6].toInt() and 0xFF).coerceIn(0, 4),
            )
        }
    }
}

/** Recommends an absolute software input gain trim (`-20..+12 dB`) from a raw pre-trim ADC peak, targeting `-6.0 dBFS`. */
fun recommendGainCalibrationDb(rawAdcPeak: Float, fallbackTrimDb: Int): Int {
    if (!rawAdcPeak.isFinite() || rawAdcPeak < 0.001f) return fallbackTrimDb.coerceIn(-20, 12)
    val pk = rawAdcPeak.coerceIn(0.001f, 4f)
    val db = 20.0 * kotlin.math.log10(pk.toDouble())
    val target = -6.0 - db
    val rounded = if (target >= 0.0) (target + 0.5).toInt() else (target - 0.5).toInt()
    return rounded.coerceIn(-20, 12)
}

/** Recommends a hardware input trim (`-20..+12 dB`) targeting `-6.0 dBFS` peak headroom. */
fun recommendInputTrimDb(peakLinear: Float, currentTrimDb: Int): Int {
    if (!peakLinear.isFinite() || peakLinear < 0.001f) return currentTrimDb.coerceIn(-20, 12)
    val pk = peakLinear.coerceIn(0.001f, 4f)
    val db = 20.0 * kotlin.math.log10(pk.toDouble())
    val delta = -6.0 - db
    val rounded = if (delta >= 0.0) (delta + 0.5).toInt() else (delta - 0.5).toInt()
    return (currentTrimDb + rounded).coerceIn(-20, 12)
}

data class Setlist(
    val name: String = "Setlist",
    val songCount: Int = 0,
    val songs: List<SongEntry> = List(32) { SongEntry() },
) {
    companion object {
        const val SETLIST_COUNT = 8
        const val MAX_SONGS = 32
    }
}
