// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import androidx.compose.ui.graphics.Color

object BlockCatalog {
    val SLOT_NAMES = listOf(
        "PRE", "WAH", "DST", "NAM", "AMP", "NR",
        "CAB", "EQ", "MOD", "DLY", "RVB", "VOL"
    )

    /** Returns true when a CAB block's procedural speaker/mic/room control is inapplicable because a User IR is loaded on that block instance. */
    fun isCabParamDisabledForIr(slot: Int, paramIdx: Int, irSlotVal: Float): Boolean =
        slot == 6 && irSlotVal.isFinite() && irSlotVal >= 0.5f && paramIdx in 6..12

    /** Returns true when the block is a Dynamics processor (PRE Comp model 0 or NR Gate). */
    fun isDynamicsEffect(slot: Int, effectId: Long): Boolean {
        if (effectId == 0xFFFFFFFFL) return false
        val model = (effectId and 0xFFFFL).toInt()
        return (slot == 0 && model == 0) || slot == 5
    }

    val STOMP_TARGET_LABELS = listOf(
        "None", "Block Bypass", "Amp Mix A/B", "Block Mode",
        "Tap Tempo", "Tuner", "Patch/Stomp", "Preset +", "Preset -", "Drum On/Off"
    )

    val STOMP_COLOR_NAMES = listOf(
        "Auto Cat", "Red", "Green", "Amber", "Blue", "Magenta", "Cyan"
    )

    fun slotColor(slot: Int): Color = when (slot.coerceIn(0, 11)) {
        0, 1, 5 -> Color(0xFFE8C547) // Amber (Comp/Wah/Gate)
        2 -> Color(0xFFF58220)       // Orange (Drive)
        3, 4 -> Color(0xFFE53935)    // Crimson (NAM/Amp)
        6 -> Color(0xFFD84339)       // Brick Red (Cab)
        7 -> Color(0xFF26A69A)       // Teal (EQ)
        8 -> Color(0xFF29B6F6)       // Cyan (Mod)
        9 -> Color(0xFF43D158)       // Green (Delay)
        10 -> Color(0xFFFF7043)      // Coral (Reverb)
        else -> Color(0xFF9CA3AF)    // Silver (Vol)
    }

    fun effectTitle(slot: Int, effectId: Long): String {
        if (effectId == 0xFFFFFFFFL) return "Empty"
        val model = (effectId and 0xFFFF).toInt()
        return when (slot.coerceIn(0, 11)) {
            0 -> "Comp #$model"
            1 -> listOf("Weeping Wah", "Brit 847 Wah", "Envelope Auto-Wah").getOrElse(model) { "Wah #$model" }
            2 -> listOf(
                "Green Skreamer 9", "Alley Rodent Dist", "Yellow Super OD-1", "Giant Pie Fuzz",
                "Golden Mythos OD", "Round Fuzz 69", "Tangerine Dist-1", "Iron Zone Metal",
                "Blue Box Preamp", "Obsessive Drive", "Green Skreamer 808", "Brit Blues Cracker",
                "Dawn Glory OD"
            ).getOrElse(model) { "Drive #$model" }
            3 -> if (model == 0) "NAM A2-Lite" else "User NAM #$model"
            4 -> listOf(
                "Californian Double Clean", "Brit Chime 30 Top", "Brit Stack 800",
                "Citrus Roar 120", "Solo Lead 100", "Dual Tread Ch1", "Dual Tread Ch2",
                "Dual Tread Ch3"
            ).getOrElse(model) { "Amp #$model" }
            5 -> "Noise Gate"
            6 -> if (model == 0) "Whitebox Cab / IR" else "User IR #$model"
            7 -> listOf(
                "3-Band EQ", "Tilt EQ", "Mid Boost EQ", "4-Band Parametric",
                "Dual Amp Mix A/B", "Sculpt 7G (Guitar 7-Band)", "LowSculpt 7B (Bass 7-Band)"
            ).getOrElse(model) { "Studio EQ #$model" }
            8 -> listOf(
                "Vintage Tri-Chorus", "Detune / Symphonic", "Optical Tremolo", "Thru-Zero Flanger",
                "Analog Phaser", "Harmonic Tremolo", "Rotary Speaker", "Red Bend Pitch Whammy"
            ).getOrElse(model) { "Mod #$model" }
            9 -> listOf("Digital Delay", "Analog BBD", "Tape Echo", "Ping-Pong", "Reverse Delay").getOrElse(model) { "Delay #$model" }
            10 -> listOf("Room", "Hall", "Plate", "Spring", "Shimmer").getOrElse(model) { "Reverb #$model" }
            11 -> "Master Vol"
            else -> "Block #$model"
        }
    }

    val WHAMMY_MODES = listOf(
        "+2 Oct", "+1 Oct", "+5th", "+4th", "-2nd", "-4th", "-5th", "-1 Oct",
        "-2 Oct", "Dive Bomb", "Harm m3/M3", "Harm +4/+5", "Harm -5/-4", "Harm -1/+1",
        "Detune Shallow", "Detune Deep"
    )

    val EXP_TARGETS = listOf(
        "Preset", "Wah Pos", "Vol Block", "Out Vol", "Amp Gain", "Delay Mix", "Off", "Whammy"
    )

    fun paramLabel(slot: Int, paramIdx: Int, effectId: Long = 0L): String = when (slot.coerceIn(0, 11)) {
        0 -> listOf("Threshold", "Ratio", "Attack", "Level").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        2 -> listOf("Gain", "Tone", "Level").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        3 -> mapOf(
            0 to "In Trim", 1 to "Output", 2 to "Bass", 3 to "Middle", 4 to "Treble",
            5 to "EQ", 6 to "NAM Slot", 7 to "Norm", 8 to "Gain", 9 to "In Cal", 10 to "Out Cal"
        )[paramIdx] ?: "Param ${paramIdx + 1}"
        4 -> listOf("Gain", "Bass", "Mid", "Treble", "Presence", "Master", "Load/Chan").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        6 -> listOf(
            "Level", "Low Cut", "High Cut", "IR Slot", "Phase", "Delay",
            "Cab Model", "Mic Model", "Mic Axis", "Mic Dist",
            "Room Mix", "Room Size", "Room Type"
        ).getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        7 -> when ((effectId and 0xFFFF).toInt()) {
            5 -> listOf("100Hz", "200Hz", "400Hz", "800Hz", "1.6k", "3.2k", "6.4k", "Level").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
            6 -> listOf("50Hz", "120Hz", "400Hz", "500Hz", "800Hz", "4.5k", "10k", "Level").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
            else -> listOf("Level", "Low", "Low-Mid", "High-Mid", "High").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        }
        8 -> if ((effectId and 0xFFFF).toInt() == 7) {
            listOf("Mix", "Pedal", "Mode", "Feel", "Heel/Toe").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        } else {
            listOf("Rate", "Depth", "Mix", "Feedback").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        }
        9 -> listOf("Time (ms)", "Feedback", "Mix", "Tone", "Subdiv").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        10 -> listOf("Decay", "Mix", "Pre-Delay", "Damp", "Tone").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        else -> listOf("Level", "Tone", "Mix", "Param 4").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
    }
}
