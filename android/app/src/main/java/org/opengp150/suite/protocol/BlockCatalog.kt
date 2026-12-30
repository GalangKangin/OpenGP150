// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import androidx.compose.ui.graphics.Color
import kotlin.math.roundToInt

data class ParamSpec(
    val idx: Int,
    val label: String,
    val min: Float,
    val max: Float,
    val step: Float = 0.1f,
    val unit: String = "",
    val isDiscrete: Boolean = false,
)

object BlockCatalog {
    const val EFFECT_ID_EMPTY: Long = 0xE4FF0000L
    const val CAT_EQ: Int = 7
    const val CAT_AMP_MIX: Int = 12
    const val CAT_USB_FX_LOOP: Int = 13
    const val CATEGORY_COUNT: Int = 14
    const val MAX_SLOT_PARAMS: Int = 18
    const val NAM_BANK: Int = 15
    const val CAB_IR_RES_PARAM_IDX: Int = 16
    const val USER_FX_SLOTS: Int = 8
    const val USER_FX_MODEL_BASE: Long = 0x0100L
    const val OGFX_FLAG_STEREO: Long = 1L
    const val OGFX_FLAG_NATIVE_ARM: Long = 2L
    const val OGFX_STATUS_FLAG_FAULTED: Long = 1L shl 31

    /** Valid user FX classification codes matching `opengp150-core/src/user_fx.rs`. */
    val USER_FX_CATEGORIES: List<Pair<Int, String>> = listOf(
        0 to "PRE",
        1 to "WAH",
        2 to "DST",
        4 to "AMP",
        5 to "NR",
        6 to "CAB",
        7 to "EQ",
        8 to "MOD",
        9 to "DLY",
        10 to "RVB",
        11 to "VOL",
        13 to "OTHR",
    )

    fun userFxCatNormalize(cat: Int): Int = when (cat) {
        0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 13 -> cat
        else -> 13
    }

    fun userFxCatChainIndex(cat: Int): Int = when (cat) {
        0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11 -> cat
        else -> 0
    }

    fun userFxCatShortName(cat: Int): String {
        val c = userFxCatNormalize(cat)
        return USER_FX_CATEGORIES.firstOrNull { it.first == c }?.second ?: "OTHR"
    }

    fun userFxEffectId(userCat: Int, slot: Int): Long {
        val chainCat = userFxCatChainIndex(userCat).toLong()
        val s = (slot and 0xFF).coerceIn(0, USER_FX_SLOTS - 1).toLong()
        return 0xE400_0000L or (chainCat shl 16) or USER_FX_MODEL_BASE or s
    }

    fun isUserFxId(effectId: Long): Boolean =
        (effectId and 0xFF00_FF00L) == 0xE400_0100L && (effectId and 0xFFL) < USER_FX_SLOTS.toLong()

    fun userFxSlotFromId(effectId: Long): Int? =
        if (isUserFxId(effectId)) (effectId and 0xFFL).toInt() else null

    const val EQ_PARA5: Int = 0
    const val EQ_GTR7: Int = 1
    const val EQ_BASS7: Int = 2
    const val EQ_TILT: Int = 3
    const val EQ_MID_BOOST: Int = 4

    val SLOT_NAMES = listOf(
        "PRE", "WAH", "DST", "NAM", "AMP", "NR",
        "CAB", "EQ", "MOD", "DLY", "RVB", "VOL"
    )

    val CATEGORY_NAMES = SLOT_NAMES + listOf("AMIX", "USB")

    val CAB_MODEL_NAMES = listOf(
        "Matched Cab", "4x12 Brit V-Cone", "4x12 Green Cone", "4x12 Oversized",
        "4x12 Citrus Heavy", "2x12 Cali Silver", "2x12 Cobalt Bell", "1x12 Tweed Pine"
    )

    val CAB_MIC_NAMES = listOf("Dyn 57", "Rib 121", "Cond 87", "Dyn 421")
    val CAB_MIC_TAGS = listOf("57", "121", "87", "421")

    fun categoryShortName(cat: Int): String = CATEGORY_NAMES.getOrElse(cat) { "BLK" }

    fun ampCabMatchParamIdx(model: Int): Int = when (model) {
        0, 1, 2, 4, 8, 9, 10, 11, 12, 13, 14, 15 -> 9
        3 -> 8
        else -> 10
    }

    fun matchedCabForAmp(ampModel: Int): Int = when (ampModel) {
        0 -> 1
        1, 8 -> 2
        2, 10 -> 3
        3 -> 4
        4, 11 -> 5
        else -> 6
    }

    val STOMP_TARGET_LABELS = listOf(
        "None", "Block Bypass", "Amp Mix A/B", "Block Mode",
        "Tap Tempo", "Tuner", "Patch/Stomp", "Preset +", "Preset -", "Drum On/Off",
        "Scene S1-S4", "Scene +", "Scene -", "Loop Rec/Ply", "Loop Stop",
        "Multi-Block", "A/B Swap", "Loop Clear"
    )

    val STOMP_COLOR_NAMES = listOf(
        "Auto Cat", "Red", "Green", "Amber", "Blue", "Magenta", "Cyan"
    )

    val WHAMMER_MODES = listOf(
        "+2 Oct", "+1 Oct", "+5th", "+4th", "-2nd", "-4th", "-5th", "-1 Oct",
        "-2 Oct", "Dive Bomb", "Harm m3/M3", "Harm +4/+5", "Harm -5/-4", "Harm -1/+1",
        "Detune Shallow", "Detune Deep"
    )

