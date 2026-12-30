// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.log10
import kotlin.math.roundToInt
import org.opengp150.suite.MainViewModel
import org.opengp150.suite.protocol.BlockCatalog
import org.opengp150.suite.protocol.DrumState
import org.opengp150.suite.protocol.ExpAssign
import org.opengp150.suite.protocol.ExpMorphTarget
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.protocol.OtaCheckState
import org.opengp150.suite.protocol.OtaUpdater
import org.opengp150.suite.protocol.SongEntry
import org.opengp150.suite.protocol.StompAssign
import org.opengp150.suite.transport.TransportKind

internal val SETTINGS_FILTER_LABELS = listOf("All", "Audio", "Control", "Engine", "Looper", "System")

internal fun ledColorForCode(code: Int, pal: StudioPalette): Color = when (code.coerceIn(0, 7)) {
    1 -> pal.red
    2 -> pal.green
    3 -> pal.amber
    4 -> pal.accent
    5 -> pal.magenta
    6 -> pal.teal
    7 -> pal.text
    else -> pal.muted
}

internal fun ledNameForCode(code: Int): String = when (code.coerceIn(0, 7)) {
    1 -> "Red"
    2 -> "Grn"
    3 -> "Amb"
    4 -> "Blu"
    5 -> "Mag"
    6 -> "Cyn"
    7 -> "Wht"
    else -> "Auto"
}

private fun linearToDbfs(v: Float): Double =
    20.0 * log10(v.coerceAtLeast(1e-5f).toDouble())

@Composable
internal fun SettingsFilterBar(
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    val pal = LocalStudioColors.current
    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(pal.canvas),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 12.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            SETTINGS_FILTER_LABELS.forEachIndexed { idx, label ->
                val sel = idx == selectedIndex
                Surface(
                    color = if (sel) pal.amber else pal.cardDark,
                    border = BorderStroke(1.dp, if (sel) pal.amber else pal.border),
                    shape = RoundedCornerShape(22.dp),
                    modifier = Modifier
                        .heightIn(min = 44.dp)
                        .clip(RoundedCornerShape(22.dp))
                        .clickable { onSelect(idx) },
                ) {
                    Box(
                        contentAlignment = Alignment.Center,
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                    ) {
                        Text(
                            label,
                            color = if (sel) pal.canvas else pal.text,
                            fontWeight = if (sel) FontWeight.Bold else FontWeight.Medium,
                            style = MaterialTheme.typography.labelMedium,
                            maxLines = 1,
                            softWrap = false,
                        )
                    }
                }
            }
        }
        HorizontalDivider(color = pal.border, thickness = 1.dp)
    }
}

@Composable
internal fun SettingsBlockCard(
    title: String,
    subtitle: String,
    accentColor: Color,
    expanded: Boolean,
    onToggleExpand: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val pal = LocalStudioColors.current
    Card(
        colors = CardDefaults.cardColors(containerColor = pal.cardDark),
        border = BorderStroke(1.dp, if (expanded) accentColor.copy(alpha = 0.55f) else pal.border),
        shape = RoundedCornerShape(12.dp),
        modifier = modifier.fillMaxWidth(),
    ) {
        Column(modifier = Modifier.fillMaxWidth()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .clickable { onToggleExpand() }
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Box(
                    modifier = Modifier
                        .width(4.dp)
                        .height(26.dp)
                        .clip(RoundedCornerShape(2.dp))
                        .background(accentColor),
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        title,
                        color = accentColor,
                        fontWeight = FontWeight.Bold,
                        style = MaterialTheme.typography.titleSmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        subtitle,
                        color = pal.muted,
                        style = MaterialTheme.typography.labelSmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Icon(
                    imageVector = if (expanded) Icons.Default.KeyboardArrowUp else Icons.Default.KeyboardArrowDown,
                    contentDescription = if (expanded) "Collapse" else "Expand",
                    tint = pal.muted,
                    modifier = Modifier.size(22.dp),
                )
            }
            AnimatedVisibility(visible = expanded) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(start = 12.dp, end = 12.dp, bottom = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    HorizontalDivider(color = pal.border, thickness = 1.dp)
                    content()
                }
            }
        }
    }
}

@Composable
private fun SettingsSubHeader(title: String, accent: Color) {
    val pal = LocalStudioColors.current
    Column(modifier = Modifier.fillMaxWidth().padding(top = 4.dp)) {
        Text(
            title,
            color = accent,
            style = MaterialTheme.typography.labelSmall,
            fontWeight = FontWeight.Bold,
            maxLines = 1,
        )
        Spacer(Modifier.height(3.dp))
        HorizontalDivider(color = pal.border.copy(alpha = 0.7f), thickness = 1.dp)
    }
}

@Composable
private fun SettingsSwitchRow(
    label: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    accentColor: Color? = null,
    subtitle: String? = null,
) {
    val pal = LocalStudioColors.current
    val ac = accentColor ?: pal.green
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .clip(RoundedCornerShape(6.dp))
            .clickable { onCheckedChange(!checked) }
            .padding(vertical = 4.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
            Text(label, color = pal.text, style = MaterialTheme.typography.bodyMedium)
            if (subtitle != null) {
                Text(subtitle, color = pal.muted, style = MaterialTheme.typography.labelSmall)
            }
        }
        StudioCompactSwitch(
            checked = checked,
            onCheckedChange = onCheckedChange,
            accentColor = ac,
        )
    }
}

@Composable
private fun SettingsSegmented(
    options: List<String>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    accentColor: Color? = null,
    modifier: Modifier = Modifier,
) {
    StudioSegmentedControl(
        options = options,
        selectedIndex = selectedIndex,
        onSelect = onSelect,
        modifier = modifier.fillMaxWidth(),
        accentColor = accentColor,
    )
}

@Composable
private fun SettingsMeterBar(
    label: String,
    peakLinear: Float,
    clipThresholdLinear: Float = 0.944f, // ~ -0.5 dBFS
) {
    val pal = LocalStudioColors.current
    val db = linearToDbfs(peakLinear)
    val frac = ((db + 60.0) / 60.0).toFloat().coerceIn(0f, 1f)
    val barColor = when {
        peakLinear >= clipThresholdLinear -> pal.red
        db >= -6.0 -> pal.amber
        else -> pal.green
    }
    Column(verticalArrangement = Arrangement.spacedBy(2.dp), modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(label, style = MaterialTheme.typography.labelSmall, color = pal.muted)
            Text(
                if (peakLinear < 0.001f) "-inf dBFS" else "%.1f dBFS".format(db),
                style = MaterialTheme.typography.labelSmall,
                color = barColor,
                fontWeight = FontWeight.SemiBold,
            )
        }
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(8.dp)
                .clip(RoundedCornerShape(4.dp))
                .background(pal.canvas)
                .border(1.dp, pal.border, RoundedCornerShape(4.dp)),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth(frac)
                    .height(8.dp)
                    .background(barColor),
            )
        }
    }
}

