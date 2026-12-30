// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.opengp150.suite.protocol.WhiteboxCatalog

private data class GuideModelEntry(
    val name: String,
    val category: String,
    val topology: String,
    val character: String,
    val bestFor: String,
)

private val QUICK_GUIDE_CATALOG: List<GuideModelEntry> = buildList {
    WhiteboxCatalog.BUILTIN_AMPS.forEach { m ->
        val charDesc = when (m.id) {
            0 -> "High-headroom dual-6L6 clean sparkle, scooped passive TMB, glassy top end."
            1 -> "Bright chimey EL84 Class-A response with interactive Tone Cut."
            2 -> "Punchy upper-mid British crunch with tight cathode-follower bark."
            3 -> "Thick warm sludge-to-roar mids with 6-position FAC low-end shaping."
            4 -> "Tight articulated high-gain lead with cold-clipper harmonics and Depth."
            5 -> "Clean/pushed platform with bold or spongy power-supply feel."
            6 -> "Wide vintage-to-modern high-gain saturation with 3-mode voicing."
            7 -> "Aggressive fast-tracking modern high gain with tight low end."
            8 -> "Sweet edge-of-breakup EL84 clean with focused lows and soft sag."
            9 -> "Warm mid-forward tweed bloom with pronounced tube-rectifier compression."
            10 -> "Touch-sensitive non-master crunch with jumpered bright/normal blend."
            11 -> "Tight 5-stage cascaded high-gain lead built for detuned clarity."
            12 -> "Smooth liquid overdrive-special voicing with vocal mid boost."
            13 -> "Warm studio tube bass tone with Baxandall EQ and Ultra-Lo/Hi switches."
            14 -> "High-headroom 300W bass head with punchy 6550/KT88 power saturation."
            else -> "Clean acoustic preamp with body resonance EQ, notch filter, and air sheen."
        }
        val useCase = when (m.category.label) {
            "Clean" -> "Rhythm, ambient chords, pedal platform"
            "Crunch" -> "Classic rock, blues-rock, dynamic edge"
            "High Gain" -> "Modern rock, tight rhythm, singing leads"
            "Bass" -> "Electric bass DI, warm studio punch"
            else -> "Acoustic-electric piezo or mic DI"
        }
        add(GuideModelEntry(m.fullName, m.category.label, "${m.shortName} · ${m.oversample}", charDesc, useCase))
    }
    add(GuideModelEntry("Pitch Shift", "Pitch", "PRE · Dual-window Hann/WSOLA", "Clean chromatic shift (-24..+24 st) with fine detune and Mono/Poly tracking.", "Drop tuning, octaves, thick chorus detune"))
    add(GuideModelEntry("Smart Harm", "Pitch", "PRE · YIN pitch tracker + shifter", "Key/scale-locked diatonic harmony (-Oct..+Oct) tracking single-note lines.", "Dual-guitar leads, melodic hooks"))
    add(GuideModelEntry("EXP Pitch", "Pitch", "PRE · Smoothed expression shifter", "Zipper-free real-time sweep between Heel and Toe intervals with 5 presets.", "Whammy swells, dive-bombs, pedal steel"))
    add(GuideModelEntry("Poly Drop", "Pitch", "PRE · Polyphonic pitch shifter", "Low-latency down-tuning (-1..-12 st or Oct+Dry) for chords.", "Instant alternate tunings without retuning"))
    add(GuideModelEntry("Green Skreamer 9 / 808", "Drives", "Asym soft-clip mid-hump OD", "Tightens low end and pushes upper mids ahead of tube amps.", "Solo boosts, tight high-gain rhythm"))
    add(GuideModelEntry("Gold Centaurian OD", "Drives", "Parallel clean/clip charge-pump OD", "Transparent boost with warm mid bloom and dynamic pick feel.", "Always-on sparkle, stacked overdrive"))
    add(GuideModelEntry("Black Rodent Dist", "Drives", "Hard-clip op-amp distortion + filter", "Gritty harmonic sustain with reverse-tilt high-cut tone control.", "Garage, alt-rock, fuzzy lead tones"))
    add(GuideModelEntry("Studio Digital Delay", "Mod/Time", "Clean stereo feedback delay", "Crisp repeats with tempo subdivisions and hi/lo damping.", "Lead echo, rhythmic dotted-eighth patterns"))
    add(GuideModelEntry("Vintage Tape Echo", "Mod/Time", "Modulated warm tape-head delay", "Organic high-end rolloff with subtle wow/flutter drift.", "Slapback, atmospheric dub & ambient trails"))
    add(GuideModelEntry("Shimmer FDN", "Mod/Time", "4-line FDN + octave pitch feedback", "Blooming harmonic ambient reverb without runaway self-oscillation.", "Post-rock swells, pad-like clean chords"))
    add(GuideModelEntry("Micro Doubler", "Mod/Time", "Dual detuned stereo Haas spread", "Wide natural double-track feel with mono-safe phase balance.", "Thickening mono guitars in stereo rigs"))
}

private val GUIDE_CATEGORIES = listOf("All", "Clean", "Crunch", "High Gain", "Bass", "Acoustic", "Drives", "Pitch", "Mod/Time")