    val EXP_TARGETS = listOf(
        "Preset", "Wah Pos", "Vol Block", "Out Vol", "Amp Gain", "Delay Mix", "Off", "Whammer"
    )

    fun isEmptyEffect(effectId: Long): Boolean =
        effectId == EFFECT_ID_EMPTY || effectId == 0xFFFFFFFFL

    fun categoryFromId(fallbackSlot: Int, effectId: Long): Int {
        if ((effectId and 0xFF000000L) == 0xE4000000L) {
            val cat = ((effectId ushr 16) and 0xFFL).toInt()
            if (cat in 0 until CATEGORY_COUNT) return cat
        }
        return fallbackSlot.coerceIn(0, CATEGORY_COUNT - 1)
    }

    fun modelFromId(fallbackSlot: Int, effectId: Long): Int {
        val cat = categoryFromId(fallbackSlot, effectId)
        if (cat == 11 || cat == CAT_AMP_MIX || (effectId and 0xFF000000L) != 0xE4000000L) return 0
        val v = (effectId and 0xFFFFL).toInt()
        val m = if (v == 0) 0 else v - 1
        return m.coerceAtLeast(0)
    }

    fun effectIdForModel(cat: Int, model: Int): Long {
        val c = cat.coerceIn(0, CATEGORY_COUNT - 1)
        if (c == 11) return 0xE40B0000L
        return 0xE4000000L or (c.toLong() shl 16) or (model.coerceAtLeast(0).toLong() + 1L)
    }

    /** Returns true when a CAB block's built-in dual-mic/cab/room controls (`4..14`) are bypassed because a User IR is loaded. */
    fun isCabParamDisabledForIr(slotOrCat: Int, paramIdx: Int, irSlotVal: Float, effectId: Long = 0L): Boolean {
        val cat = if (effectId != 0L) categoryFromId(slotOrCat, effectId) else slotOrCat
        return cat == 6 && irSlotVal.isFinite() && irSlotVal >= 0.5f && paramIdx in 4..14
    }

    /** Returns true for NAM Presence (11) & Resonance (12) when Power Amp (10) is Off (< 0.5). */
    fun isNamPowerParamDisabled(slotOrCat: Int, paramIdx: Int, powerAmpVal: Float, effectId: Long = 0L): Boolean {
        val cat = if (effectId != 0L) categoryFromId(slotOrCat, effectId) else slotOrCat
        return cat == 3 && (!powerAmpVal.isFinite() || powerAmpVal < 0.5f) && (paramIdx == 11 || paramIdx == 12)
    }

    /** Returns true when the block is a Dynamics processor (PRE Comp model 0 or NR Gate). */
    fun isDynamicsEffect(slot: Int, effectId: Long): Boolean {
        if (isEmptyEffect(effectId)) return false
        val cat = categoryFromId(slot, effectId)
        val model = modelFromId(slot, effectId)
        return (cat == 0 && model == 0) || cat == 5
    }

    fun slotColor(slot: Int, effectId: Long = 0L): Color {
        if (effectId != 0L && isEmptyEffect(effectId)) return Color(0xFF4B5563)
        val cat = if (effectId != 0L) categoryFromId(slot, effectId) else slot.coerceIn(0, CATEGORY_COUNT - 1)
        return when (cat) {
            0, 1, 5 -> Color(0xFFE8C547) // Amber (Comp/Wah/Gate)
            2 -> Color(0xFFF58220)       // Orange (Drive)
            3, 4 -> Color(0xFFE53935)    // Crimson (NAM/Amp)
            6 -> Color(0xFFD84339)       // Brick Red (Cab)
            7 -> Color(0xFF26A69A)       // Teal (EQ)
            8 -> Color(0xFF29B6F6)       // Cyan (Mod)
            9 -> Color(0xFF43D158)       // Green (Delay)
            10 -> Color(0xFFFF7043)      // Coral (Reverb)
            CAT_AMP_MIX -> Color(0xFFEC407A) // Magenta (Amp Mix)
            CAT_USB_FX_LOOP -> Color(0xFF40E6D6) // Cyan (USB FX Loop)
            else -> Color(0xFF9CA3AF)    // Silver (Vol)
        }
    }

    fun categoryModels(cat: Int): List<String> = when (cat.coerceIn(0, CATEGORY_COUNT - 1)) {
        0 -> listOf(
            "Studio Compressor", "Clean Boost", "Treble Booster", "Octaver Up",
            "Poly Drop", "Acoustic Sim", "Pitch Shift", "Smart Harm", "EXP Pitch",
        )
        1 -> listOf("Cryer Wah", "Brit 847 Wah", "Envelope Auto-Wah")
        2 -> listOf(
            "Green Skreamer 9", "Black Rodent Dist", "Yellow Super OD-1", "Big Pie Fuzz",
            "Gold Centaurian OD", "69 Round Face Fuzz", "Tangerine DS-1", "Metal Zoner",
            "Blue Driver OD", "Obsessive Comp Drive", "Green Skreamer 808", "Brit Blues Cracker",
            "Dawn Glory OD"
        )
        3 -> listOf("NAM A2-Lite Loader")
        4 -> listOf(
            "Twin Cali Clean", "Brit Chime 30", "Brit Stack 800",
            "Citrus Roar 120", "Solo Lead 100", "Dual Tread Ch1", "Dual Tread Ch2",
            "Dual Tread Ch3", "Brit Dom 30", "Tweed 59", "Brit Plex 68",
            "US High 65", "Boutique ODS", "Studio Bass 15", "Tube Bass 300",
            "Acoustic Studio Pre"
        )
        5 -> listOf("Noise Gate", "Studio Expander")
        6 -> listOf("Whitebox Cab / IR")
        7 -> listOf(
            "5-Band Parametric EQ", "Sculpt 7G (Guitar 7-Band)",
            "LowSculpt 7B (Bass 7-Band)", "Tilt EQ", "Mid Boost EQ"
        )
        8 -> listOf(
            "Vintage Tri-Chorus", "Detune / Symphonic", "Optical Tremolo", "Thru-Zero Flanger",
            "Script Phase 90", "Harmonic Tremolo", "Rotary Speaker", "Red Whammer", "Micro Doubler"
        )
        9 -> listOf("Studio Digital Delay", "Bucket Brigade Analog", "Ping-Pong Dual", "Vintage Tape Echo", "Stereo Delay")
        10 -> listOf("Tight Room", "Concert Hall", "Studio Plate", "Spring Tank", "Shimmer FDN")
        CAT_AMP_MIX -> listOf("Dual Amp Mix A/B")
        CAT_USB_FX_LOOP -> listOf("USB FX Loop")
        else -> listOf("Master Volume")
    }