@Composable
internal fun AudioSettingsBlock(
    vm: MainViewModel,
    expanded: Boolean,
    onToggleExpand: () -> Unit,
    onOpenGlobalEq: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val pal = LocalStudioColors.current
    val g = vm.global
    SettingsBlockCard(
        title = "1. AUDIO",
        subtitle = "I/O routing, Global EQ, Input Calibration",
        accentColor = pal.amber,
        expanded = expanded,
        onToggleExpand = onToggleExpand,
        modifier = modifier,
    ) {
        SettingsSubHeader("I/O & ROUTING", pal.amber)

        Text("Main Out Mode", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Stereo", "Mono Sum", "Left Only"),
            selectedIndex = g.mainOutMode.coerceIn(0, 2),
            onSelect = { m -> vm.updateGlobal(g.copy(mainOutMode = m)) },
            accentColor = pal.amber,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Output Vol", style = MaterialTheme.typography.bodyMedium, color = pal.text)
            Text("${g.outputVol}%", style = MaterialTheme.typography.labelMedium, color = pal.amber, fontWeight = FontWeight.Bold)
        }
        Slider(
            value = g.outputVol.toFloat(),
            onValueChange = { vm.updateGlobal(g.copy(outputVol = it.roundToInt().coerceIn(0, 100))) },
            valueRange = 0f..100f,
        )

        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Column(modifier = Modifier.weight(1f)) {
                SettingsSwitchRow(
                    label = "No-Cab L",
                    checked = g.noCabLeft,
                    onCheckedChange = { vm.updateGlobal(g.copy(noCabLeft = it)) },
                    accentColor = pal.amber,
                )
            }
            Column(modifier = Modifier.weight(1f)) {
                SettingsSwitchRow(
                    label = "No-Cab R",
                    checked = g.noCabRight,
                    onCheckedChange = { vm.updateGlobal(g.copy(noCabRight = it)) },
                    accentColor = pal.amber,
                )
            }
        }

        Text("HP Out Mode", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("TRS", "TRRS"),
            selectedIndex = g.hpMode.coerceIn(0, 1),
            onSelect = { mode ->
                vm.updateGlobal(
                    g.copy(
                        hpMode = mode,
                        trrsMicEnabled = if (mode == 0) false else g.trrsMicEnabled,
                    ),
                )
            },
            accentColor = pal.amber,
        )

        Text("USB Mode", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        val usbModeOpts = if (vm.supportsUsbFxLoop) {
            listOf("Normal", "Dry Out", "Re-Amp", "FX Loop")
        } else {
            listOf("Normal", "Dry Out", "Re-Amp")
        }
        val usbModeIdx = g.usbMode.coerceIn(0, usbModeOpts.lastIndex)
        SettingsSegmented(
            options = usbModeOpts,
            selectedIndex = usbModeIdx,
            onSelect = { vm.updateGlobal(g.copy(usbMode = it)) },
            accentColor = pal.amber,
        )
        if (vm.supportsUsbFxLoop && g.usbMode == org.opengp150.suite.protocol.GlobalSettings.USB_MODE_FX_LOOP) {
            Text(
                "External USB FX Loop active: route host DSP on USB 1-2 at 48 kHz.",
                style = MaterialTheme.typography.labelSmall,
                color = pal.teal,
            )
        }

        Text(
            "USB Play: ${g.usbAudioVol}%  |  USB Rec: ${g.usbRecVol}%",
            style = MaterialTheme.typography.labelSmall,
            color = pal.muted,
        )
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Slider(
                value = g.usbAudioVol.toFloat(),
                onValueChange = { vm.updateGlobal(g.copy(usbAudioVol = it.roundToInt().coerceIn(0, 100))) },
                valueRange = 0f..100f,
                modifier = Modifier.weight(1f),
            )
            Slider(
                value = g.usbRecVol.toFloat(),
                onValueChange = { vm.updateGlobal(g.copy(usbRecVol = it.roundToInt().coerceIn(0, 100))) },
                valueRange = 0f..100f,
                modifier = Modifier.weight(1f),
            )
        }

        SettingsSwitchRow(
            label = "Re-Amp Dry Monitor",
            checked = g.reampDryMonitor,
            onCheckedChange = { vm.updateGlobal(g.copy(reampDryMonitor = it)) },
            accentColor = pal.amber,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text("Global Parametric EQ", style = MaterialTheme.typography.bodyMedium, color = pal.text, fontWeight = FontWeight.SemiBold)
                Text(
                    if (g.eqEnabled) "Active (${if (g.eqPost) "Post" else "Pre"}-Chain)" else "Bypassed",
                    style = MaterialTheme.typography.labelSmall,
                    color = if (g.eqEnabled) pal.teal else pal.muted,
                )
            }
            StudioCompactSwitch(
                checked = g.eqEnabled,
                onCheckedChange = { vm.updateGlobal(g.copy(eqEnabled = it)) },
                accentColor = pal.teal,
            )
            Button(
                onClick = onOpenGlobalEq,
                colors = ButtonDefaults.buttonColors(containerColor = pal.teal, contentColor = pal.canvas),
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                modifier = Modifier.heightIn(min = 44.dp),
            ) {
                Text("Global EQ >", fontWeight = FontWeight.Bold, maxLines = 1, softWrap = false)
            }
        }

        SettingsSwitchRow(
            label = "Preset Spillover (Trails)",
            checked = g.presetSpillover,
            onCheckedChange = { vm.updateGlobal(g.copy(presetSpillover = it)) },
            accentColor = pal.amber,
        )

        SettingsSubHeader("TRRS MIC INPUT", pal.amber)

        SettingsSwitchRow(
            label = "TRRS Mic",
            subtitle = if (g.hpMode == 1) "Headset mic active via TRRS jack" else "Auto-switches HP Out Mode to TRRS when enabled",
            checked = g.trrsMicEnabled,
            onCheckedChange = { enabled ->
                vm.updateGlobal(
                    g.copy(
                        trrsMicEnabled = enabled,
                        hpMode = if (enabled) 1 else g.hpMode,
                    ),
                )
            },
            accentColor = pal.amber,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Mic Volume", style = MaterialTheme.typography.bodyMedium, color = pal.text)
            Text("${g.trrsMicVol}%", style = MaterialTheme.typography.labelMedium, color = pal.amber, fontWeight = FontWeight.Bold)
        }
        Slider(
            value = g.trrsMicVol.coerceIn(0, 100).toFloat(),
            onValueChange = { vm.updateGlobal(g.copy(trrsMicVol = it.roundToInt().coerceIn(0, 100))) },
            valueRange = 0f..100f,
        )

        Text("Mic Output", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        val micRoute = g.trrsMicRoute.coerceIn(0, 2)
        SettingsSegmented(
            options = listOf("Phone / Cam", "Monitor Live", "USB 3-4"),
            selectedIndex = micRoute,
            onSelect = { vm.updateGlobal(g.copy(trrsMicRoute = it)) },
            accentColor = pal.amber,
        )
        Text(
            text = when (micRoute) {
                org.opengp150.suite.protocol.GlobalSettings.TRRS_MIC_ROUTE_MONITOR_LIVE ->
                    "Mixes mic into live Headphones/Main Out + USB capture."
                org.opengp150.suite.protocol.GlobalSettings.TRRS_MIC_ROUTE_USB_34 ->
                    "Isolates mic onto USB Capture Ch 3-4 only; zero live feedback and Ch 1-2 untouched."
                else ->
                    "Stock default: mixes mic + guitar into USB Ch 1-2 & 5-6 for phone/camera OTG apps, zero live feedback."
            },
            style = MaterialTheme.typography.labelSmall,
            color = pal.muted,
        )

        SettingsSubHeader("INPUT CALIBRATION", pal.amber)

        Text("ADC Input Mode", style = MaterialTheme.typography.bodyMedium, color = pal.text, fontWeight = FontWeight.SemiBold)
        SettingsSegmented(
            options = GlobalSettings.ADC_INPUT_MODE_LABELS,
            selectedIndex = g.adcInputMode.coerceIn(0, 2),
            accentColor = pal.accent,
            onSelect = { vm.updateGlobal(g.copy(adcInputMode = it)) },
        )
        Text(
            text = when (g.adcInputMode) {
                GlobalSettings.ADC_INPUT_MODE_LEFT_0DB -> "Left ADC only (0 dB): maximum headroom, zero crossfade."
                GlobalSettings.ADC_INPUT_MODE_RIGHT_20DB -> "Right ADC only (+20 dB, compensated -20 dB): higher sensitivity for quiet pickups."
                else -> "Dual ADC auto crossfade from Right (+20 dB) to Left (0 dB)."
            },
            style = MaterialTheme.typography.labelSmall,
            color = pal.muted,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "Input Trim / Pad: ${if (g.inputLevelDb > 0) "+" else ""}${g.inputLevelDb} dB",
                style = MaterialTheme.typography.bodyMedium,
                color = pal.text,
                fontWeight = FontWeight.SemiBold,
            )
            OutlinedButton(
                onClick = { vm.updateGlobal(g.copy(inputLevelDb = 0)) },
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                modifier = Modifier.heightIn(min = 44.dp),
            ) {
                Text("0 dB", style = MaterialTheme.typography.labelMedium, color = pal.text)
            }
        }
        Slider(
            value = g.inputLevelDb.coerceIn(-12, 12).toFloat(),
            onValueChange = { vm.updateGlobal(g.copy(inputLevelDb = it.roundToInt().coerceIn(-12, 12))) },
            valueRange = -12f..12f,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Button(
                onClick = { vm.startAutoInputTrimWizard() },
                enabled = !vm.autoTrimActive,
                colors = ButtonDefaults.buttonColors(containerColor = pal.amber, contentColor = pal.canvas),
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                modifier = Modifier.heightIn(min = 44.dp),
            ) {
                Text(
                    if (vm.autoTrimActive) "Strum (${vm.autoTrimSecondsLeft}s)..." else "5s Gain Calibration",
                    style = MaterialTheme.typography.labelMedium,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                )
            }
            if (vm.autoTrimActive) {
                OutlinedButton(
                    onClick = { vm.cancelGainCalibration() },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                    modifier = Modifier.heightIn(min = 44.dp),
                ) {
                    Text("Cancel", style = MaterialTheme.typography.labelMedium, color = pal.text)
                }
            }
        }
        if (vm.autoTrimActive || vm.autoTrimMessage.isNotBlank()) {
            Text(
                vm.autoTrimMessage,
                style = MaterialTheme.typography.labelSmall,
                color = if (vm.autoTrimActive) pal.amber else pal.green,
            )
        }
        if (vm.autoTrimActive) {
            val liveDb = linearToDbfs(vm.autoTrimLiveLinear)
            val barFrac = ((liveDb + 60.0) / 60.0).toFloat().coerceIn(0f, 1f)
            LinearProgressIndicator(
                progress = { barFrac },
                color = if (vm.autoTrimPeakLinear > 0.84f) pal.red else pal.green,
                trackColor = pal.canvas,
                modifier = Modifier.fillMaxWidth().height(6.dp),
            )
        }

        val rawPk = if (vm.autoTrimActive) vm.autoTrimLiveLinear else vm.rawAdcPeakLinear
        val postPk = vm.outputPeakLinear
        val clipHot = vm.meterClip || rawPk >= 0.944f || postPk >= 0.944f
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .background(pal.surfaceDark)
                .border(1.dp, pal.border, RoundedCornerShape(8.dp))
                .padding(10.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("LIVE LEVEL METER", style = MaterialTheme.typography.labelSmall, color = pal.muted, fontWeight = FontWeight.Bold)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Box(
                        modifier = Modifier
                            .size(10.dp)
                            .clip(CircleShape)
                            .background(if (clipHot) pal.red else pal.border),
                    )
                    Text(
                        if (clipHot) "CLIP -0.5 dBFS" else "OK (-0.5 dBFS)",
                        style = MaterialTheme.typography.labelSmall,
                        color = if (clipHot) pal.red else pal.muted,
                        fontWeight = if (clipHot) FontWeight.Bold else FontWeight.Normal,
                    )
                }
            }
            SettingsMeterBar("Raw ADC dBFS", rawPk)
            SettingsMeterBar("Post-DSP dBFS", postPk)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ControlSettingsBlock(
    vm: MainViewModel,
    expanded: Boolean,
    onToggleExpand: () -> Unit,
    onOpenMidiEditor: (() -> Unit)?,
    modifier: Modifier = Modifier,
) {
    val pal = LocalStudioColors.current
    val context = LocalContext.current
    val g = vm.global
    val cm = vm.ctrlMap

    SettingsBlockCard(
        title = "2. CONTROL",
        subtitle = "MIDI, Expression (EXP 1-A / 1-B), Footswitches & LEDs",
        accentColor = pal.accent,
        expanded = expanded,
        onToggleExpand = onToggleExpand,
        modifier = modifier,
    ) {
        SettingsSubHeader("MIDI", pal.accent)

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "MIDI Ch: ${if (g.midiChannel == 0) "Omni" else g.midiChannel.toString()}",
                style = MaterialTheme.typography.bodyMedium,
                color = pal.text,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                OutlinedButton(
                    onClick = { vm.updateGlobal(g.copy(midiChannel = 0)) },
                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("Omni", style = MaterialTheme.typography.labelSmall, color = pal.text) }
                OutlinedButton(
                    onClick = { vm.updateGlobal(g.copy(midiChannel = (g.midiChannel + 16) % 17)) },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("-", style = MaterialTheme.typography.labelMedium, color = pal.text) }
                OutlinedButton(
                    onClick = { vm.updateGlobal(g.copy(midiChannel = (g.midiChannel + 1) % 17)) },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("+", style = MaterialTheme.typography.labelMedium, color = pal.text) }
            }
        }

        Text("MIDI Input Source", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        // Display order: All | TRS | USB | BLE; wire encoding: 0=TRS, 1=USB, 2=BLE, 3=All
        val midiSrcWireByUi = listOf(3, 0, 1, 2)
        val midiSrcUiIdx = midiSrcWireByUi.indexOf(g.midiInSource.coerceIn(0, 3)).coerceAtLeast(0)
        SettingsSegmented(
            options = listOf("All", "TRS", "USB", "BLE"),
            selectedIndex = midiSrcUiIdx,
            onSelect = { uiIdx -> vm.updateGlobal(g.copy(midiInSource = midiSrcWireByUi[uiIdx])) },
            accentColor = pal.accent,
        )

        Text("MIDI CC Profile", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Factory CC Map", "Custom"),
            selectedIndex = g.midiCcProfile.coerceIn(0, 1),
            onSelect = { vm.updateGlobal(g.copy(midiCcProfile = it)) },
            accentColor = pal.accent,
        )

        SettingsSwitchRow(
            label = "MIDI TX Feedback",
            checked = g.midiTxFeedback,
            onCheckedChange = { vm.updateGlobal(g.copy(midiTxFeedback = it)) },
            accentColor = pal.accent,
        )
        SettingsSwitchRow(
            label = "MIDI Clock Delay Sync",
            checked = g.midiClockSync,
            onCheckedChange = { vm.updateGlobal(g.copy(midiClockSync = it)) },
            accentColor = pal.accent,
        )

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .background(pal.surfaceDark)
                .border(1.dp, pal.border, RoundedCornerShape(8.dp))
                .padding(10.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text("BT MIDI Controller Bridge", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, color = pal.accent)
            Text(
                vm.btBridgeConnectedName?.let { "Bridged: $it (${vm.btBridgeRxCount} fwd)" }
                    ?: "Pair wireless BLE MIDI foot controller -> GP-150",
                style = MaterialTheme.typography.labelSmall,
                color = if (vm.btBridgeConnectedName != null) pal.green else pal.muted,
            )
            if (vm.btBridgeConnectedName != null) {
                OutlinedButton(
                    onClick = { vm.disconnectBtMidiController() },
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("Disconnect", color = pal.text) }
            } else {
                OutlinedButton(
                    onClick = { vm.scanBtMidiControllers(context) },
                    enabled = !vm.btBridgeScanning,
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text(if (vm.btBridgeScanning) "Scanning..." else "Scan BT Pedal", color = pal.text) }
            }
            if (vm.btBridgeDevices.isNotEmpty() && vm.btBridgeConnectedName == null) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    for (dev in vm.btBridgeDevices.take(4)) {
                        OutlinedButton(
                            onClick = { vm.connectBtMidiController(context, dev) },
                            modifier = Modifier.heightIn(min = 44.dp),
                        ) {
                            Text("${dev.name} (${dev.rssi}dBm)", style = MaterialTheme.typography.labelSmall, color = pal.text)
                        }
                    }
                }
            }
        }

        if (onOpenMidiEditor != null) {
            OutlinedButton(
                onClick = onOpenMidiEditor,
                border = BorderStroke(1.dp, pal.accent),
                modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
            ) {
                Text("Open Visual 2x6 MIDI Editor >", color = pal.accent, fontWeight = FontWeight.SemiBold)
            }
        } else {
            Text(
                "Tip: Open the MIDI tab for the Visual 2x6 MIDI Editor.",
                style = MaterialTheme.typography.labelSmall,
                color = pal.muted,
            )
        }

        SettingsSubHeader("EXPRESSION (EXP 1-A / 1-B)", pal.accent)

        Text("EXP/FS 6.35mm Jack Mode", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Dual FS", "Ext EXP", "TRS MIDI"),
            selectedIndex = g.extJackMode.coerceIn(0, 2),
            onSelect = { m ->
                val nextSrc = when {
                    m != 1 -> 0
                    g.expSource == 0 -> 2
                    else -> g.expSource
                }
                vm.updateGlobal(g.copy(extJackMode = m, expSource = nextSrc))
            },
            accentColor = pal.accent,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Surface(
                color = (if (vm.exp1BActive) pal.amber else pal.accent).copy(alpha = 0.2f),
                border = BorderStroke(1.dp, if (vm.exp1BActive) pal.amber else pal.accent),
                shape = RoundedCornerShape(8.dp),
            ) {
                Text(
                    if (vm.exp1BActive) "Active: EXP 1-B" else "Active: EXP 1-A",
                    style = MaterialTheme.typography.labelSmall,
                    color = if (vm.exp1BActive) pal.amber else pal.accent,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                )
            }
            OutlinedButton(
                onClick = { vm.applyQuickVolWahExp() },
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
                modifier = Modifier.heightIn(min = 44.dp),
            ) { Text("Quick: VOL <-> WAH", style = MaterialTheme.typography.labelSmall, color = pal.text) }
        }

        Text("EXP1-A Target", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            BlockCatalog.EXP_TARGETS.forEachIndexed { idx, lbl ->
                FilterChip(
                    selected = g.expTarget == idx,
                    onClick = { vm.updateGlobal(g.copy(expTarget = idx)) },
                    label = { Text(lbl) },
                    modifier = Modifier.heightIn(min = 44.dp),
                )
            }
        }

        Text("EXP1-B Target", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            BlockCatalog.EXP_TARGETS.forEachIndexed { idx, lbl ->
                FilterChip(
                    selected = g.exp1BTarget == idx,
                    onClick = { vm.updateGlobal(g.copy(exp1BTarget = idx)) },
                    label = { Text(lbl) },
                    modifier = Modifier.heightIn(min = 44.dp),
                )
            }
        }

        if (g.extJackMode == 1) {
            Text("EXP Source", style = MaterialTheme.typography.labelMedium, color = pal.muted)
            SettingsSegmented(
                options = listOf("Built-In", "Ext EXP", "Both"),
                selectedIndex = g.expSource.coerceIn(0, 2),
                onSelect = { src -> vm.updateGlobal(g.copy(expSource = src)) },
                accentColor = pal.accent,
            )
            Text("EXP2 (External) Target", style = MaterialTheme.typography.labelMedium, color = pal.muted)
            Row(
                modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                BlockCatalog.EXP_TARGETS.forEachIndexed { idx, lbl ->
                    FilterChip(
                        selected = g.exp2Target == idx,
                        onClick = { vm.updateGlobal(g.copy(exp2Target = idx)) },
                        label = { Text(lbl) },
                        modifier = Modifier.heightIn(min = 44.dp),
                    )
                }
            }
        }

        Text("EXP Curve & Calibration", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Lin", "Log", "S-Curve", "Exp"),
            selectedIndex = g.expCurve.coerceIn(0, 3),
            onSelect = { vm.updateGlobal(g.copy(expCurve = it)) },
            accentColor = pal.accent,
        )
        SettingsSwitchRow(
            label = "EXP Invert Polarity",
            checked = g.expInvert,
            onCheckedChange = { vm.updateGlobal(g.copy(expInvert = it)) },
            accentColor = pal.accent,
        )
        Text(
            "EXP1 Cal: ${g.expCalMin}..${g.expCalMax}" +
                if (g.extJackMode == 1) "  |  EXP2 Cal: ${g.exp2CalMin}..${g.exp2CalMax}" else "",
            style = MaterialTheme.typography.labelSmall,
            color = pal.muted,
        )
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Slider(
                value = g.expCalMin.coerceIn(0, 2000).toFloat(),
                onValueChange = { vm.updateGlobal(g.copy(expCalMin = it.roundToInt().coerceIn(0, 2000))) },
                valueRange = 0f..2000f,
                modifier = Modifier.weight(1f),
            )
            Slider(
                value = g.expCalMax.coerceIn(2000, 4095).toFloat(),
                onValueChange = { vm.updateGlobal(g.copy(expCalMax = it.roundToInt().coerceIn(2000, 4095))) },
                valueRange = 2000f..4095f,
                modifier = Modifier.weight(1f),
            )
        }

        for ((ei, elbl) in listOf(0 to "EXP 1-A Slot", 1 to "EXP 1-B Slot")) {
            val ea = cm.exp.getOrElse(ei) { ExpAssign() }
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "$elbl: #${ea.slot + 1} ${BlockCatalog.SLOT_NAMES.getOrElse(ea.slot) { "BLK" }}",
                    style = MaterialTheme.typography.bodySmall,
                    color = pal.text,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedButton(
                        onClick = {
                            val nextExp = cm.exp.toMutableList()
                            nextExp[ei] = ea.copy(slot = (ea.slot + 11) % 12)
                            vm.updateCtrlMap(cm.copy(exp = nextExp))
                        },
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                        modifier = Modifier.heightIn(min = 44.dp),
                    ) { Text("-", style = MaterialTheme.typography.labelMedium, color = pal.text) }
                    OutlinedButton(
                        onClick = {
                            val nextExp = cm.exp.toMutableList()
                            nextExp[ei] = ea.copy(slot = (ea.slot + 1) % 12)
                            vm.updateCtrlMap(cm.copy(exp = nextExp))
                        },
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                        modifier = Modifier.heightIn(min = 44.dp),
                    ) { Text("+", style = MaterialTheme.typography.labelMedium, color = pal.text) }
                }
            }
        }

        Text("EXP 1-B Auto-Action", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Toggle 1-B Slot", "Custom Mask", "None"),
            selectedIndex = cm.exp1BAutoAction.coerceIn(0, 2),
            onSelect = { idx -> vm.updateCtrlMap(cm.copy(exp1BAutoAction = idx)) },
            accentColor = pal.accent,
        )

        Text(
            "EXP1 Auto-Engage: ${if (g.expAutoEngage <= 0) "Off" else "${g.expAutoEngage}%"}",
            style = MaterialTheme.typography.labelMedium,
            color = pal.text,
        )
        Slider(
            value = g.expAutoEngage.toFloat(),
            onValueChange = { vm.updateGlobal(g.copy(expAutoEngage = it.roundToInt().coerceIn(0, 95))) },
            valueRange = 0f..95f,
        )

        Text(
            "EXP1 Toe-Press Sensitivity (1-A <-> 1-B): ${if (g.exp1ToeThresh <= 0) "Off" else "${g.exp1ToeThresh}%"}",
            style = MaterialTheme.typography.labelMedium,
            color = pal.text,
        )
        Slider(
            value = g.exp1ToeThresh.toFloat(),
            onValueChange = { vm.updateGlobal(g.copy(exp1ToeThresh = it.roundToInt().coerceIn(0, 100))) },
            valueRange = 0f..100f,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                "EXP1 Hard-Press Cal: ${if (g.exp1ToeCalRaw <= 0) "Auto" else "RAW ${g.exp1ToeCalRaw}"}",
                style = MaterialTheme.typography.labelMedium,
                color = pal.text,
                modifier = Modifier.weight(1f),
            )
            OutlinedButton(
                onClick = { vm.updateGlobal(g.copy(exp1ToeCalRaw = 0)) },
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                modifier = Modifier.heightIn(min = 44.dp),
            ) {
                Text("Auto", style = MaterialTheme.typography.labelMedium, color = pal.text)
            }
        }
        Slider(
            value = g.exp1ToeCalRaw.toFloat(),
            onValueChange = { vm.updateGlobal(g.copy(exp1ToeCalRaw = it.roundToInt().coerceIn(0, 4095))) },
            valueRange = 0f..4095f,
        )

        Text(
            "EXP2 Auto-Engage: ${if (g.exp2AutoEngage <= 0) "Off" else "${g.exp2AutoEngage}%"}",
            style = MaterialTheme.typography.labelMedium,
            color = pal.text,
        )
        Slider(
            value = g.exp2AutoEngage.toFloat(),
            onValueChange = { vm.updateGlobal(g.copy(exp2AutoEngage = it.roundToInt().coerceIn(0, 95))) },
            valueRange = 0f..95f,
        )

        Text("EXP1 Position Auto-Engage", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Off", "Heel-Off", "Toe-Off"),
            selectedIndex = g.exp1AutoEngageMode.coerceIn(0, 2),
            onSelect = { m -> vm.updateGlobal(g.copy(exp1AutoEngageMode = m)) },
            accentColor = pal.accent,
        )
        Text("EXP2 Position Auto-Engage", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Off", "Heel-Off", "Toe-Off"),
            selectedIndex = g.exp2AutoEngageMode.coerceIn(0, 2),
            onSelect = { m -> vm.updateGlobal(g.copy(exp2AutoEngageMode = m)) },
            accentColor = pal.accent,
        )

        Text(
            "Auto-Engage Deadzone: ${g.expAutoDeadzone}%  |  Delay: ${g.expDisengageDelay10Ms * 10} ms",
            style = MaterialTheme.typography.labelSmall,
            color = pal.muted,
        )
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Slider(
                value = g.expAutoDeadzone.toFloat(),
                onValueChange = { vm.updateGlobal(g.copy(expAutoDeadzone = it.roundToInt().coerceIn(2, 20))) },
                valueRange = 2f..20f,
                modifier = Modifier.weight(1f),
            )
            Slider(
                value = g.expDisengageDelay10Ms.toFloat(),
                onValueChange = { vm.updateGlobal(g.copy(expDisengageDelay10Ms = it.roundToInt().coerceIn(25, 60))) },
                valueRange = 25f..60f,
                modifier = Modifier.weight(1f),
            )
        }

        Text("EXP 1-A / 1-B 4-Target Morph", style = MaterialTheme.typography.labelMedium, color = pal.accent, fontWeight = FontWeight.SemiBold)
        for ((isB, label) in listOf(false to "1-A", true to "1-B")) {
            val list = if (isB) cm.exp1BMorph else cm.exp1AMorph
            for (ti in 0 until 4) {
                val t = list.getOrElse(ti) { ExpMorphTarget() }
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        StudioCompactSwitch(
                            checked = t.enabled,
                            onCheckedChange = { en ->
                                val nl = list.toMutableList()
                                nl[ti] = t.copy(enabled = en)
                                vm.updateCtrlMap(if (isB) cm.copy(exp1BMorph = nl) else cm.copy(exp1AMorph = nl))
                            },
                            accentColor = pal.accent,
                        )
                        Text(
                            "$label T${ti + 1}: #${t.slot + 1} P${t.param} ${t.minTenths / 10}-${t.maxTenths / 10}%",
                            style = MaterialTheme.typography.labelSmall,
                            color = pal.text,
                            modifier = Modifier.weight(1f),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        val cLbl = when (t.curve) {
                            1 -> "Log"
                            2 -> "Exp"
                            else -> "Lin"
                        }
                        OutlinedButton(
                            onClick = {
                                val nl = list.toMutableList()
                                nl[ti] = t.copy(curve = (t.curve + 1) % 3)
                                vm.updateCtrlMap(if (isB) cm.copy(exp1BMorph = nl) else cm.copy(exp1AMorph = nl))
                            },
                            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                            modifier = Modifier.heightIn(min = 44.dp),
                        ) { Text(cLbl, style = MaterialTheme.typography.labelSmall, color = pal.text) }
                    }
                    if (t.enabled) {
                        Row(
                            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            val updateT: (ExpMorphTarget) -> Unit = { updated ->
                                val nl = list.toMutableList()
                                nl[ti] = updated
                                vm.updateCtrlMap(if (isB) cm.copy(exp1BMorph = nl) else cm.copy(exp1AMorph = nl))
                            }
                            listOf(
                                "S-" to { updateT(t.copy(slot = (t.slot + 11) % 12)) },
                                "S+" to { updateT(t.copy(slot = (t.slot + 1) % 12)) },
                                "P-" to { updateT(t.copy(param = (t.param + 17) % 18)) },
                                "P+" to { updateT(t.copy(param = (t.param + 1) % 18)) },
                                "Lo-" to { updateT(t.copy(minTenths = (t.minTenths - 50).coerceIn(0, 1000))) },
                                "Lo+" to { updateT(t.copy(minTenths = (t.minTenths + 50).coerceIn(0, 1000))) },
                                "Hi-" to { updateT(t.copy(maxTenths = (t.maxTenths - 50).coerceIn(0, 1000))) },
                                "Hi+" to { updateT(t.copy(maxTenths = (t.maxTenths + 50).coerceIn(0, 1000))) },
                            ).forEach { (btnLbl, act) ->
                                OutlinedButton(
                                    onClick = act,
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                                    modifier = Modifier.heightIn(min = 44.dp),
                                ) { Text(btnLbl, style = MaterialTheme.typography.labelSmall, color = pal.text) }
                            }
                        }
                    }
                }
            }
        }

        SettingsSubHeader("FOOTSWITCHES & LEDS", pal.accent)

        Text("Footswitch Mode", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Patch", "Stomp", "Scene", "Hybrid", "Setlist"),
            selectedIndex = g.footswitchMode.coerceIn(0, 4),
            onSelect = { vm.setFootswitchMode(it) },
            accentColor = pal.accent,
        )

        Text("FS A+B Hold", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Direct Looper", "Cycle Modes"),
            selectedIndex = g.fsAbHoldMode.coerceIn(0, GlobalSettings.FS_AB_HOLD_CYCLE_MODES),
            onSelect = { mode -> vm.updateGlobal(g.copy(fsAbHoldMode = mode)) },
            accentColor = pal.accent,
        )

        Text("Enabled Modes (at least 1 active)", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        val effMask = GlobalSettings.sanitizeEnabledFsModes(g.enabledFsModes)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            GlobalSettings.FS_MODE_LABELS.forEachIndexed { idx, lbl ->
                val bit = 1 shl idx
                val checked = (effMask and bit) != 0
                FilterChip(
                    selected = checked,
                    onClick = {
                        val toggled = effMask xor bit
                        if ((toggled and 0x1F) != 0) {
                            vm.updateGlobal(
                                g.copy(
                                    enabledFsModes = toggled,
                                    setlistInCycle = (toggled and 0x10) != 0,
                                ),
                            )
                        } else {
                            vm.showToast("Keep at least one footswitch mode enabled.")
                        }
                    },
                    label = { Text(lbl, maxLines = 1) },
                    modifier = Modifier.heightIn(min = 44.dp),
                )
            }
        }

        Text("Hybrid Layout", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        val hlIdx = g.hybridLayout.coerceIn(0, GlobalSettings.HYBRID_LAYOUT_SCENE_PRESET)
        SettingsSegmented(
            options = GlobalSettings.HYBRID_LAYOUT_LABELS,
            selectedIndex = hlIdx,
            onSelect = { layout -> vm.updateGlobal(g.copy(hybridLayout = layout)) },
            accentColor = pal.accent,
        )
        Text(
            GlobalSettings.HYBRID_LAYOUT_SUMMARIES[hlIdx],
            style = MaterialTheme.typography.labelSmall,
            color = pal.muted,
        )

        SettingsSwitchRow(
            label = "Include Setlist in Hold FS B",
            checked = g.setlistInCycle,
            onCheckedChange = { vm.updateGlobal(g.copy(setlistInCycle = it)) },
            accentColor = pal.accent,
        )

        Text("FS A / B LED Colors", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((fsIdx, fsLabel) in listOf(0 to "FS A", 1 to "FS B")) {
                val assign = vm.stomps.getOrElse(fsIdx) { StompAssign() }
                val col = ledColorForCode(assign.ledColor, pal)
                OutlinedButton(
                    onClick = { vm.saveStompSlot(fsIdx, assign.copy(ledColor = (assign.ledColor + 1) % 8)) },
                    border = BorderStroke(1.dp, col),
                    modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                ) {
                    Box(modifier = Modifier.size(10.dp).clip(CircleShape).background(col))
                    Spacer(Modifier.width(6.dp))
                    Text("$fsLabel: ${ledNameForCode(assign.ledColor)}", color = col, style = MaterialTheme.typography.labelSmall, maxLines = 1)
                }
            }
        }

        Text("Scene LED Colors (S1-S4)", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            val scColors = g.sceneLedColors
            for (sIdx in 0..3) {
                val code = scColors.getOrElse(sIdx) { 0 }.coerceIn(0, 7)
                val col = ledColorForCode(code, pal)
                OutlinedButton(
                    onClick = {
                        val next = MutableList(4) { i -> scColors.getOrElse(i) { 0 }.coerceIn(0, 7) }
                        next[sIdx] = (next[sIdx] + 1) % 8
                        vm.updateGlobal(g.copy(sceneLedColors = next))
                    },
                    border = BorderStroke(1.dp, col),
                    contentPadding = PaddingValues(horizontal = 4.dp, vertical = 4.dp),
                    modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                ) {
                    Box(modifier = Modifier.size(8.dp).clip(CircleShape).background(col))
                    Spacer(Modifier.width(4.dp))
                    Text("S${sIdx + 1}", color = col, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold)
                }
            }
        }
    }
}