@Composable
fun QuickGuideDialog(onDismiss: () -> Unit) {
    val pal = LocalStudioColors.current
    var tab by remember { mutableIntStateOf(0) }
    var searchQuery by remember { mutableStateOf("") }
    var selectedCat by remember { mutableStateOf("All") }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = pal.surfaceDark,
        title = {
            Text(
                "Quick Guide & Model Reference",
                color = pal.accentOrange,
                fontWeight = FontWeight.Bold,
                style = MaterialTheme.typography.titleMedium,
            )
        },
        text = {
            Column(
                modifier = Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                StudioSegmentedControl(
                    options = listOf("5-Min Quick Start", "Amp & FX Ref"),
                    selectedIndex = tab,
                    onSelect = { tab = it },
                    modifier = Modifier.fillMaxWidth(),
                    accentColor = pal.accent,
                )
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(max = 420.dp)
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (tab == 0) {
                        GuideSection(
                            title = "Hardware Buttons & Footswitches",
                            body = "• PARA turn: move selection / adjust value. Press: edit block or open full params.\n" +
                                "• EDIT: toggle active block bypass (in Simplified Home/Stomp).\n" +
                                "• BACK: step back safely without double-popping screens.\n" +
                                "• Hold FS A+B: configurable in Setup -> Control (Direct Looper or Cycle Modes).",
                        )
                        GuideSection(
                            title = "View Modes (Setup -> System)",
                            body = "• Simplified (default): clean 3-knob rotary Home & inline 12-block Stomp Edit.\n" +
                                "• Original: classic full 12-block matrix grid.\n" +
                                "• Custom: freeform 3-screen OGL3 layout with mapped hardware buttons.",
                        )
                        GuideSection(
                            title = "3-Step EXP1 Calibration",
                            body = "1. Open Setup -> Control -> Expression.\n" +
                                "2. Move pedal to full Heel, then full Toe during calibration.\n" +
                                "3. Tune Toe-Press Sensitivity and Position Auto-Engage deadzone as needed.",
                        )
                        GuideSection(
                            title = "NAM A2-Lite & Cab IR Loading",
                            body = "Open Vault, pick any of the 15 NAM slots or 10 IR slots, and choose a .nam or .wav file. " +
                                "Android automatically prepares and streams payloads over BLE or USB-C OTG.",
                        )
                        GuideSection(
                            title = "Safe Firmware Updates",
                            body = "Every firmware package is CRC-16 and safety-checked before writing SPI NOR flash. " +
                                "Keep battery > 25% or plug in USB power. BLE OTA uses adaptive window retries with automatic resume.",
                        )
                    } else {
                        OutlinedTextField(
                            value = searchQuery,
                            onValueChange = { searchQuery = it },
                            label = { Text("Search amps & FX...") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            GUIDE_CATEGORIES.forEach { cat ->
                                FilterChip(
                                    selected = selectedCat == cat,
                                    onClick = { selectedCat = cat },
                                    label = { Text(cat, maxLines = 1) },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                )
                            }
                        }
                        val q = searchQuery.trim().lowercase()
                        val filtered = QUICK_GUIDE_CATALOG.filter { item ->
                            (selectedCat == "All" || item.category == selectedCat) &&
                                (q.isEmpty() ||
                                    item.name.lowercase().contains(q) ||
                                    item.topology.lowercase().contains(q) ||
                                    item.character.lowercase().contains(q) ||
                                    item.bestFor.lowercase().contains(q))
                        }
                        if (filtered.isEmpty()) {
                            Text(
                                "No models match your search.",
                                color = pal.muted,
                                style = MaterialTheme.typography.bodySmall,
                            )
                        } else {
                            filtered.forEach { item ->
                                Surface(
                                    color = pal.cardDark,
                                    border = BorderStroke(1.dp, pal.border),
                                    shape = RoundedCornerShape(8.dp),
                                    modifier = Modifier.fillMaxWidth(),
                                ) {
                                    Column(
                                        modifier = Modifier.padding(10.dp),
                                        verticalArrangement = Arrangement.spacedBy(3.dp),
                                    ) {
                                        Row(
                                            modifier = Modifier.fillMaxWidth(),
                                            horizontalArrangement = Arrangement.SpaceBetween,
                                        ) {
                                            Text(
                                                item.name,
                                                color = pal.text,
                                                fontWeight = FontWeight.Bold,
                                                style = MaterialTheme.typography.bodySmall,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                                modifier = Modifier.weight(1f),
                                            )
                                            Text(
                                                item.category,
                                                color = pal.accent,
                                                style = MaterialTheme.typography.labelSmall,
                                                fontWeight = FontWeight.SemiBold,
                                                maxLines = 1,
                                            )
                                        }
                                        Text(item.topology, color = pal.muted, style = MaterialTheme.typography.labelSmall)
                                        Text(item.character, color = pal.text, style = MaterialTheme.typography.bodySmall)
                                        Text("Best for: ${item.bestFor}", color = pal.teal, style = MaterialTheme.typography.labelSmall)
                                    }
                                }
                            }
                        }
                    }
                    Spacer(Modifier.height(4.dp))
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = onDismiss,
                modifier = Modifier.heightIn(min = 44.dp),
            ) {
                Text("Close", color = pal.accent, fontWeight = FontWeight.Bold)
            }
        },
    )
}

@Composable
private fun GuideSection(title: String, body: String) {
    val pal = LocalStudioColors.current
    Surface(
        color = pal.cardDark,
        border = BorderStroke(1.dp, pal.border),
        shape = RoundedCornerShape(8.dp),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(modifier = Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(title, color = pal.accent, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.labelMedium)
            HorizontalDivider(color = pal.border.copy(alpha = 0.6f))
            Text(body, color = pal.text, style = MaterialTheme.typography.bodySmall)
        }
    }
}
