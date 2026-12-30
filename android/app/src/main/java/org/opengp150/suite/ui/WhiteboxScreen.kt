// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.util.Locale
import org.opengp150.suite.MainViewModel
import org.opengp150.suite.protocol.AmpCategory
import org.opengp150.suite.protocol.WhiteboxCatalog
import org.opengp150.suite.protocol.WhiteboxRoutingPreset
import org.opengp150.suite.protocol.WhiteboxSpec
import org.opengp150.suite.protocol.WhiteboxStage
import org.opengp150.suite.protocol.WhiteboxTopology

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun WhiteboxScreen(
    vm: MainViewModel,
    onBack: () -> Unit,
) {
    val pal = LocalStudioColors.current
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current
    val isWide = LocalConfiguration.current.screenWidthDp >= 600
    val spec by vm.whiteboxSpec.collectAsState()
    val namDiag by vm.namDiag.collectAsState()
    val wbCycles by vm.wbCycles.collectAsState()

    var statusMsg by remember { mutableStateOf("") }
    var topoExpanded by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) { vm.refreshWhitebox() }

    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            vm.recordLastFolderUri(uri.toString())
            val text = runCatching {
                context.contentResolver.openInputStream(uri)?.bufferedReader()?.use { it.readText() }
            }.getOrNull()
            if (!text.isNullOrBlank()) {
                vm.applyWhiteboxNetlist(text)
                statusMsg = "Imported .amp netlist & applied."
                vm.showToast(statusMsg)
            } else {
                statusMsg = "Could not read .amp file."
                vm.showToast(statusMsg)
            }
        }
    }

    val exportLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri ->
        if (uri != null) {
            vm.recordLastFolderUri(uri.toString())
            runCatching {
                context.contentResolver.openOutputStream(uri)?.bufferedWriter()?.use {
                    it.write(spec.toAmpNetlist())
                }
            }.onSuccess {
                statusMsg = "Exported .amp netlist."
                vm.showToast(statusMsg)
            }.onFailure {
                statusMsg = "Failed to export .amp netlist."
                vm.showToast(statusMsg)
            }
        }
    }

    // Single full-height vertical scroll container — ZERO trapped inner scroll boxes!
    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(pal.canvas)
            .verticalScroll(rememberScrollState())
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        // Header & 8 Built-In Schematic Amp Selector Card
        Card(
            colors = CardDefaults.cardColors(containerColor = pal.cardDark),
            border = BorderStroke(1.dp, pal.border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    OutlinedButton(
                        onClick = onBack,
                        modifier = Modifier.heightIn(min = 44.dp),
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                    ) { Text("< Rig", color = pal.text) }
                    Text(
                        "WHITEBOX CIRCUIT MODELER",
                        color = pal.accentOrange,
                        fontWeight = FontWeight.Bold,
                        style = MaterialTheme.typography.titleSmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    StudioCompactSwitch(
                        checked = spec.enabled,
                        onCheckedChange = { en ->
                            vm.pushWhitebox(spec.copy(enabled = en))
                            statusMsg = if (en) "Custom Whitebox active on Slot 4." else "Custom Whitebox bypassed (built-in schematic active)."
                        },
                        accentColor = pal.accentOrange,
                    )
                }

                // Active pill + Bypassed badge
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    val activeMeta = WhiteboxCatalog.BUILTIN_AMPS.getOrElse(spec.activeSchematicId) { WhiteboxCatalog.BUILTIN_AMPS[0] }
                    Surface(
                        color = pal.accent.copy(alpha = 0.16f),
                        border = BorderStroke(1.dp, pal.accent),
                        shape = RoundedCornerShape(8.dp),
                    ) {
                        Text(
                            if (spec.enabled) "Active on Slot 4: ${spec.name} (Custom)"
                            else "Active on Slot 4: ${activeMeta.shortName} (Built-in Schematic)",
                            color = pal.accent,
                            style = MaterialTheme.typography.labelSmall,
                            fontWeight = FontWeight.Bold,
                            modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                        )
                    }
                    if (!spec.enabled) {
                        Surface(
                            color = pal.amber.copy(alpha = 0.18f),
                            border = BorderStroke(1.dp, pal.amber),
                            shape = RoundedCornerShape(8.dp),
                        ) {
                            Text(
                                "Custom Whitebox Bypassed",
                                color = pal.amber,
                                style = MaterialTheme.typography.labelSmall,
                                fontWeight = FontWeight.Bold,
                                modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                            )
                        }
                    }
                }

                // 16 Built-in Schematic Chips grouped by AmpCategory
                AmpCategory.entries.forEach { cat ->
                    val group = WhiteboxCatalog.BUILTIN_AMPS.filter { it.category == cat }
                    if (group.isNotEmpty()) {
                        Text(cat.label, color = pal.muted, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold)
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            group.forEach { meta ->
                                val active = !spec.enabled && spec.activeSchematicId == meta.id
                                FilterChip(
                                    selected = active,
                                    onClick = {
                                        vm.selectBuiltinSchematic(meta.id)
                                        statusMsg = if (vm.whiteboxAutoSeed) {
                                            "Switched Slot 4 to ${meta.shortName} & seeded sliders."
                                        } else {
                                            "Active Slot 4: ${meta.shortName} (Custom Bypassed)."
                                        }
                                    },
                                    label = {
                                        Text(
                                            meta.shortName,
                                            fontWeight = if (active) FontWeight.Bold else FontWeight.Medium,
                                            color = if (active) pal.accentOrange else pal.text,
                                        )
                                    },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                )
                            }
                        }
                    }
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier
                            .heightIn(min = 44.dp)
                            .clickable { vm.whiteboxAutoSeed = !vm.whiteboxAutoSeed },
                    ) {
                        Checkbox(
                            checked = vm.whiteboxAutoSeed,
                            onCheckedChange = { vm.whiteboxAutoSeed = it },
                        )
                        Text("Auto-seed on click", color = pal.text, style = MaterialTheme.typography.labelSmall)
                    }
                    Spacer(Modifier.weight(1f))
                    Button(
                        onClick = {
                            vm.seedCustomFromInspected()
                            statusMsg = "Seeded custom sliders from inspected amp."
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = pal.accentOrange, contentColor = pal.canvas),
                        modifier = Modifier.heightIn(min = 44.dp),
                    ) { Text("Seed Custom from Inspected", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold) }
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    OutlinedTextField(
                        value = spec.name,
                        onValueChange = { nv -> vm.pushWhitebox(spec.copy(name = nv.take(16))) },
                        label = { Text("Model Name") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    Box(modifier = Modifier.weight(1f)) {
                        OutlinedButton(
                            onClick = { topoExpanded = true },
                            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                        ) {
                            Text(
                                WhiteboxTopology.fromCode(spec.topology).label,
                                color = pal.accent,
                                style = MaterialTheme.typography.labelSmall,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        DropdownMenu(
                            expanded = topoExpanded,
                            onDismissRequest = { topoExpanded = false },
                            modifier = Modifier.background(pal.surfaceDark),
                        ) {
                            WhiteboxTopology.entries.forEach { topo ->
                                DropdownMenuItem(
                                    text = {
                                        Text(
                                            topo.label,
                                            color = if (spec.topology == topo.code) pal.amber else pal.text,
                                            fontWeight = if (spec.topology == topo.code) FontWeight.Bold else FontWeight.Normal,
                                        )
                                    },
                                    onClick = {
                                        topoExpanded = false
                                        vm.pushWhitebox(spec.copy(topology = topo.code))
                                    },
                                )
                            }
                        }
                    }
                }
            }
        }

        // Interactive Signal-Flow Diagram Card
        Card(
            colors = CardDefaults.cardColors(containerColor = pal.cardDark),
            border = BorderStroke(1.dp, pal.border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("INTERACTIVE SIGNAL FLOW (${spec.routingPreset().label})", color = pal.teal, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.labelMedium)

                // Connected Routing Preset Segmented Control
                val routingPresets = listOf(
                    WhiteboxRoutingPreset.CLASSIC to "Classic",
                    WhiteboxRoutingPreset.MID_STACK to "Mid-Stack",
                    WhiteboxRoutingPreset.PRE_STACK to "EQ -> Gain",
                    WhiteboxRoutingPreset.POST_PREAMP_EQ to "Gain -> EQ",
                )
                val activeRoutingIdx = routingPresets.indexOfFirst { it.first == spec.routingPreset() }
                StudioSegmentedControl(
                    options = routingPresets.map { it.second },
                    selectedIndex = activeRoutingIdx,
                    onSelect = { idx -> vm.pushWhitebox(spec.withRoutingPreset(routingPresets[idx].first)) },
                    modifier = Modifier.fillMaxWidth(),
                    accentColor = pal.teal,
                )

                // Horizontal chain IN -> [1..4] -> OUT with ◀ / ▶ reorder buttons
                Row(
                    modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "IN",
                        color = pal.muted,
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = FontWeight.Bold,
                        modifier = Modifier.padding(horizontal = 4.dp),
                    )
                    spec.routingOrder.forEachIndexed { pos, stId ->
                        val stageColor = when (stId) {
                            WhiteboxStage.PRE -> pal.amber
                            WhiteboxStage.PREAMP -> pal.accentOrange
                            WhiteboxStage.TONESTACK -> pal.teal
                            else -> pal.accent
                        }
                        val summary = when (stId) {
                            WhiteboxStage.PRE -> "${spec.preHpfHz.toInt()} Hz"
                            WhiteboxStage.PREAMP -> "${String.format(Locale.US, "%.1f", spec.driveDb)} dB"
                            WhiteboxStage.TONESTACK -> "B${spec.bass.toInt()} M${spec.mid.toInt()} T${spec.treble.toInt()}"
                            else -> "Sag ${(spec.psuSag * 100).toInt()}%"
                        }
                        Text("->", color = pal.muted)
                        Surface(
                            color = pal.surfaceDark,
                            border = BorderStroke(1.dp, stageColor),
                            shape = RoundedCornerShape(8.dp),
                        ) {
                            Column(
                                modifier = Modifier.padding(horizontal = 8.dp, vertical = 6.dp),
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.spacedBy(2.dp),
                            ) {
                                Text(WhiteboxStage.label(stId), color = stageColor, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold)
                                Text(summary, color = pal.text, style = MaterialTheme.typography.labelSmall)
                                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                    OutlinedButton(
                                        enabled = pos > 0,
                                        onClick = { vm.pushWhitebox(spec.swapRoutingStages(pos, pos - 1)) },
                                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                        modifier = Modifier.heightIn(min = 44.dp),
                                    ) { Text("◀", color = if (pos > 0) pal.text else pal.muted) }
                                    OutlinedButton(
                                        enabled = pos < 3,
                                        onClick = { vm.pushWhitebox(spec.swapRoutingStages(pos, pos + 1)) },
                                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                        modifier = Modifier.heightIn(min = 44.dp),
                                    ) { Text("▶", color = if (pos < 3) pal.text else pal.muted) }
                                }
                            }
                        }
                    }
                    Text("->", color = pal.muted)
                    Surface(
                        color = pal.surfaceDark,
                        border = BorderStroke(1.dp, pal.border),
                        shape = RoundedCornerShape(8.dp),
                    ) {
                        Text("OUT", color = pal.muted, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 8.dp, vertical = 14.dp))
                    }
                }
            }
        }

        // Cards A–D: 2x2 grid on wide, 1-col stack on portrait
        val baseSpec = WhiteboxSpec.fromBuiltin(spec.activeSchematicId)
        val cardA: @Composable (Modifier) -> Unit = { mod ->
            WbSectionCard("A. PRE-EQ & INPUT", pal.amber, mod) {
                WbSlider("Input Tight HPF", spec.preHpfHz, 20f..1200f, "${spec.preHpfHz.toInt()} Hz", pal.amber, baseSpec.preHpfHz) {
                    vm.pushWhitebox(spec.copy(preHpfHz = it))
                }
                WbSlider("Bright Cap Pre-Emp", spec.brightDb, -6f..12f, String.format(Locale.US, "%+.1f dB", spec.brightDb), pal.amber, baseSpec.brightDb) {
                    vm.pushWhitebox(spec.copy(brightDb = it))
                }
            }
        }
        val cardB: @Composable (Modifier) -> Unit = { mod ->
            WbSectionCard("B. PREAMP GAIN & CLIP", pal.accentOrange, mod) {
                WbSlider("Preamp Gain", spec.driveDb, 0f..48f, String.format(Locale.US, "%.1f dB", spec.driveDb), pal.accentOrange, baseSpec.driveDb) {
                    vm.pushWhitebox(spec.copy(driveDb = it))
                }
                WbSlider("Bias Asymmetry", spec.biasAsym, 0f..1f, String.format(Locale.US, "%.2f", spec.biasAsym), pal.accentOrange, baseSpec.biasAsym) {
                    vm.pushWhitebox(spec.copy(biasAsym = it))
                }
                WbSlider("Knee Hardness", spec.hardness, 0.4f..4f, String.format(Locale.US, "%.2f", spec.hardness), pal.accentOrange, baseSpec.hardness) {
                    vm.pushWhitebox(spec.copy(hardness = it))
                }
                WbSlider("Miller Cap LPF", spec.millerLpfHz, 1500f..18000f, "${spec.millerLpfHz.toInt()} Hz", pal.accentOrange, baseSpec.millerLpfHz) {
                    vm.pushWhitebox(spec.copy(millerLpfHz = it))
                }
            }
        }
        val cardC: @Composable (Modifier) -> Unit = { mod ->
            WbSectionCard("C. TONE STACK EQ", pal.teal, mod) {
                WbSlider("Tone Bass", spec.bass, 0f..100f, "${spec.bass.toInt()}%", pal.teal, baseSpec.bass) {
                    vm.pushWhitebox(spec.copy(bass = it))
                }
                WbSlider("Tone Mid", spec.mid, 0f..100f, "${spec.mid.toInt()}%", pal.teal, baseSpec.mid) {
                    vm.pushWhitebox(spec.copy(mid = it))
                }
                WbSlider("Tone Treble", spec.treble, 0f..100f, "${spec.treble.toInt()}%", pal.teal, baseSpec.treble) {
                    vm.pushWhitebox(spec.copy(treble = it))
                }
                WbSlider("Tone Presence", spec.presence, 0f..100f, "${spec.presence.toInt()}%", pal.teal, baseSpec.presence) {
                    vm.pushWhitebox(spec.copy(presence = it))
                }
            }
        }
        val cardD: @Composable (Modifier) -> Unit = { mod ->
            WbSectionCard("D. POWER, SAG & OUTPUT", pal.accent, mod) {
                WbSlider("PSU Rectifier Sag", spec.psuSag, 0f..1f, "${(spec.psuSag * 100).toInt()}%", pal.accent, baseSpec.psuSag) {
                    vm.pushWhitebox(spec.copy(psuSag = it))
                }
                WbSlider("Output Tx Sat", spec.txSat, 0f..1f, "${(spec.txSat * 100).toInt()}%", pal.accent, baseSpec.txSat) {
                    vm.pushWhitebox(spec.copy(txSat = it))
                }
                WbSlider("Dry / Wet Mix", spec.mix, 0f..100f, "${spec.mix.toInt()}%", pal.accent, baseSpec.mix) {
                    vm.pushWhitebox(spec.copy(mix = it))
                }
                WbSlider("Output Trim", spec.levelDb, -24f..18f, String.format(Locale.US, "%+.1f dB", spec.levelDb), pal.accent, baseSpec.levelDb) {
                    vm.pushWhitebox(spec.copy(levelDb = it))
                }
            }
        }

        if (isWide) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.Top) {
                cardA(Modifier.weight(1f))
                cardB(Modifier.weight(1f))
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.Top) {
                cardC(Modifier.weight(1f))
                cardD(Modifier.weight(1f))
            }
        } else {
            cardA(Modifier.fillMaxWidth())
            cardB(Modifier.fillMaxWidth())
            cardC(Modifier.fillMaxWidth())
            cardD(Modifier.fillMaxWidth())
        }

        // Card E: .amp Netlist Config
        WbSectionCard("E. .AMP NETLIST CONFIG", pal.amber, Modifier.fillMaxWidth()) {
            OutlinedTextField(
                value = vm.whiteboxNetlistText,
                onValueChange = { vm.whiteboxNetlistText = it },
                label = { Text(".amp INI Netlist ([routing], [amp], [preamp], [power], [tonestack], [output])") },
                textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace, color = pal.text),
                minLines = 8,
                modifier = Modifier.fillMaxWidth(),
            )
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Button(
                    onClick = {
                        vm.applyWhiteboxNetlist(vm.whiteboxNetlistText)
                        statusMsg = "Applied .amp text -> Live FW."
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = pal.amber, contentColor = pal.canvas),
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("Apply Text -> Live FW", fontWeight = FontWeight.Bold) }
                OutlinedButton(
                    onClick = { vm.resetWhiteboxNetlistFromSliders(); statusMsg = "Synced text from sliders." },
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("Reset Text from Sliders", color = pal.text) }
                OutlinedButton(
                    onClick = { vm.pushWhitebox(spec); statusMsg = "Pushed live OWBX to GP-150." },
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("Push Live", color = pal.accent) }
                OutlinedButton(
                    onClick = { importLauncher.launch(arrayOf("text/*", "*/*")) },
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("Import .amp", color = pal.text) }
                OutlinedButton(
                    onClick = {
                        clipboard.setText(AnnotatedString(spec.toAmpNetlist()))
                        exportLauncher.launch("${spec.name.replace(" ", "_").lowercase(Locale.US)}.amp")
                        statusMsg = "Copied .amp to clipboard."
                    },
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("Export / Copy", color = pal.text) }
            }
        }

        // Card F: Whitebox Circuit Inspector (Netlist & M7F Cycles)
        WbSectionCard("F. WHITEBOX CIRCUIT INSPECTOR (NETLIST & M7F CYCLES)", pal.teal, Modifier.fillMaxWidth()) {
            val inspectIdx = vm.whiteboxInspectIdx.coerceIn(0, WhiteboxCatalog.BUILTIN_AMP_COUNT)
            Row(
                modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                WhiteboxCatalog.BUILTIN_AMPS.forEach { meta ->
                    FilterChip(
                        selected = inspectIdx == meta.id,
                        onClick = { vm.whiteboxInspectIdx = meta.id },
                        label = { Text(meta.shortName) },
                        modifier = Modifier.heightIn(min = 44.dp),
                    )
                }
                FilterChip(
                    selected = inspectIdx == WhiteboxCatalog.BUILTIN_AMP_COUNT,
                    onClick = { vm.whiteboxInspectIdx = WhiteboxCatalog.BUILTIN_AMP_COUNT },
                    label = { Text("Custom .amp / Sliders") },
                    modifier = Modifier.heightIn(min = 44.dp),
                )
            }
            Surface(
                color = pal.surfaceDark,
                border = BorderStroke(1.dp, pal.border),
                shape = RoundedCornerShape(8.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    val mhz = (namDiag?.cpuMhz ?: 600).coerceAtLeast(100)
                    val budgetCyc = (mhz * 1_000_000L) / 750L // 64 samples @ 48 kHz = 750 blocks/sec
                    val liveWbPct = (wbCycles * 100f / budgetCyc).coerceIn(0f, 100f)
                    Text(
                        if (wbCycles > 0L) "Live M7F Whitebox: ${wbCycles} cyc (${String.format(Locale.US, "%.1f", liveWbPct)}% @ ${mhz} MHz)"
                        else "Live M7F Whitebox: — (connect pedal or see typical cycles below)",
                        color = pal.accent,
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = FontWeight.Bold,
                    )
                    HorizontalDivider(color = pal.border.copy(alpha = 0.6f))
                    if (inspectIdx in 0 until WhiteboxCatalog.BUILTIN_AMP_COUNT) {
                        val m = WhiteboxCatalog.BUILTIN_AMPS[inspectIdx]
                        Text("${m.shortName} — ${m.fullName}", color = pal.text, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.bodyMedium)
                        Text("${m.oversample}  ·  Typical ${m.typCycles} cyc/block", color = pal.muted, style = MaterialTheme.typography.labelSmall)
                        m.stages.forEachIndexed { si, st ->
                            Text("  ${si + 1}. $st", color = pal.text, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                        }
                    } else {
                        Text("${spec.name} (${WhiteboxTopology.fromCode(spec.topology).label})", color = pal.text, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.bodyMedium)
                        Text(
                            "Order: ${spec.routingOrder.joinToString(" -> ") { WhiteboxStage.label(it) }}" +
                                if (spec.midStackSplit) " (Split Mid-Stack)" else "",
                            color = pal.teal,
                            style = MaterialTheme.typography.labelSmall,
                        )
                        Text(
                            "Pre ${spec.preHpfHz.toInt()} Hz / Bright ${String.format(Locale.US, "%+.1f", spec.brightDb)} dB · " +
                                "Drive ${String.format(Locale.US, "%.1f", spec.driveDb)} dB · Miller ${spec.millerLpfHz.toInt()} Hz · " +
                                "Sag ${(spec.psuSag * 100).toInt()}% / Tx ${(spec.txSat * 100).toInt()}%",
                            color = pal.muted,
                            style = MaterialTheme.typography.labelSmall,
                            fontFamily = FontFamily.Monospace,
                        )
                    }
                }
            }
        }

        if (statusMsg.isNotBlank()) {
            Text(statusMsg, color = pal.green, style = MaterialTheme.typography.labelSmall)
        }
        Spacer(Modifier.height(16.dp))
    }
}