@Composable
private fun TelemetryTile(
    label: String,
    value: String,
    sub: String,
    valueColor: Color,
    barFraction: Float? = null,
    modifier: Modifier = Modifier,
) {
    val pal = LocalStudioColors.current
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .background(pal.surfaceDark)
            .border(1.dp, pal.border, RoundedCornerShape(8.dp))
            .padding(10.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = pal.muted, fontWeight = FontWeight.Bold, maxLines = 1)
        Text(value, style = MaterialTheme.typography.titleMedium, color = valueColor, fontWeight = FontWeight.Bold, maxLines = 1)
        if (barFraction != null) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(6.dp)
                    .clip(RoundedCornerShape(3.dp))
                    .background(pal.canvas),
            ) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth(barFraction.coerceIn(0f, 1f))
                        .height(6.dp)
                        .background(valueColor),
                )
            }
        }
        Text(sub, style = MaterialTheme.typography.labelSmall, color = pal.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
internal fun EngineTelemetryBlock(
    vm: MainViewModel,
    expanded: Boolean,
    onToggleExpand: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val pal = LocalStudioColors.current
    val g = vm.global
    SettingsBlockCard(
        title = "3. ENGINE & TELEMETRY",
        subtitle = "CPU mode, IR length & precision, live DSP stats",
        accentColor = pal.teal,
        expanded = expanded,
        onToggleExpand = onToggleExpand,
        modifier = modifier,
    ) {
        SettingsSubHeader("CPU & IR ENGINE", pal.teal)

        Text("CPU Power Mode", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        val cpuModes = listOf("Auto", "Eco", "600", "720", "792", "864")
        SettingsSegmented(
            options = cpuModes,
            selectedIndex = g.cpuMode.coerceIn(0, cpuModes.lastIndex),
            onSelect = { idx -> vm.updateGlobal(g.copy(cpuMode = idx)) },
            accentColor = pal.accentOrange,
        )

        Text("IR Length (persists across presets)", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        val irIdx = when (vm.irTaps) {
            512 -> 0
            2048 -> 2
            else -> 1
        }
        SettingsSegmented(
            options = listOf("512", "1024", "2048"),
            selectedIndex = irIdx,
            onSelect = { idx ->
                val taps = when (idx) {
                    0 -> 512
                    2 -> 2048
                    else -> 1024
                }
                vm.setIrLengthTaps(taps)
            },
            accentColor = pal.teal,
        )

        val is44k = vm.irSampleRate < 46_000
        Text("IR Precision", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("48.0 kHz", "44.1 kHz"),
            selectedIndex = if (is44k) 1 else 0,
            onSelect = { idx -> vm.setCabIrPrecision44k(idx == 1) },
            accentColor = pal.teal,
        )

        SettingsSwitchRow(
            label = "Extra-Fine Knob Step (0.1)",
            checked = g.fineParamStep,
            onCheckedChange = { vm.updateGlobal(g.copy(fineParamStep = it)) },
            accentColor = pal.teal,
        )
        SettingsSwitchRow(
            label = "Auto-Save Preset on Switch",
            checked = g.autoSavePreset,
            onCheckedChange = { vm.updateGlobal(g.copy(autoSavePreset = it)) },
            accentColor = pal.teal,
        )

        SettingsSubHeader("LIVE TELEMETRY", pal.teal)

        val dsp = vm.dspLoadPct.coerceIn(0f, 100f)
        val dspColor = when {
            dsp >= 85f -> pal.red
            dsp >= 65f -> pal.amber
            else -> pal.green
        }
        val mhzLabel = when (g.cpuMode) {
            1 -> "528 MHz"
            2 -> "600 MHz"
            3 -> "720 MHz"
            4 -> "792 MHz"
            5 -> "864 MHz"
            else -> "AUTO"
        }
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TelemetryTile(
                label = "DSP %",
                value = if (vm.connectionKind == TransportKind.DEMO) "Demo" else "%.1f%%".format(dsp),
                sub = "${vm.irTaps}t · ${if (is44k) "44.1" else "48.0"} kHz",
                valueColor = if (vm.connectionKind == TransportKind.DEMO) pal.muted else dspColor,
                barFraction = if (vm.connectionKind == TransportKind.DEMO) 0f else (dsp / 100f),
                modifier = Modifier.weight(1f),
            )
            TelemetryTile(
                label = "ACTIVE MHz",
                value = mhzLabel,
                sub = "Configured target",
                valueColor = pal.accent,
                modifier = Modifier.weight(1f),
            )
        }
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TelemetryTile(
                label = "DIE TEMP °C",
                value = "—",
                sub = "Not in wire telemetry",
                valueColor = pal.muted,
                modifier = Modifier.weight(1f),
            )
            TelemetryTile(
                label = "OVERRUNS X/Y",
                value = if (vm.meterClip) "CLIP" else "—",
                sub = if (vm.meterClip) "Output clip latched" else "Not in wire telemetry",
                valueColor = if (vm.meterClip) pal.red else pal.muted,
                modifier = Modifier.weight(1f),
            )
        }
        SettingsMeterBar("Input Peak", vm.inputPeakLinear)
        SettingsMeterBar("Output Peak", vm.outputPeakLinear)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun LooperRhythmBlock(
    vm: MainViewModel,
    expanded: Boolean,
    onToggleExpand: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val pal = LocalStudioColors.current
    val g = vm.global
    val dr = vm.drum
    val lp = vm.looper

    SettingsBlockCard(
        title = "4. LOOPER & RHYTHM",
        subtitle = "Looper routing & sync, 16-groove drum machine",
        accentColor = pal.green,
        expanded = expanded,
        onToggleExpand = onToggleExpand,
        modifier = modifier,
    ) {
        SettingsSubHeader("LOOPER", pal.green)

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Placement", style = MaterialTheme.typography.labelMedium, color = pal.muted)
            Surface(
                color = pal.surfaceDark,
                border = BorderStroke(1.dp, pal.green.copy(alpha = 0.6f)),
                shape = RoundedCornerShape(6.dp),
            ) {
                Text(
                    lp.state.tag,
                    style = MaterialTheme.typography.labelSmall,
                    color = pal.green,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
                )
            }
        }
        SettingsSegmented(
            options = listOf("Pre-FX", "Post-FX"),
            selectedIndex = if (lp.postFx) 1 else 0,
            onSelect = { idx -> vm.updateLooperConfig(lp.levelPct, lp.feedbackPct, idx == 1) },
            accentColor = pal.green,
        )

        Text("Looper Sync", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Free", "Bar-Quantized"),
            selectedIndex = if (g.looperBarSync) 1 else 0,
            onSelect = { idx -> vm.updateGlobal(g.copy(looperBarSync = idx == 1)) },
            accentColor = pal.green,
        )

        Text("Loop Level: ${lp.levelPct}%  |  Feedback: ${lp.feedbackPct}%", style = MaterialTheme.typography.labelSmall, color = pal.muted)
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Slider(
                value = lp.levelPct.toFloat(),
                onValueChange = { vm.updateLooperConfig(it.roundToInt().coerceIn(0, 100), lp.feedbackPct, lp.postFx) },
                valueRange = 0f..100f,
                modifier = Modifier.weight(1f),
            )
            Slider(
                value = lp.feedbackPct.toFloat(),
                onValueChange = { vm.updateLooperConfig(lp.levelPct, it.roundToInt().coerceIn(0, 100), lp.postFx) },
                valueRange = 0f..100f,
                modifier = Modifier.weight(1f),
            )
        }

        SettingsSubHeader("DRUM / METRONOME", pal.green)

        SettingsSwitchRow(
            label = "Drum Play",
            checked = dr.enabled,
            onCheckedChange = { vm.updateDrum(dr.copy(enabled = it)) },
            accentColor = pal.green,
        )
        SettingsSwitchRow(
            label = "Tempo Sync",
            checked = dr.sync,
            onCheckedChange = { vm.updateDrum(dr.copy(sync = it)) },
            accentColor = pal.green,
        )
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            DrumState.STYLE_NAMES.forEachIndexed { idx, nm ->
                FilterChip(
                    selected = dr.style == idx,
                    onClick = { vm.updateDrum(dr.copy(style = idx)) },
                    label = { Text(nm, style = MaterialTheme.typography.labelSmall) },
                    modifier = Modifier.heightIn(min = 44.dp),
                )
            }
        }
        Text(
            "BPM: ${dr.bpm}  |  Volume: ${dr.volume}%  |  Tone: ${g.drumTone}%",
            style = MaterialTheme.typography.labelSmall.copy(fontFeatureSettings = "tnum"),
            color = pal.muted,
        )
        Slider(value = dr.bpm.toFloat(), onValueChange = { vm.updateDrum(dr.copy(bpm = it.roundToInt().coerceIn(40, 250))) }, valueRange = 40f..250f)
        Slider(value = dr.volume.toFloat(), onValueChange = { vm.updateDrum(dr.copy(volume = it.roundToInt().coerceIn(0, 100))) }, valueRange = 0f..100f)
        Slider(value = g.drumTone.toFloat(), onValueChange = { vm.updateGlobal(g.copy(drumTone = it.roundToInt().coerceIn(0, 100))) }, valueRange = 0f..100f)
        Text("Drum Output Route", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Main + Phones", "Phones Only"),
            selectedIndex = if (g.drumPhonesOnly) 1 else 0,
            onSelect = { idx -> vm.updateGlobal(g.copy(drumPhonesOnly = idx == 1)) },
            accentColor = pal.green,
        )
    }
}