    fun effectTitle(slot: Int, effectId: Long): String {
        if (isEmptyEffect(effectId)) return "Empty"
        val ufx = userFxSlotFromId(effectId)
        if (ufx != null) return "Custom FX #${ufx + 1}"
        val cat = categoryFromId(slot, effectId)
        val model = modelFromId(slot, effectId)
        return categoryModels(cat).getOrElse(model) { "${categoryShortName(cat)} #$model" }
    }

    fun paramLabel(slot: Int, paramIdx: Int, effectId: Long = 0L): String =
        paramSpecs(slot, effectId).firstOrNull { it.idx == paramIdx }?.label
            ?: "Param ${paramIdx + 1}"

    /** Exact physical parameter ranges & units matching `opengp150-core/src/lib.rs` across all 12 categories. */
    fun paramSpecs(slot: Int, effectId: Long): List<ParamSpec> {
        if (isEmptyEffect(effectId)) return emptyList()
        val cat = categoryFromId(slot, effectId)
        val model = modelFromId(slot, effectId)
        return when (cat) {
            0 -> when (model) {
                0 -> listOf(
                    ParamSpec(0, "Thresh", -48f, 0f, 0.1f, "dB"),
                    ParamSpec(1, "Ratio", 1.5f, 20f, 0.1f, ":1"),
                    ParamSpec(2, "Attack", 0.5f, 100f, 0.5f, "ms"),
                    ParamSpec(3, "Release", 10f, 1000f, 5f, "ms"),
                    ParamSpec(4, "Makeup", 0f, 24f, 0.1f, "dB"),
                    ParamSpec(5, "SC HPF", 20f, 250f, 1f, "Hz"),
                    ParamSpec(6, "Mix", 0f, 100f, 0.1f, "%"),
                    ParamSpec(7, "Mode", 0f, 2f, 1f, "", true),
                    ParamSpec(8, "AllBtn", 0f, 1f, 1f, "", true),
                )
                4 -> listOf(
                    ParamSpec(0, "Drop", 0f, 12f, 1f, "st", true),
                    ParamSpec(1, "Mix", 0f, 100f, 1f, "%"),
                    ParamSpec(2, "Tracking", 0f, 1f, 1f, "", true),
                    ParamSpec(3, "Level", 0f, 100f, 1f, "%"),
                )
                6 -> listOf(
                    ParamSpec(0, "Semitones", -24f, 24f, 1f, "st"),
                    ParamSpec(1, "Detune", -50f, 50f, 1f, "ct"),
                    ParamSpec(2, "Mix", 0f, 100f, 1f, "%"),
                    ParamSpec(3, "Tone", 0f, 100f, 1f, "%"),
                    ParamSpec(4, "Track", 0f, 1f, 1f, "", true),
                    ParamSpec(5, "Level", 0f, 100f, 1f, "%"),
                )
                7 -> listOf(
                    ParamSpec(0, "Key", 0f, 11f, 1f, "", true),
                    ParamSpec(1, "Scale", 0f, 5f, 1f, "", true),
                    ParamSpec(2, "Interval", 0f, 9f, 1f, "", true),
                    ParamSpec(3, "Mix", 0f, 100f, 1f, "%"),
                    ParamSpec(4, "Tone", 0f, 100f, 1f, "%"),
                    ParamSpec(5, "Level", 0f, 100f, 1f, "%"),
                )
                8 -> listOf(
                    ParamSpec(0, "Sweep", 0f, 100f, 1f, "%"),
                    ParamSpec(1, "Heel", -24f, 24f, 1f, "st"),
                    ParamSpec(2, "Toe", -24f, 24f, 1f, "st"),
                    ParamSpec(3, "Preset", 0f, 5f, 1f, "", true),
                    ParamSpec(4, "Mix", 0f, 100f, 1f, "%"),
                    ParamSpec(5, "Level", 0f, 100f, 1f, "%"),
                )
                else -> listOf(
                    ParamSpec(0, "Drive", 0f, 100f, 0.1f, "%"),
                    ParamSpec(1, "Level", 0f, 100f, 0.1f, "%"),
                    ParamSpec(2, "Voicing", 0f, 2f, 1f, "", true),
                    ParamSpec(3, "Rail/Sw", 0f, 1f, 1f, "", true),
                )
            }
            1 -> if (model == 2) listOf(
                ParamSpec(0, "Sens", 0f, 100f, 0.1f, "%"),
                ParamSpec(1, "Q", 0f, 100f, 0.1f, "%"),
                ParamSpec(2, "Level", 0f, 100f, 0.1f, "%"),
                ParamSpec(3, "Decay", 10f, 500f, 5f, "ms"),
                ParamSpec(4, "Dir", 0f, 1f, 1f, "", true),
                ParamSpec(5, "Filter", 0f, 1f, 1f, "", true),
            ) else listOf(
                ParamSpec(0, "Position", 0f, 100f, 0.1f, "%"),
                ParamSpec(1, "Q", 0f, 100f, 0.1f, "%"),
                ParamSpec(2, "Level", 0f, 100f, 0.1f, "%"),
                ParamSpec(3, "Inductor", 0f, 2f, 1f, "", true),
            )
            2 -> buildList {
                add(ParamSpec(0, "Drive", 0f, 100f, 0.1f, "%"))
                add(ParamSpec(1, "Tone", 0f, 100f, 0.1f, "%"))
                add(ParamSpec(2, "Level", 0f, 100f, 0.1f, "%"))
                if (model == 7) {
                    add(ParamSpec(3, "Low", 0f, 100f, 0.1f, "%"))
                    add(ParamSpec(4, "Mid", 0f, 100f, 0.1f, "%"))
                    add(ParamSpec(5, "Mid Freq", 200f, 5000f, 25f, "Hz"))
                } else {
                    add(ParamSpec(3, "Switch 1", 0f, if (model in listOf(1, 6, 9)) 2f else 1f, 1f, "", true))
                    if (model != 6) add(ParamSpec(4, "Switch 2", 0f, if (model == 8) 2f else 1f, 1f, "", true))
                }
            }
            3 -> listOf(
                ParamSpec(8, "Gain", 0f, 10f, 0.1f, ""),
                ParamSpec(1, "Output", -24f, 12f, 1f, "dB"),
                ParamSpec(2, "Bass", 0f, 10f, 0.1f, ""),
                ParamSpec(3, "Middle", 0f, 10f, 0.1f, ""),
                ParamSpec(4, "Treble", 0f, 10f, 0.1f, ""),
                ParamSpec(5, "EQ", 0f, 1f, 1f, "", true),
                ParamSpec(6, "NAM Slot", 1f, NAM_BANK.toFloat(), 1f, "", true),
                ParamSpec(7, "Norm", 0f, 1f, 1f, "", true),
                ParamSpec(9, "In Cal", -20f, 24f, 1f, "dBu"),
                ParamSpec(10, "Power Amp", 0f, 4f, 1f, "", true),
                ParamSpec(11, "Presence", 0f, 10f, 0.1f, ""),
                ParamSpec(12, "Resonance", 0f, 10f, 0.1f, ""),
            )
            4 -> when (model) {
                8 -> listOf(
                    ParamSpec(0, "Gain", 0f, 100f, 1f, ""),
                    ParamSpec(1, "Master", 0f, 100f, 1f, ""),
                    ParamSpec(2, "Bass", 0f, 100f, 1f, ""),
                    ParamSpec(3, "Middle", 0f, 100f, 1f, ""),
                    ParamSpec(4, "Treble", 0f, 100f, 1f, ""),
                    ParamSpec(5, "Tone Cut", 0f, 100f, 1f, ""),
                    ParamSpec(6, "Channel", 0f, 1f, 1f, "", true),
                    ParamSpec(7, "Bright", 0f, 1f, 1f, "", true),
                    ParamSpec(8, "Rectifier", 0f, 1f, 1f, "", true),
                    ParamSpec(9, "Cab Match", 0f, 1f, 1f, "", true),
                    ParamSpec(11, "Output", -18f, 12f, 0.5f, "dB"),
                )
                9 -> listOf(
                    ParamSpec(0, "Gain", 0f, 100f, 1f, ""),
                    ParamSpec(1, "Master", 0f, 100f, 1f, ""),
                    ParamSpec(2, "Bass", 0f, 100f, 1f, ""),
                    ParamSpec(3, "Middle", 0f, 100f, 1f, ""),
                    ParamSpec(4, "Treble", 0f, 100f, 1f, ""),
                    ParamSpec(5, "Presence", 0f, 100f, 1f, ""),
                    ParamSpec(6, "Input", 0f, 1f, 1f, "", true),
                    ParamSpec(7, "Bright", 0f, 1f, 1f, "", true),
                    ParamSpec(8, "Rectifier", 0f, 1f, 1f, "", true),
                    ParamSpec(9, "Cab Match", 0f, 1f, 1f, "", true),
                    ParamSpec(11, "Output", -18f, 12f, 0.5f, "dB"),
                )
                10 -> listOf(
                    ParamSpec(0, "Gain", 0f, 100f, 1f, ""),
                    ParamSpec(1, "Master", 0f, 100f, 1f, ""),
                    ParamSpec(2, "Bass", 0f, 100f, 1f, ""),
                    ParamSpec(3, "Middle", 0f, 100f, 1f, ""),
                    ParamSpec(4, "Treble", 0f, 100f, 1f, ""),
                    ParamSpec(5, "Presence", 0f, 100f, 1f, ""),
                    ParamSpec(6, "Input", 0f, 2f, 1f, "", true),
                    ParamSpec(7, "BrightCap", 0f, 1f, 1f, "", true),
                    ParamSpec(8, "Boost", 0f, 1f, 1f, "", true),
                    ParamSpec(9, "Cab Match", 0f, 1f, 1f, "", true),
                    ParamSpec(11, "Output", -18f, 12f, 0.5f, "dB"),
                )
                11 -> listOf(
                    ParamSpec(0, "Gain", 0f, 100f, 1f, ""),
                    ParamSpec(1, "Master", 0f, 100f, 1f, ""),
                    ParamSpec(2, "Bass", 0f, 100f, 1f, ""),
                    ParamSpec(3, "Middle", 0f, 100f, 1f, ""),
                    ParamSpec(4, "Treble", 0f, 100f, 1f, ""),
                    ParamSpec(5, "Presence", 0f, 100f, 1f, ""),
                    ParamSpec(6, "Resonance", 0f, 100f, 1f, "%"),
                    ParamSpec(7, "Bright", 0f, 1f, 1f, "", true),
                    ParamSpec(8, "Tight", 0f, 1f, 1f, "", true),
                    ParamSpec(9, "Cab Match", 0f, 1f, 1f, "", true),
                    ParamSpec(11, "Output", -18f, 12f, 0.5f, "dB"),
                )
                12 -> listOf(
                    ParamSpec(0, "Gain", 0f, 100f, 1f, ""),
                    ParamSpec(1, "Master", 0f, 100f, 1f, ""),
                    ParamSpec(2, "Bass", 0f, 100f, 1f, ""),
                    ParamSpec(3, "Middle", 0f, 100f, 1f, ""),
                    ParamSpec(4, "Treble", 0f, 100f, 1f, ""),
                    ParamSpec(5, "Presence", 0f, 100f, 1f, ""),
                    ParamSpec(6, "Mode", 0f, 1f, 1f, "", true),
                    ParamSpec(7, "Bright", 0f, 1f, 1f, "", true),
                    ParamSpec(8, "MidBoost", 0f, 1f, 1f, "", true),
                    ParamSpec(9, "Cab Match", 0f, 1f, 1f, "", true),
                    ParamSpec(11, "Output", -18f, 12f, 0.5f, "dB"),
                )
                13, 14 -> listOf(
                    ParamSpec(0, "Gain", 0f, 100f, 1f, ""),
                    ParamSpec(1, "Master", 0f, 100f, 1f, ""),
                    ParamSpec(2, "Bass", 0f, 100f, 1f, ""),
                    ParamSpec(3, "Middle", 0f, 100f, 1f, ""),
                    ParamSpec(4, "Treble", 0f, 100f, 1f, ""),
                    ParamSpec(5, "Presence", 0f, 100f, 1f, ""),
                    ParamSpec(6, "Mid Shift", 0f, 4f, 1f, "", true),
                    ParamSpec(7, "Ultra-Lo", 0f, 1f, 1f, "", true),
                    ParamSpec(8, "Ultra-Hi", 0f, 1f, 1f, "", true),
                    ParamSpec(9, "Cab Match", 0f, 1f, 1f, "", true),
                    ParamSpec(11, "Output", -18f, 12f, 0.5f, "dB"),
                )
                15 -> listOf(
                    ParamSpec(0, "Gain", 0f, 100f, 1f, ""),
                    ParamSpec(1, "Master", 0f, 100f, 1f, ""),
                    ParamSpec(2, "Body", 0f, 100f, 1f, ""),
                    ParamSpec(3, "NotchFrq", 0f, 100f, 1f, "%"),
                    ParamSpec(4, "Air", 0f, 100f, 1f, ""),
                    ParamSpec(5, "NotchDpt", 0f, 100f, 1f, "%"),
                    ParamSpec(6, "Comp", 0f, 100f, 1f, "%"),
                    ParamSpec(7, "Phase", 0f, 1f, 1f, "", true),
                    ParamSpec(8, "LowCut80", 0f, 1f, 1f, "", true),
                    ParamSpec(9, "Cab Match", 0f, 1f, 1f, "", true),
                    ParamSpec(11, "Output", -18f, 12f, 0.5f, "dB"),
                )
                else -> buildList {
                    add(ParamSpec(0, "Gain", 0f, 100f, 0.1f, ""))
                    add(ParamSpec(1, "Master", 0f, 100f, 0.1f, ""))
                    add(ParamSpec(2, "Bass", 0f, 100f, 0.1f, ""))
                    add(ParamSpec(3, "Middle", 0f, 100f, 0.1f, ""))
                    add(ParamSpec(4, "Treble", 0f, 100f, 0.1f, ""))
                    add(ParamSpec(5, if (model == 1) "Tone Cut" else if (model == 3) "HF Drive" else "Presence", 0f, 100f, 0.1f, ""))
                    add(ParamSpec(6, if (model == 3) "FAC" else "Channel", 0f, if (model == 3) 5f else if (model in listOf(4, 6, 7)) 2f else 1f, 1f, "", true))
                    add(ParamSpec(7, if (model >= 5) "Rectifier" else "Bright", 0f, 1f, 1f, "", true))
                    if (model != 3) {
                        add(ParamSpec(8, if (model == 4) "Depth" else if (model >= 5) "Tubes" else "Sw 2", 0f, if (model == 4) 100f else 1f, if (model == 4) 0.1f else 1f, if (model == 4) "%" else "", model != 4))
                        add(ParamSpec(9, if (model >= 5) "Power" else "Cab Match", 0f, 1f, 1f, "", true))
                        if (model >= 5) add(ParamSpec(10, "Cab Match", 0f, 1f, 1f, "", true))
                    } else {
                        add(ParamSpec(8, "Cab Match", 0f, 1f, 1f, "", true))
                    }
                    add(ParamSpec(11, "Output", -18f, 12f, 0.5f, "dB"))
                }
            }
            5 -> listOf(
                ParamSpec(0, "Thresh", -80f, -10f, 0.1f, "dB"),
                ParamSpec(1, "Decay", 5f, 500f, 5f, "ms"),
                ParamSpec(2, "Hysteresis", 0f, 18f, 0.1f, "dB"),
                ParamSpec(3, "Attack", 0f, 1f, 1f, "", true),
                ParamSpec(4, "Range", -80f, -6f, 0.1f, "dB"),
            )
            6 -> listOf(
                ParamSpec(15, "Mode", 0f, 1f, 1f, "", true),
                ParamSpec(3, "IR Slot", 0f, 10f, 1f, "", true),
                ParamSpec(16, "IR Res", 0f, 2f, 1f, "", true),
                ParamSpec(6, "Cab Model", 0f, 7f, 1f, "", true),
                ParamSpec(7, "Mic A Type", 0f, 3f, 1f, "", true),
                ParamSpec(4, "Mic A Vol", 0f, 100f, 0.1f, "%"),
                ParamSpec(8, "Mic A Pos", 0f, 100f, 0.1f, "%"),
                ParamSpec(9, "Mic A Dist", 0f, 100f, 0.1f, "%"),
                ParamSpec(10, "Mic B Type", 0f, 3f, 1f, "", true),
                ParamSpec(5, "Mic B Vol", 0f, 100f, 0.1f, "%"),
                ParamSpec(11, "Mic B Pos", 0f, 100f, 0.1f, "%"),
                ParamSpec(12, "Mic B Dist", 0f, 100f, 0.1f, "%"),
                ParamSpec(13, "Mic Flags", 0f, 7f, 1f, "", true),
                ParamSpec(14, "Room Mix", 0f, 100f, 1f, "%"),
                ParamSpec(0, "Level", 0f, 100f, 0.1f, "%"),
                ParamSpec(1, "Lo Cut", 20f, 2000f, 10f, "Hz"),
                ParamSpec(2, "Hi Cut", 2000f, 20000f, 100f, "Hz"),
            )
            7 -> when (model) {
                EQ_PARA5 -> listOf(
                    ParamSpec(0, "Lo Cut", 20f, 500f, 5f, "Hz"),
                    ParamSpec(1, "B1 Freq", 30f, 400f, 5f, "Hz"),
                    ParamSpec(2, "B1 Gain", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(3, "B1 Q", 0.3f, 10f, 0.1f, ""),
                    ParamSpec(4, "B2 Freq", 100f, 1200f, 10f, "Hz"),
                    ParamSpec(5, "B2 Gain", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(6, "B2 Q", 0.3f, 10f, 0.1f, ""),
                    ParamSpec(7, "B3 Freq", 250f, 4000f, 20f, "Hz"),
                    ParamSpec(8, "B3 Gain", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(9, "B3 Q", 0.3f, 10f, 0.1f, ""),
                    ParamSpec(10, "B4 Freq", 800f, 8000f, 50f, "Hz"),
                    ParamSpec(11, "B4 Gain", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(12, "B4 Q", 0.3f, 10f, 0.1f, ""),
                    ParamSpec(13, "B5 Freq", 2000f, 16000f, 100f, "Hz"),
                    ParamSpec(14, "B5 Gain", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(15, "B5 Q", 0.3f, 10f, 0.1f, ""),
                    ParamSpec(16, "Hi Cut", 2000f, 20000f, 100f, "Hz"),
                    ParamSpec(17, "Level", -15f, 15f, 0.1f, "dB"),
                )
                EQ_GTR7 -> listOf(
                    ParamSpec(0, "100Hz", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(1, "200Hz", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(2, "400Hz", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(3, "800Hz", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(4, "1.6k", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(5, "3.2k", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(6, "6.4k", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(7, "Level", -15f, 15f, 0.1f, "dB"),
                )
                EQ_BASS7 -> listOf(
                    ParamSpec(0, "50Hz", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(1, "120Hz", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(2, "400Hz", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(3, "500Hz", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(4, "800Hz", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(5, "4.5k", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(6, "10k", -15f, 15f, 0.1f, "dB"),
                    ParamSpec(7, "Level", -15f, 15f, 0.1f, "dB"),
                )
                else -> listOf(
                    ParamSpec(0, "Bass", 0f, 100f, 0.1f, ""),
                    ParamSpec(1, "Middle", 0f, 100f, 0.1f, ""),
                    ParamSpec(2, "Treble", 0f, 100f, 0.1f, ""),
                    ParamSpec(3, "Voicing", 0f, 1f, 1f, "", true),
                )
            }
            8 -> if (model == 7) listOf(
                ParamSpec(0, "Mix", 0f, 100f, 0.1f, "%"),
                ParamSpec(1, "Pedal", 0f, 100f, 0.1f, "%"),
                ParamSpec(2, "Mode", 0f, 15f, 1f, "", true),
                ParamSpec(3, "Feel", 0f, 1f, 1f, "", true),
                ParamSpec(4, "Heel/Toe", 0f, 1f, 1f, "", true),
                ParamSpec(15, "Out Mode", 0f, 1f, 1f, "", true),
            ) else buildList {
                add(ParamSpec(0, "Mix", 0f, 100f, 0.1f, "%"))
                add(ParamSpec(1, if (model == 6) "FastHz" else "Rate", 0.05f, 10f, 0.05f, "Hz"))
                add(ParamSpec(2, if (model == 1) "Detune" else "Depth", 0f, 100f, 0.1f, "%"))
                if (model in listOf(0, 1, 3)) add(ParamSpec(3, "PreDly", 0f, 30f, 0.1f, "ms"))
                if (model in listOf(3, 4)) add(ParamSpec(4, "Regen", -95f, 95f, 0.1f, "%"))
                add(ParamSpec(5, "Tone", 800f, 20000f, 100f, "Hz"))
                add(ParamSpec(6, "Spread", 0f, 180f, 1f, "deg"))
                add(ParamSpec(15, "Out Mode", 0f, 1f, 1f, "", true))
            }
            9 -> if (model == 4) listOf(
                ParamSpec(0, "Mix", 0f, 100f, 0.1f, "%"),
                ParamSpec(1, "Feedback", 0f, 95f, 0.1f, "%"),
                ParamSpec(2, "Time L", 20f, 1500f, 0.1f, "ms"),
                ParamSpec(3, "Sync", 0f, 6f, 1f, "", true),
                ParamSpec(4, "Time R", 20f, 1500f, 0.1f, "ms"),
                ParamSpec(5, "Hi Cut", 1000f, 16000f, 100f, "Hz"),
                ParamSpec(6, "Mod Rate", 0.1f, 5f, 0.1f, "Hz"),
                ParamSpec(7, "Mod Dpth", 0f, 100f, 0.1f, "%"),
                ParamSpec(8, "Cross Fb", 0f, 80f, 0.1f, "%"),
                ParamSpec(10, "Trails", 0f, 1f, 1f, "", true),
            ) else listOf(
                ParamSpec(0, "Mix", 0f, 100f, 0.1f, "%"),
                ParamSpec(1, "Feedback", 0f, 100f, 0.1f, "%"),
                ParamSpec(2, "Time", 1f, 2000f, 5f, "ms"),
                ParamSpec(3, "Sync", 0f, 6f, 1f, "", true),
                ParamSpec(4, "Lo Cut", 20f, 1000f, 10f, "Hz"),
                ParamSpec(5, "Hi Cut", 800f, 20000f, 100f, "Hz"),
                ParamSpec(6, "Mod Rate", 0.1f, 6f, 0.1f, "Hz"),
                ParamSpec(7, "Mod Depth", 0f, 100f, 0.1f, "%"),
                ParamSpec(8, "Drive", 0f, 100f, 0.1f, "%"),
                ParamSpec(9, "Spread", 0f, 100f, 0.1f, "%"),
                ParamSpec(10, "Trails", 0f, 1f, 1f, "", true),
            )
            10 -> buildList {
                add(ParamSpec(0, "Mix", 0f, 100f, 0.1f, "%"))
                add(ParamSpec(1, "Decay", 100f, 20000f, 50f, "ms"))
                add(ParamSpec(2, "PreDly", 0f, 250f, 0.5f, "ms"))
                add(ParamSpec(3, "Damping", 500f, 16000f, 100f, "Hz"))
                add(ParamSpec(4, "Diffusion", 0f, 100f, 0.1f, "%"))
                add(ParamSpec(5, "Mod Rate", 0.1f, 5f, 0.1f, "Hz"))
                add(ParamSpec(6, "Mod Depth", 0f, 100f, 0.1f, "%"))
                add(ParamSpec(7, "Lo Cut", 20f, 600f, 5f, "Hz"))
                add(ParamSpec(8, "Hi Cut", 1000f, 20000f, 100f, "Hz"))
                add(ParamSpec(9, "Trails", 0f, 1f, 1f, "", true))
                if (model == 3) add(ParamSpec(10, "Drip", 0f, 100f, 0.1f, "%"))
                if (model == 4) add(ParamSpec(10, "Shimmer", 0f, 100f, 0.1f, "%"))
                add(ParamSpec(15, "Out Mode", 0f, 1f, 1f, "", true))
            }
            CAT_AMP_MIX -> listOf(
                ParamSpec(0, "Src A", 0f, (7 + NAM_BANK).toFloat(), 1f, "", true),
                ParamSpec(1, "Gain A", 0f, 100f, 0.1f, "%"),
                ParamSpec(2, "Level A", 0f, 100f, 0.1f, "%"),
                ParamSpec(3, "Bass A", 0f, 100f, 0.1f, "%"),
                ParamSpec(4, "Mid A", 0f, 100f, 0.1f, "%"),
                ParamSpec(5, "Treb A", 0f, 100f, 0.1f, "%"),
                ParamSpec(6, "Src B", 0f, (7 + NAM_BANK).toFloat(), 1f, "", true),
                ParamSpec(7, "Gain B", 0f, 100f, 0.1f, "%"),
                ParamSpec(8, "Level B", 0f, 100f, 0.1f, "%"),
                ParamSpec(9, "Bass B", 0f, 100f, 0.1f, "%"),
                ParamSpec(10, "Mid B", 0f, 100f, 0.1f, "%"),
                ParamSpec(11, "Treb B", 0f, 100f, 0.1f, "%"),
                ParamSpec(12, "Mix", 0f, 100f, 0.1f, "%"),
                ParamSpec(13, "Align B", 0f, 5f, 0.05f, "ms"),
                ParamSpec(14, "Phs/Rte", 0f, 3f, 1f, "", true),
                ParamSpec(15, "Routing", 0f, 1f, 1f, "", true),
            )
            CAT_USB_FX_LOOP -> listOf(
                ParamSpec(0, "Send", -30f, 12f, 0.5f, "dB"),
                ParamSpec(1, "Return", -30f, 12f, 0.5f, "dB"),
            )
            else -> listOf(
                ParamSpec(0, "Volume", 0f, 100f, 0.1f, "%"),
                ParamSpec(1, "Min Vol", 0f, 100f, 0.1f, "%"),
                ParamSpec(2, "Taper", 0f, 1f, 1f, "", true),
            )
        }
    }

    fun formatValue(spec: ParamSpec, value: Float, cat: Int = 0): String {
        val v = if (value.isFinite()) value.coerceIn(spec.min, spec.max) else spec.min
        if (spec.isDiscrete) {
            if (cat == 6 && spec.idx == 16) {
                return when (kotlin.math.round(v).toInt()) {
                    0 -> "512"
                    2 -> "2048"
                    else -> "1024"
                }
            }
            if (cat == 0 && spec.label == "Drop") {
                val idx = kotlin.math.round(v).toInt()
                return if (idx >= 12) "Oct+Dry" else "-${idx + 1} st"
            }
            if (cat == 0 && spec.label == "Tracking") {
                return if (v >= 0.5f) "Smooth" else "Fast"
            }
            if (cat == 0 && spec.label == "Track") {
                return if (v >= 0.5f) "Poly" else "Mono"
            }
            if (cat == 0 && spec.label == "Key") {
                return listOf("C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B").getOrElse(v.roundToInt()) { "C" }
            }
            if (cat == 0 && spec.label == "Scale") {
                return listOf("Major", "Minor", "Dorian", "Mixo", "HMin", "Penta").getOrElse(v.roundToInt()) { "Major" }
            }
            if (cat == 0 && spec.label == "Interval") {
                return listOf("-Oct", "-6th", "-5th", "-4th", "-3rd", "+3rd", "+4th", "+5th", "+6th", "+Oct").getOrElse(v.roundToInt()) { "+3rd" }
            }
            if (cat == 0 && spec.label == "Preset") {
                return listOf("Custom", "0>+12", "0>+24", "0>-12", "0>-24", "0>+7").getOrElse(v.roundToInt()) { "Custom" }
            }
            if (cat == 4 && spec.label == "Input" && spec.max >= 2f) {
                return listOf("JUMPR", "BRIGHT", "NORM").getOrElse(v.roundToInt()) { "JUMPR" }
            }
            if (cat == 4 && spec.label == "Input" && spec.max == 1f) {
                return if (v >= 0.5f) "NORMAL" else "BRIGHT"
            }
            if (cat == 4 && spec.label == "Mid Shift") {
                return listOf("220Hz", "450Hz", "800Hz", "1.6kHz", "3.0kHz").getOrElse(v.roundToInt()) { "800Hz" }
            }
            if (cat == 4 && spec.label == "Mode") {
                return if (v >= 0.5f) "OD" else "CLEAN"
            }
            if (cat == 4 && spec.label == "Phase") {
                return if (v >= 0.5f) "180°" else "0°"
            }
            if (cat == 4 && spec.label == "Rectifier") {
                return if (v >= 0.5f) "Tube" else "Silicon"
            }
            val i = v.roundToInt()
            return when {
                cat == CAT_AMP_MIX && spec.idx == 15 -> if (i >= 1) "Series A->B" else "Parallel"
                spec.max == 1f && (cat == 6 || cat == 8 || cat == 10) && spec.idx == 15 -> if (i >= 1) "Stereo" else "Mono"
                spec.max == 1f -> if (i >= 1) "ON" else "OFF"
                cat == 9 && spec.idx == 3 -> listOf("Off", "1/4", "1/8D", "1/8", "1/4T", "1/16", "1/2").getOrElse(i) { "#$i" }
                cat == 6 && spec.idx == 3 -> if (i == 0) "Whitebox Cab" else "User IR #$i"
                cat == 6 && spec.idx == 6 -> CAB_MODEL_NAMES.getOrElse(i) { "#$i" }
                cat == 6 && (spec.idx == 7 || spec.idx == 10) -> CAB_MIC_NAMES.getOrElse(i) { "Dyn 57" }
                cat == 6 && spec.idx == 13 -> {
                    val ax = if ((i and 1) != 0 || (i and 2) != 0) "45°" else "0°"
                    if ((i and 4) != 0) "$ax · 180°" else ax
                }
                cat == CAT_AMP_MIX && (spec.idx == 0 || spec.idx == 6) -> {
                    if (i < 8) categoryModels(4).getOrElse(i) { "Amp #$i" } else "User NAM #${i - 7}"
                }
                cat == CAT_AMP_MIX && spec.idx == 14 -> {
                    val rte = if ((i and 2) != 0) "Stereo" else "Mono"
                    if ((i and 1) != 0) "$rte · 180°" else rte
                }
                cat == 3 && spec.idx == 6 -> "NAM #${i.coerceAtLeast(1)}"
                cat == 3 && spec.idx == 10 -> when (i) {
                    1 -> "6L6"
                    2 -> "EL34"
                    3 -> "EL84"
                    4 -> "KT88"
                    else -> "Off"
                }
                else -> "#$i"
            }
        }
        if (spec.unit == "dB" && spec.min <= -23.95f && spec.min >= -24.05f && spec.max > 0f && v <= -23.95f) {
            return "Mute"
        }
        return when {
            spec.step >= 5f -> "${v.roundToInt()} ${spec.unit}".trim()
            spec.step < 0.09f -> "${"%.2f".format(v)} ${spec.unit}".trim()
            else -> "${"%.1f".format(v)} ${spec.unit}".trim()
        }
    }
}