@Composable
private fun WbSectionCard(
    title: String,
    accent: Color,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val pal = LocalStudioColors.current
    Card(
        colors = CardDefaults.cardColors(containerColor = pal.cardDark),
        border = BorderStroke(1.dp, accent.copy(alpha = 0.45f)),
        modifier = modifier,
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(title, color = accent, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.labelMedium)
            HorizontalDivider(color = pal.border.copy(alpha = 0.6f))
            content()
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun WbSlider(
    label: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    valueLabel: String,
    accent: Color,
    defaultValue: Float? = null,
    onChange: (Float) -> Unit,
) {
    val pal = LocalStudioColors.current
    Column(modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 44.dp)
                .combinedClickable(
                    enabled = defaultValue != null,
                    onClick = {},
                    onDoubleClick = { defaultValue?.let { onChange(it.coerceIn(range.start, range.endInclusive)) } },
                    onLongClick = { defaultValue?.let { onChange(it.coerceIn(range.start, range.endInclusive)) } },
                )
                .semantics {
                    contentDescription = if (defaultValue != null) {
                        "$label $valueLabel, double-tap or long-press to reset"
                    } else {
                        "$label $valueLabel"
                    }
                },
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                label,
                color = pal.text,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(
                valueLabel,
                color = accent,
                style = MaterialTheme.typography.labelSmall.copy(fontFeatureSettings = "tnum"),
                fontWeight = FontWeight.Bold,
                maxLines = 1,
                modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
            )
        }
        Slider(
            value = value.coerceIn(range.start, range.endInclusive),
            onValueChange = onChange,
            valueRange = range,
        )
    }
}