@Composable
internal fun AppearanceUiBlock(
    vm: MainViewModel,
    expanded: Boolean,
    onToggleExpand: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val pal = LocalStudioColors.current
    val g = vm.global

    SettingsBlockCard(
        title = "5. APPEARANCE & UI",
        subtitle = "Theme swatches, LCD brightness, default MIDI/Stomp view",
        accentColor = pal.accentOrange,
        expanded = expanded,
        onToggleExpand = onToggleExpand,
        modifier = modifier,
    ) {
        Text("Suite Theme", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            val shortNames = listOf("Graphite", "Amber", "OLED", "Slate")
            SuiteTheme.entries.forEachIndexed { idx, theme ->
                val preview = paletteFor(theme)
                val sel = vm.selectedTheme == theme
                Surface(
                    color = preview.cardDark,
                    border = BorderStroke(if (sel) 2.dp else 1.dp, if (sel) preview.accentOrange else pal.border),
                    shape = RoundedCornerShape(10.dp),
                    modifier = Modifier
                        .weight(1f)
                        .heightIn(min = 56.dp)
                        .clip(RoundedCornerShape(10.dp))
                        .clickable { vm.setSuiteTheme(theme) },
                ) {
                    Column(
                        modifier = Modifier.padding(6.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                            Box(Modifier.size(10.dp).clip(CircleShape).background(preview.accentOrange))
                            Box(Modifier.size(10.dp).clip(CircleShape).background(preview.accent))
                            Box(Modifier.size(10.dp).clip(CircleShape).background(preview.teal))
                        }
                        Text(
                            shortNames.getOrElse(idx) { theme.label },
                            style = MaterialTheme.typography.labelSmall,
                            color = preview.text,
                            fontWeight = if (sel) FontWeight.Bold else FontWeight.Medium,
                            maxLines = 1,
                        )
                    }
                }
            }
        }
        SettingsSegmented(
            options = listOf("Graphite", "Amber", "OLED", "Slate"),
            selectedIndex = SuiteTheme.entries.indexOf(vm.selectedTheme).coerceAtLeast(0),
            onSelect = { idx -> vm.setSuiteTheme(SuiteTheme.entries[idx]) },
            accentColor = pal.accentOrange,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Pedal Screen Brightness", style = MaterialTheme.typography.bodyMedium, color = pal.text)
            Text("${g.lcdBrightness}%", style = MaterialTheme.typography.labelMedium, color = pal.accentOrange, fontWeight = FontWeight.Bold)
        }
        Slider(
            value = g.lcdBrightness.coerceIn(10, 100).toFloat(),
            onValueChange = { vm.updateGlobal(g.copy(lcdBrightness = it.roundToInt().coerceIn(10, 100))) },
            valueRange = 10f..100f,
        )

        Text("Default Stomp / MIDI View", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Visual", "List"),
            selectedIndex = if (vm.defaultStompVisual) 0 else 1,
            onSelect = { idx -> vm.updateDefaultStompVisual(idx == 0) },
            accentColor = pal.accentOrange,
        )
    }
}

