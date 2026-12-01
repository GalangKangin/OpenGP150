// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import androidx.compose.ui.graphics.Color

object BlockCatalog {
    val SLOT_NAMES = listOf(
        "PRE", "WAH", "DST", "NAM", "AMP", "NR",
        "CAB", "EQ", "MOD", "DLY", "RVB", "VOL"
    )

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
            1 -> "Wah #$model"
            2 -> listOf("TS-9 Overdrive", "Klon Centaur", "RAT Distortion", "Big Muff Fuzz", "Blues Driver").getOrElse(model) { "Drive #$model" }
            3 -> if (model == 0) "NAM A2-Lite" else "User NAM #$model"
            4 -> listOf("Twin Reverb AB763", "Vox AC30 Top Boost", "Marshall JCM800", "Orange OR120", "Soldano SLO-100", "Recto Ch1", "Recto Ch2", "Recto Ch3").getOrElse(model) { "Amp #$model" }
            5 -> "Noise Gate"
            6 -> if (model == 0) "2x12 Cabinet IR" else "User IR #$model"
            7 -> if (model == 4) "Dual Amp Mix A/B" else "Studio EQ #$model"
            8 -> listOf("Stereo Chorus", "Phaser", "Flanger", "Rotary", "Tremolo", "Vibrato").getOrElse(model) { "Mod #$model" }
            9 -> listOf("Digital Delay", "Analog BBD", "Tape Echo", "Ping-Pong", "Reverse Delay").getOrElse(model) { "Delay #$model" }
            10 -> listOf("Room", "Hall", "Plate", "Spring", "Shimmer").getOrElse(model) { "Reverb #$model" }
            11 -> "Master Vol"
            else -> "Block #$model"
        }
    }

    fun paramLabel(slot: Int, paramIdx: Int): String = when (slot.coerceIn(0, 11)) {
        0 -> listOf("Threshold", "Ratio", "Attack", "Level").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        2 -> listOf("Gain", "Tone", "Level").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        3 -> listOf("Drive", "Bass", "Mid", "Treble", "Level", "Noise Gate", "Model/Slot").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        4 -> listOf("Gain", "Bass", "Mid", "Treble", "Presence", "Master", "Load/Chan").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        6 -> listOf("Level", "Low Cut", "High Cut", "Air", "IR Slot").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        7 -> listOf("Level", "Low", "Low-Mid", "High-Mid", "High").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        8 -> listOf("Rate", "Depth", "Mix", "Feedback").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        9 -> listOf("Time (ms)", "Feedback", "Mix", "Tone", "Subdiv").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        10 -> listOf("Decay", "Mix", "Pre-Delay", "Damp", "Tone").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
        else -> listOf("Level", "Tone", "Mix", "Param 4").getOrElse(paramIdx) { "Param ${paramIdx + 1}" }
    }
}