@Composable
private fun QuickKnobPickerRow(
    title: String,
    values: List<Int>,
    defaults: List<Int>,
    onChange: (List<Int>) -> Unit,
) {
    val pal = LocalStudioColors.current
    Column(verticalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(title, style = MaterialTheme.typography.labelMedium, color = pal.text, fontWeight = FontWeight.SemiBold)
            OutlinedButton(
                onClick = { onChange(defaults) },
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                modifier = Modifier.heightIn(min = 44.dp),
            ) {
                Text("Reset", style = MaterialTheme.typography.labelSmall, color = pal.muted)
            }
        }
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (slot in 0 until 3) {
                val cur = values.getOrElse(slot) { defaults[slot] }.coerceIn(0, GlobalSettings.QUICK_KNOB_TARGET_COUNT - 1)
                var expanded by remember(title, slot) { mutableStateOf(false) }
                Box(modifier = Modifier.weight(1f)) {
                    OutlinedButton(
                        onClick = { expanded = true },
                        contentPadding = PaddingValues(horizontal = 6.dp, vertical = 6.dp),
                        modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
                    ) {
                        Column(horizontalAlignment = Alignment.CenterHorizontally) {
                            Text("K${slot + 1}", style = MaterialTheme.typography.labelSmall, color = pal.muted)
                            Text(
                                GlobalSettings.QUICK_KNOB_NAMES.getOrElse(cur) { "P-VOL" },
                                style = MaterialTheme.typography.labelSmall,
                                color = pal.accent,
                                fontWeight = FontWeight.Bold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                    DropdownMenu(
                        expanded = expanded,
                        onDismissRequest = { expanded = false },
                        modifier = Modifier.background(pal.surfaceDark),
                    ) {
                        GlobalSettings.QUICK_KNOB_NAMES.forEachIndexed { targetIdx, name ->
                            DropdownMenuItem(
                                text = {
                                    Text(
                                        name,
                                        color = if (targetIdx == cur) pal.amber else pal.text,
                                        fontWeight = if (targetIdx == cur) FontWeight.Bold else FontWeight.Normal,
                                    )
                                },
                                onClick = {
                                    expanded = false
                                    val next = List(3) { i ->
                                        if (i == slot) targetIdx else values.getOrElse(i) { defaults[i] }
                                    }
                                    onChange(next)
                                },
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun HardwareKnobsEditorContent(
    vm: MainViewModel,
    onOpenLcdMaker: (() -> Unit)? = null,
) {
    val g = vm.global
    val customLcd by vm.customLcdLayout.collectAsState()
    val pal = LocalStudioColors.current
    Column(verticalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxWidth()) {
        LiveKnobTargetRow(
            vm = vm,
            title = "Edit / Rig Knobs (K1 / K2 / K3)",
            values = g.homeQuickKnobs,
            defaults = GlobalSettings.DEFAULT_HOME_QUICK_KNOBS,
            onChange = { next -> vm.updateGlobal(g.copy(homeQuickKnobs = next)) },
        )
        LiveKnobTargetRow(
            vm = vm,
            title = "Simplified Knobs (K1 / K2 / K3)",
            values = g.fssdQuickKnobs,
            defaults = GlobalSettings.DEFAULT_FSSD_QUICK_KNOBS,
            onChange = { next -> vm.updateGlobal(g.copy(fssdQuickKnobs = next)) },
        )
        LiveKnobTargetRow(
            vm = vm,
            title = "Custom View Knobs (K1 / K2 / K3)",
            values = customLcd.knobTargets,
            defaults = GlobalSettings.DEFAULT_FSSD_QUICK_KNOBS,
            onChange = { next -> vm.saveCustomLcdLayout(customLcd.copy(knobTargets = next)) },
        )
        if (onOpenLcdMaker != null) {
            OutlinedButton(
                onClick = onOpenLcdMaker,
                border = BorderStroke(1.dp, pal.accentOrange),
                modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
            ) {
                Text("Open LCD GUI Maker >", color = pal.accentOrange, fontWeight = FontWeight.Bold)
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun DeviceFirmwareBlock(
    vm: MainViewModel,
    expanded: Boolean,
    onToggleExpand: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val pal = LocalStudioColors.current
    val g = vm.global
    val clipboard = LocalClipboardManager.current
    val sl = vm.activeSetlist
    var newSongName by remember { mutableStateOf("") }
    var newSongPreset by remember { mutableIntStateOf(1) }
    var shareText by remember { mutableStateOf("") }
    var shareStatus by remember { mutableStateOf("") }
    var pendingResetScope by remember { mutableStateOf<Int?>(null) }

    SettingsBlockCard(
        title = "6. DEVICE & FIRMWARE",
        subtitle = "Power, wireless, OTA / USB-C updates, setlists, share, reset",
        accentColor = pal.red,
        expanded = expanded,
        onToggleExpand = onToggleExpand,
        modifier = modifier,
    ) {
        SettingsSubHeader("POWER & WIRELESS", pal.accent)

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .background(pal.surfaceDark)
                .border(1.dp, pal.border, RoundedCornerShape(8.dp))
                .padding(10.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column {
                Text("Battery", style = MaterialTheme.typography.labelSmall, color = pal.muted, fontWeight = FontWeight.Bold)
                Text(
                    if (vm.batteryPct in 0..100) "${vm.batteryPct}%  ·  mV: —" else "—  (connect pedal)",
                    style = MaterialTheme.typography.titleSmall,
                    color = when {
                        vm.batteryCharging -> pal.green
                        vm.batteryPct in 0..24 -> pal.red
                        vm.batteryPct in 25..100 -> pal.text
                        else -> pal.muted
                    },
                    fontWeight = FontWeight.Bold,
                )
            }
            Surface(
                color = (if (vm.batteryCharging) pal.green else pal.border).copy(alpha = 0.2f),
                shape = RoundedCornerShape(8.dp),
            ) {
                Text(
                    if (vm.batteryCharging) "CHARGING" else "BATTERY",
                    style = MaterialTheme.typography.labelSmall,
                    color = if (vm.batteryCharging) pal.green else pal.muted,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                )
            }
        }

        Text("USB Charge Mode", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        SettingsSegmented(
            options = listOf("Charge", "No Power", "Reverse"),
            selectedIndex = g.usbCharge.coerceIn(0, 2),
            onSelect = { vm.updateGlobal(g.copy(usbCharge = it)) },
            accentColor = pal.accent,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Bluetooth Audio Vol", style = MaterialTheme.typography.bodyMedium, color = pal.text)
            Text("${g.btVol}%", style = MaterialTheme.typography.labelMedium, color = pal.accent, fontWeight = FontWeight.Bold)
        }
        Slider(
            value = g.btVol.coerceIn(0, 100).toFloat(),
            onValueChange = { vm.updateGlobal(g.copy(btVol = it.roundToInt().coerceIn(0, 100))) },
            valueRange = 0f..100f,
        )
        Text(
            "Enable/disable Bluetooth radio from GP-150 Setup -> System menu.",
            style = MaterialTheme.typography.labelSmall,
            color = pal.muted,
        )

        SettingsSubHeader("DISPLAY & HARDWARE KNOBS", pal.accentOrange)

        var showLcdMaker by remember { mutableStateOf(false) }
        if (showLcdMaker) {
            CustomLcdMakerDialog(vm = vm, onDismiss = { showLcdMaker = false })
        }

        Text("Default View", style = MaterialTheme.typography.labelMedium, color = pal.muted)
        val viewOrder = GlobalSettings.VIEW_MODE_CYCLE_ORDER
        SettingsSegmented(
            options = viewOrder.map { GlobalSettings.startupViewLabel(it) },
            selectedIndex = viewOrder.indexOf(g.startupView).let { if (it < 0) 1 else it },
            onSelect = { segIdx -> vm.updateGlobal(g.copy(startupView = viewOrder[segIdx])) },
            accentColor = pal.accentOrange,
        )
        HardwareKnobsEditorContent(
            vm = vm,
            onOpenLcdMaker = { showLcdMaker = true },
        )

        SettingsSubHeader("FIRMWARE & UPDATES", pal.accent)

        val latestRel = vm.latestOtaRelease
        val installedVer = vm.installedFwVersion
        val fwUpdateAvail = latestRel != null &&
            vm.connectionKind != TransportKind.DEMO &&
            installedVer != null &&
            OtaUpdater.evaluateOtaCheckWithIdentity(
                installedVer,
                vm.installedFwBuildId,
                vm.installedFwGitHash,
                Result.success(latestRel),
            ) is OtaCheckState.UpdateAvailable
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    "FW: ${installedVer?.let { "v$it" } ?: "—"}",
                    style = MaterialTheme.typography.bodyMedium,
                    color = pal.text,
                    fontWeight = FontWeight.Bold,
                )
                val meta = buildString {
                    if (vm.installedFwBuildId > 0L) append("Build #${vm.installedFwBuildId}")
                    vm.installedFwGitHash?.takeIf { it.isNotBlank() }?.let {
                        if (isNotEmpty()) append(" · ")
                        append(it.take(8))
                    }
                }
                if (meta.isNotEmpty()) {
                    Text(meta, style = MaterialTheme.typography.labelSmall, color = pal.muted)
                }
            }
            if (fwUpdateAvail) {
                Surface(
                    color = pal.amber.copy(alpha = 0.2f),
                    border = BorderStroke(1.dp, pal.amber),
                    shape = RoundedCornerShape(8.dp),
                ) {
                    Text(
                        "UPDATE",
                        color = pal.amber,
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = FontWeight.Bold,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                    )
                }
            }
        }
        OtaCard(vm)

        SettingsSubHeader("BACKUP & TOOLS", pal.red)

        Text("Setlist & Song Mode", style = MaterialTheme.typography.labelMedium, color = pal.accent, fontWeight = FontWeight.Bold)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            for (i in 0 until 8) {
                FilterChip(
                    selected = vm.activeSetlistIdx == i,
                    onClick = { vm.loadSetlist(i) },
                    label = { Text("S${i + 1}", style = MaterialTheme.typography.labelSmall) },
                    modifier = Modifier.heightIn(min = 44.dp),
                )
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(
                onClick = { vm.loadSetlist(vm.activeSetlistIdx) },
                modifier = Modifier.heightIn(min = 44.dp),
            ) { Text("Load", color = pal.text) }
            Button(
                onClick = { vm.saveActiveSetlist() },
                colors = ButtonDefaults.buttonColors(containerColor = pal.accent, contentColor = pal.canvas),
                modifier = Modifier.heightIn(min = 44.dp),
            ) { Text("Save to Pedal", fontWeight = FontWeight.Bold) }
        }
        if (vm.setlistStatus.isNotBlank()) {
            Text(vm.setlistStatus, style = MaterialTheme.typography.labelSmall, color = pal.muted)
        }
        if (sl.songCount == 0) {
            Text(
                "No songs in this setlist yet. Add a song below or tap Load to fetch from the pedal.",
                style = MaterialTheme.typography.bodySmall,
                color = pal.muted,
            )
        }
        for (si in 0 until sl.songCount.coerceIn(0, 32)) {
            val song = sl.songs[si]
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    "${si + 1}. ${song.name.ifBlank { "Song ${si + 1}" }} (P%03d S${song.defaultScene + 1})".format(song.presetIdx),
                    style = MaterialTheme.typography.bodySmall,
                    color = pal.text,
                    modifier = Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                OutlinedButton(
                    onClick = { vm.jumpSetlistSong(si) },
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("Jump", style = MaterialTheme.typography.labelSmall, color = pal.text) }
                OutlinedButton(
                    onClick = {
                        val nextSongs = sl.songs.toMutableList()
                        for (k in si until sl.songCount - 1) nextSongs[k] = nextSongs[k + 1]
                        vm.activeSetlist = sl.copy(songCount = (sl.songCount - 1).coerceAtLeast(0), songs = nextSongs)
                    },
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("Del", style = MaterialTheme.typography.labelSmall, color = pal.red) }
            }
        }
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OutlinedTextField(
                value = newSongName,
                onValueChange = { newSongName = it.take(16) },
                label = { Text("Song") },
                singleLine = true,
                modifier = Modifier.weight(1f),
            )
            OutlinedButton(
                onClick = { newSongPreset = ((newSongPreset - 2 + 99) % 99) + 1 },
                contentPadding = PaddingValues(horizontal = 6.dp),
                modifier = Modifier.heightIn(min = 44.dp),
            ) { Text("P-", style = MaterialTheme.typography.labelSmall, color = pal.text) }
            Text("P%02d".format(newSongPreset), style = MaterialTheme.typography.labelSmall, color = pal.text)
            OutlinedButton(
                onClick = { newSongPreset = (newSongPreset % 99) + 1 },
                contentPadding = PaddingValues(horizontal = 6.dp),
                modifier = Modifier.heightIn(min = 44.dp),
            ) { Text("P+", style = MaterialTheme.typography.labelSmall, color = pal.text) }
            Button(
                onClick = {
                    if (sl.songCount < 32) {
                        val nextSongs = sl.songs.toMutableList()
                        nextSongs[sl.songCount] = SongEntry(
                            name = newSongName.trim().ifEmpty { "Song ${sl.songCount + 1}" },
                            presetIdx = newSongPreset,
                            defaultScene = 0,
                            bpmTenths = 0,
                        )
                        vm.activeSetlist = sl.copy(songCount = sl.songCount + 1, songs = nextSongs)
                        newSongName = ""
                    }
                },
                colors = ButtonDefaults.buttonColors(containerColor = pal.accent, contentColor = pal.canvas),
                contentPadding = PaddingValues(horizontal = 10.dp),
                modifier = Modifier.heightIn(min = 44.dp),
            ) { Text("+Add", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold) }
        }

        HorizontalDivider(color = pal.border.copy(alpha = 0.6f))
        Text("Preset Share (OGP1:)", style = MaterialTheme.typography.labelMedium, color = pal.accent, fontWeight = FontWeight.Bold)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(
                onClick = {
                    val code = vm.exportOgpShareCode()
                    clipboard.setText(AnnotatedString(code))
                    shareText = code
                    shareStatus = "Copied OGP1 code (${code.length} chars) to clipboard."
                },
                modifier = Modifier.heightIn(min = 44.dp),
            ) { Text("Copy OGP1", color = pal.text) }
            Button(
                onClick = {
                    val (_, msg) = vm.importOgpShareCode(shareText)
                    shareStatus = msg
                },
                colors = ButtonDefaults.buttonColors(containerColor = pal.accent, contentColor = pal.canvas),
                modifier = Modifier.heightIn(min = 44.dp),
            ) { Text("Import OGP1", fontWeight = FontWeight.Bold) }
        }
        OutlinedTextField(
            value = shareText,
            onValueChange = { shareText = it },
            label = { Text("Paste OGP1: share code") },
            singleLine = false,
            maxLines = 3,
            modifier = Modifier.fillMaxWidth(),
        )
        if (shareStatus.isNotBlank()) {
            Text(
                shareStatus,
                style = MaterialTheme.typography.labelSmall,
                color = if (shareStatus.contains("Missing") || shareStatus.contains("Invalid")) pal.amber else pal.green,
            )
        }

        HorizontalDivider(color = pal.border.copy(alpha = 0.6f))
        Text("Factory Reset", style = MaterialTheme.typography.labelMedium, color = pal.red, fontWeight = FontWeight.Bold)
        Text(
            "Reset globals, presets/scenes/MIDI/setlists, or perform a complete wipe of OpenGP150 data.",
            style = MaterialTheme.typography.labelSmall,
            color = pal.muted,
        )
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            OutlinedButton(
                onClick = { pendingResetScope = 0 },
                modifier = Modifier.heightIn(min = 44.dp),
            ) { Text("Reset Global", color = pal.text) }
            OutlinedButton(
                onClick = { pendingResetScope = 1 },
                modifier = Modifier.heightIn(min = 44.dp),
            ) { Text("Reset Patches", color = pal.text) }
            Button(
                onClick = { pendingResetScope = 2 },
                colors = ButtonDefaults.buttonColors(containerColor = pal.red, contentColor = pal.text),
                modifier = Modifier.heightIn(min = 44.dp),
            ) { Text("Full Factory Reset", fontWeight = FontWeight.Bold) }
        }
        HorizontalDivider(color = pal.border.copy(alpha = 0.4f))
        Text(
            "Independent GPLv3 community project — not affiliated with Valeton.",
            style = MaterialTheme.typography.labelSmall,
            color = pal.muted,
        )
    }

    pendingResetScope?.let { scope ->
        val title = when (scope) {
            0 -> "Reset Global Settings?"
            1 -> "Reset Patches & Setlists?"
            else -> "Full Factory Reset?"
        }
        val body = when (scope) {
            0 -> "All Global Settings will return to defaults."
            1 -> "All presets, scenes, MIDI/stomp maps, and setlists will be erased and reset."
            else -> "This erases ALL globals, presets, scenes, MIDI/stomp maps, setlists, NAM captures, and Cab IRs on OpenGP150."
        }
        AlertDialog(
            onDismissRequest = { pendingResetScope = null },
            containerColor = pal.surfaceDark,
            title = { Text(title, color = pal.text, fontWeight = FontWeight.Bold) },
            text = { Text(body, color = pal.text) },
            confirmButton = {
                Button(
                    onClick = {
                        pendingResetScope = null
                        vm.factoryReset(scope)
                    },
                    colors = if (scope == 2) {
                        ButtonDefaults.buttonColors(containerColor = pal.red, contentColor = pal.text)
                    } else {
                        ButtonDefaults.buttonColors(containerColor = pal.amber, contentColor = pal.canvas)
                    },
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("Confirm Reset", fontWeight = FontWeight.Bold) }
            },
            dismissButton = {
                OutlinedButton(
                    onClick = { pendingResetScope = null },
                    modifier = Modifier.heightIn(min = 44.dp),
                ) { Text("Cancel", color = pal.text) }
            },
        )
    }
}
