// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import org.opengp150.suite.MainViewModel
import org.opengp150.suite.protocol.BlockCatalog
import org.opengp150.suite.protocol.CustomLcdLayout
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.protocol.LcdWidget
import org.opengp150.suite.protocol.LcdWidgetKind

internal fun rgb565ToColor(rgb565: Int): Color {
    val r = ((rgb565 ushr 11) and 0x1F) * 255 / 31
    val g = ((rgb565 ushr 5) and 0x3F) * 255 / 63
    val b = (rgb565 and 0x1F) * 255 / 31
    return Color(r, g, b)
}

internal fun lcdPaletteColor(idx: Int, pal: StudioPalette): Color = when (idx and 0x07) {
    1 -> pal.red
    2 -> pal.green
    3 -> pal.amber
    4 -> pal.accent
    5 -> pal.magenta
    6 -> pal.teal
    7 -> pal.accentOrange
    else -> pal.text
}

internal fun resolveQuickKnobDisplay(vm: MainViewModel, targetId: Int): Pair<String, String> {
    val id = targetId.coerceIn(0, GlobalSettings.QK_DIRECT_MAX)
    val direct = GlobalSettings.decodeSlotParam(id)
    if (direct != null) {
        val (slot, pIdx) = direct
        val mod = vm.preset.modules.firstOrNull { it.slot == slot }
        val slotShort = BlockCatalog.SLOT_NAMES.getOrElse(slot) { "S${slot + 1}" }
        if (mod == null || BlockCatalog.isEmptyEffect(mod.effectId)) {
            return "$slotShort: P${pIdx + 1}" to "Empty"
        }
        val cat = BlockCatalog.categoryFromId(slot, mod.effectId)
        val specs = BlockCatalog.paramSpecs(slot, mod.effectId)
        val spec = specs.firstOrNull { it.idx == pIdx }
        val pName = spec?.label ?: "P${pIdx + 1}"
        val valStr = if (spec != null && pIdx in mod.params.indices) {
            BlockCatalog.formatValue(spec, mod.params[pIdx], cat)
        } else {
            "—"
        }
        return "${BlockCatalog.categoryShortName(cat)}: $pName" to valStr
    }
    return when (id) {
        0 -> "Preset Vol" to "${vm.global.outputVol}%"
        1 -> "Global BPM" to "${vm.drum.bpm} BPM"
        2 -> "Amp / Drive Gain" to "Auto"
        3 -> "Input Trim" to "${if (vm.global.inputLevelDb > 0) "+" else ""}${vm.global.inputLevelDb} dB"
        4 -> "Amp Volume" to "Auto"
        5 -> "Amp Bass" to "Auto"
        6 -> "Amp Mid" to "Auto"
        7 -> "Amp Treble" to "Auto"
        8 -> "Cab Level" to "Auto"
        9 -> "Delay Mix" to "Auto"
        10 -> "Delay Time" to "Auto"
        11 -> "Reverb Mix" to "Auto"
        12 -> "Mod Mix" to "Auto"
        13 -> "Gate Thresh" to "Auto"
        in 14..19 -> {
            val pIdx = id - 14
            val selMod = vm.preset.modules.getOrNull(vm.selectedBlock)
            if (selMod != null && !BlockCatalog.isEmptyEffect(selMod.effectId)) {
                val cat = BlockCatalog.categoryFromId(selMod.slot, selMod.effectId)
                val spec = BlockCatalog.paramSpecs(selMod.slot, selMod.effectId).getOrNull(pIdx)
                if (spec != null) {
                    val v = selMod.params.getOrElse(spec.idx) { spec.min }
                    return "Selected: ${spec.label}" to BlockCatalog.formatValue(spec, v, cat)
                }
            }
            "Selected: P${pIdx + 1}" to "Follow"
        }
        else -> GlobalSettings.QUICK_KNOB_NAMES.getOrElse(id) { "P-VOL" } to ""
    }
}

@Composable
internal fun ParameterPickerDialog(
    vm: MainViewModel,
    title: String,
    selectedId: Int,
    onSelect: (Int) -> Unit,
    onDismiss: () -> Unit,
) {
    val pal = LocalStudioColors.current
    var query by remember { mutableStateOf("") }
    val q = query.trim().lowercase()

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(
            color = pal.surfaceDark,
            border = BorderStroke(1.dp, pal.border),
            shape = RoundedCornerShape(14.dp),
            modifier = Modifier
                .fillMaxWidth(0.94f)
                .padding(vertical = 24.dp),
        ) {
            Column(
                modifier = Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(title, color = pal.accentOrange, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.titleMedium)
                    TextButton(
                        onClick = onDismiss,
                        modifier = Modifier.heightIn(min = 44.dp),
                    ) { Text("Close", color = pal.muted) }
                }
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    label = { Text("Search parameter or block...") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(max = 420.dp)
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    // Section 1: Global targets (0..13)
                    Text("GLOBAL", style = MaterialTheme.typography.labelSmall, color = pal.amber, fontWeight = FontWeight.Bold)
                    HorizontalDivider(color = pal.border.copy(alpha = 0.6f))
                    for (id in 0..13) {
                        val (lbl, valStr) = resolveQuickKnobDisplay(vm, id)
                        if (q.isNotEmpty() && !lbl.lowercase().contains(q)) continue
                        PickerEntryRow(lbl, valStr, selected = (id == selectedId), pal = pal) {
                            onSelect(id)
                            onDismiss()
                        }
                    }

                    // Section 2: Follow Selected Block (14..19)
                    Spacer(Modifier.height(4.dp))
                    Text("FOLLOW SELECTED BLOCK", style = MaterialTheme.typography.labelSmall, color = pal.accent, fontWeight = FontWeight.Bold)
                    HorizontalDivider(color = pal.border.copy(alpha = 0.6f))
                    for (id in 14..19) {
                        val (lbl, valStr) = resolveQuickKnobDisplay(vm, id)
                        if (q.isNotEmpty() && !lbl.lowercase().contains(q)) continue
                        PickerEntryRow(lbl, valStr, selected = (id == selectedId), pal = pal) {
                            onSelect(id)
                            onDismiss()
                        }
                    }

                    // Section 3: Specific Block in Current Rig (Slots 1..12 -> direct IDs 20..235)
                    Spacer(Modifier.height(4.dp))
                    Text("SPECIFIC BLOCK IN CURRENT RIG", style = MaterialTheme.typography.labelSmall, color = pal.teal, fontWeight = FontWeight.Bold)
                    HorizontalDivider(color = pal.border.copy(alpha = 0.6f))
                    for (slot in 0 until 12) {
                        val mod = vm.preset.modules.firstOrNull { it.slot == slot } ?: continue
                        if (BlockCatalog.isEmptyEffect(mod.effectId)) continue
                        val cat = BlockCatalog.categoryFromId(slot, mod.effectId)
                        val specs = BlockCatalog.paramSpecs(slot, mod.effectId)
                        if (specs.isEmpty()) continue
                        val slotTitle = "S${slot + 1} ${BlockCatalog.categoryShortName(cat)} · ${BlockCatalog.effectTitle(slot, mod.effectId)}"
                        val matching = specs.filter { spec ->
                            val hay = "$slotTitle ${spec.label}".lowercase()
                            q.isEmpty() || hay.contains(q)
                        }
                        if (matching.isEmpty()) continue
                        Text(
                            slotTitle,
                            style = MaterialTheme.typography.labelSmall,
                            color = BlockCatalog.slotColor(slot, mod.effectId),
                            fontWeight = FontWeight.Bold,
                            modifier = Modifier.padding(top = 4.dp),
                        )
                        for (spec in matching) {
                            val id = GlobalSettings.encodeSlotParam(slot, spec.idx)
                            val v = mod.params.getOrElse(spec.idx) { spec.min }
                            PickerEntryRow(
                                label = spec.label,
                                valueText = BlockCatalog.formatValue(spec, v, cat),
                                selected = (id == selectedId),
                                pal = pal,
                            ) {
                                onSelect(id)
                                onDismiss()
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PickerEntryRow(
    label: String,
    valueText: String,
    selected: Boolean,
    pal: StudioPalette,
    onClick: () -> Unit,
) {
    Surface(
        color = if (selected) pal.amber.copy(alpha = 0.2f) else pal.cardDark,
        border = BorderStroke(1.dp, if (selected) pal.amber else pal.border),
        shape = RoundedCornerShape(8.dp),
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .clip(RoundedCornerShape(8.dp))
            .clickable { onClick() },
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                label,
                color = if (selected) pal.amber else pal.text,
                fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (valueText.isNotBlank()) {
                Spacer(Modifier.width(8.dp))
                Text(
                    valueText,
                    color = if (selected) pal.amber else pal.muted,
                    style = MaterialTheme.typography.labelSmall,
                    maxLines = 1,
                )
            }
        }
    }
}

@Composable
internal fun LiveKnobTargetRow(
    vm: MainViewModel,
    title: String,
    values: List<Int>,
    defaults: List<Int>,
    onChange: (List<Int>) -> Unit,
) {
    val pal = LocalStudioColors.current
    var pickingSlot by remember(title) { mutableStateOf<Int?>(null) }

    pickingSlot?.let { slot ->
        val cur = values.getOrElse(slot) { defaults[slot] }
        ParameterPickerDialog(
            vm = vm,
            title = "$title — K${slot + 1}",
            selectedId = cur,
            onSelect = { nextId ->
                val next = List(3) { i ->
                    if (i == slot) nextId else values.getOrElse(i) { defaults[i] }
                }
                onChange(next)
            },
            onDismiss = { pickingSlot = null },
        )
    }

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
                val cur = values.getOrElse(slot) { defaults[slot] }.coerceIn(0, GlobalSettings.QK_DIRECT_MAX)
                val (lbl, valStr) = resolveQuickKnobDisplay(vm, cur)
                Surface(
                    color = pal.surfaceDark,
                    border = BorderStroke(1.dp, pal.border),
                    shape = RoundedCornerShape(8.dp),
                    modifier = Modifier
                        .weight(1f)
                        .heightIn(min = 52.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .clickable { pickingSlot = slot },
                ) {
                    Column(
                        modifier = Modifier.padding(horizontal = 6.dp, vertical = 6.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.Center,
                    ) {
                        Text("K${slot + 1}", style = MaterialTheme.typography.labelSmall, color = pal.muted)
                        Text(
                            lbl,
                            style = MaterialTheme.typography.labelSmall,
                            color = pal.accent,
                            fontWeight = FontWeight.Bold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (valStr.isNotBlank()) {
                            Text(
                                valStr,
                                style = MaterialTheme.typography.labelSmall,
                                color = pal.text,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun CustomLcdMakerDialog(
    vm: MainViewModel,
    onDismiss: () -> Unit,
) {
    val pal = LocalStudioColors.current
    val screens by vm.customLcdScreens.collectAsState()
    var activeScreenId by remember { mutableIntStateOf(0) }
    val remoteLayout = screens.getOrElse(activeScreenId) { CustomLcdLayout.factoryTemplate(0, activeScreenId) }
    var draft by remember(activeScreenId, remoteLayout) { mutableStateOf(remoteLayout) }
    var selectedIdx by remember { mutableIntStateOf(0) }
    var addMenuExpanded by remember { mutableStateOf(false) }
    var pickingSingleParam by remember { mutableStateOf(false) }
    var statusMsg by remember { mutableStateOf("") }

    val selWidget = draft.widgets.getOrNull(selectedIdx)
    if (pickingSingleParam && selWidget != null &&
        (selWidget.kind == LcdWidgetKind.SingleParam || selWidget.kind == LcdWidgetKind.RotaryKnob)
    ) {
        ParameterPickerDialog(
            vm = vm,
            title = "Single Param Widget Target",
            selectedId = selWidget.arg0,
            onSelect = { nextId ->
                val list = draft.widgets.toMutableList()
                list[selectedIdx] = selWidget.copy(arg0 = nextId)
                draft = draft.copy(widgets = list)
            },
            onDismiss = { pickingSingleParam = false },
        )
    }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(
            color = pal.surfaceDark,
            border = BorderStroke(1.dp, pal.border),
            shape = RoundedCornerShape(14.dp),
            modifier = Modifier
                .fillMaxWidth(0.96f)
                .padding(vertical = 12.dp),
        ) {
            Column(
                modifier = Modifier
                    .padding(12.dp)
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "CUSTOM LCD GUI MAKER",
                        color = pal.accentOrange,
                        fontWeight = FontWeight.Bold,
                        style = MaterialTheme.typography.titleMedium,
                    )
                    TextButton(onClick = onDismiss, modifier = Modifier.heightIn(min = 44.dp)) {
                        Text("Close", color = pal.muted)
                    }
                }

                // Default Startup View selector
                val g = vm.global
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    listOf("Rig View", "Simplified", "Custom").forEachIndexed { idx, lbl ->
                        val sel = g.startupView == idx
                        Surface(
                            color = if (sel) pal.accentOrange else pal.cardDark,
                            border = BorderStroke(1.dp, if (sel) pal.accentOrange else pal.border),
                            shape = RoundedCornerShape(8.dp),
                            modifier = Modifier
                                .weight(1f)
                                .heightIn(min = 44.dp)
                                .clip(RoundedCornerShape(8.dp))
                                .clickable { vm.updateGlobal(g.copy(startupView = idx)) },
                        ) {
                            Box(contentAlignment = Alignment.Center, modifier = Modifier.padding(4.dp)) {
                                Text(
                                    lbl,
                                    color = if (sel) pal.canvas else pal.text,
                                    fontWeight = if (sel) FontWeight.Bold else FontWeight.Medium,
                                    style = MaterialTheme.typography.labelSmall,
                                    maxLines = 1,
                                )
                            }
                        }
                    }
                }

                // Multi-Screen Selector (Home | FX Edit | Stomp Deck)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    CustomLcdLayout.SCREEN_NAMES.forEachIndexed { sid, sName ->
                        val sel = activeScreenId == sid
                        Surface(
                            color = if (sel) pal.teal else pal.cardDark,
                            border = BorderStroke(1.dp, if (sel) pal.teal else pal.border),
                            shape = RoundedCornerShape(8.dp),
                            modifier = Modifier
                                .weight(1f)
                                .heightIn(min = 44.dp)
                                .clip(RoundedCornerShape(8.dp))
                                .clickable {
                                    activeScreenId = sid
                                    selectedIdx = 0
                                },
                        ) {
                            Box(contentAlignment = Alignment.Center, modifier = Modifier.padding(4.dp)) {
                                Text(
                                    sName,
                                    color = if (sel) pal.canvas else pal.text,
                                    fontWeight = if (sel) FontWeight.Bold else FontWeight.Medium,
                                    style = MaterialTheme.typography.labelSmall,
                                    maxLines = 1,
                                )
                            }
                        }
                    }
                }

                // 7 Neutral Starter Templates
                Row(
                    modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    CustomLcdLayout.TEMPLATE_NAMES.forEachIndexed { tIdx, tName ->
                        OutlinedButton(
                            onClick = {
                                draft = CustomLcdLayout.factoryTemplate(tIdx, activeScreenId)
                                selectedIdx = 0
                                statusMsg = "Loaded template: $tName"
                            },
                            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
                            modifier = Modifier.heightIn(min = 44.dp),
                        ) {
                            Text(tName, style = MaterialTheme.typography.labelSmall, color = pal.text, maxLines = 1)
                        }
                    }
                }

                // Scaled 320x240 Live Preview Canvas
                val bgCol = rgb565ToColor(draft.bgRgb565)
                val acCol = rgb565ToColor(draft.accentRgb565)
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .aspectRatio(320f / 240f)
                        .clip(RoundedCornerShape(8.dp))
                        .border(2.dp, pal.border, RoundedCornerShape(8.dp)),
                ) {
                    Canvas(
                        modifier = Modifier
                            .fillMaxSize()
                            .pointerInput(draft.widgets) {
                                detectTapGestures { pos ->
                                    val sx = size.width / 320f
                                    val sy = size.height / 240f
                                    val lx = pos.x / sx
                                    val ly = pos.y / sy
                                    val hit = draft.widgets.indexOfLast { w ->
                                        lx >= w.x && lx <= w.x + w.w && ly >= w.y && ly <= w.y + w.h
                                    }
                                    if (hit >= 0) selectedIdx = hit
                                }
                            },
                    ) {
                        val sx = size.width / 320f
                        val sy = size.height / 240f
                        drawRect(bgCol, Offset.Zero, size)
                        draft.widgets.forEachIndexed { idx, w ->
                            val tl = Offset(w.x * sx, w.y * sy)
                            val sz = Size(w.w * sx, w.h * sy)
                            val c = if (w.colorIdx == 0) acCol else lcdPaletteColor(w.colorIdx, pal)
                            val isSel = idx == selectedIdx
                            drawRoundRect(
                                color = c.copy(alpha = if (isSel) 0.28f else 0.14f),
                                topLeft = tl,
                                size = sz,
                                cornerRadius = CornerRadius(3f * sx, 3f * sy),
                            )
                            if (w.hasBorder || isSel) {
                                drawRoundRect(
                                    color = if (isSel) pal.amber else c,
                                    topLeft = tl,
                                    size = sz,
                                    cornerRadius = CornerRadius(3f * sx, 3f * sy),
                                    style = Stroke(width = if (isSel) 2.5f else 1.2f),
                                )
                            }
                        }
                    }
                }

                // Add Widget + Selected Widget Chip Strip
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box {
                        Button(
                            onClick = { addMenuExpanded = true },
                            enabled = draft.widgets.size < CustomLcdLayout.MAX_WIDGETS,
                            colors = ButtonDefaults.buttonColors(containerColor = pal.accent, contentColor = pal.canvas),
                            modifier = Modifier.heightIn(min = 44.dp),
                        ) {
                            Text("+ Add (${draft.widgets.size}/${CustomLcdLayout.MAX_WIDGETS})", fontWeight = FontWeight.Bold)
                        }
                        DropdownMenu(
                            expanded = addMenuExpanded,
                            onDismissRequest = { addMenuExpanded = false },
                            modifier = Modifier.background(pal.surfaceDark),
                        ) {
                            LcdWidgetKind.entries.forEach { kind ->
                                DropdownMenuItem(
                                    text = { Text(kind.label, color = pal.text) },
                                    onClick = {
                                        addMenuExpanded = false
                                        val next = draft.widgets + LcdWidget(kind = kind, x = 8, y = 8, w = 120, h = 28, arg1 = 0x80)
                                        draft = draft.copy(widgets = next)
                                        selectedIdx = next.lastIndex
                                    },
                                )
                            }
                        }
                    }
                    Text(
                        selWidget?.let { "#${selectedIdx + 1}: ${it.kind.label} (${it.x},${it.y} ${it.w}x${it.h})" }
                            ?: "Tap widget to inspect",
                        color = pal.muted,
                        style = MaterialTheme.typography.labelSmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                }

                // Widget Inspector (4 px snap nudge + resize + style + z-order + delete)
                if (selWidget != null) {
                    Surface(
                        color = pal.cardDark,
                        border = BorderStroke(1.dp, pal.border),
                        shape = RoundedCornerShape(10.dp),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            fun patch(w: LcdWidget) {
                                val next = draft.widgets.toMutableList()
                                next[selectedIdx] = w
                                draft = draft.copy(widgets = next)
                            }
                            Text("INSPECTOR: ${selWidget.kind.label}", color = pal.amber, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.labelSmall)
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                listOf(
                                    "X-4" to { patch(selWidget.copy(x = (selWidget.x - 4).coerceAtLeast(0))) },
                                    "X+4" to { patch(selWidget.copy(x = (selWidget.x + 4).coerceAtMost(316))) },
                                    "Y-4" to { patch(selWidget.copy(y = (selWidget.y - 4).coerceAtLeast(0))) },
                                    "Y+4" to { patch(selWidget.copy(y = (selWidget.y + 4).coerceAtMost(236))) },
                                    "W-4" to { patch(selWidget.copy(w = (selWidget.w - 4).coerceAtLeast(8))) },
                                    "W+4" to { patch(selWidget.copy(w = (selWidget.w + 4).coerceAtMost(320))) },
                                    "H-4" to { patch(selWidget.copy(h = (selWidget.h - 4).coerceAtLeast(4))) },
                                    "H+4" to { patch(selWidget.copy(h = (selWidget.h + 4).coerceAtMost(240))) },
                                ).forEach { (lbl, act) ->
                                    OutlinedButton(
                                        onClick = act,
                                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                                        modifier = Modifier.heightIn(min = 44.dp),
                                    ) { Text(lbl, style = MaterialTheme.typography.labelSmall, color = pal.text) }
                                }
                            }
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text("Color:", style = MaterialTheme.typography.labelSmall, color = pal.muted)
                                for (cIdx in 0..7) {
                                    val c = lcdPaletteColor(cIdx, pal)
                                    Box(
                                        modifier = Modifier
                                            .size(28.dp)
                                            .clip(CircleShape)
                                            .background(c)
                                            .border(
                                                if (selWidget.colorIdx == cIdx) 2.5.dp else 1.dp,
                                                if (selWidget.colorIdx == cIdx) pal.amber else pal.border,
                                                CircleShape,
                                            )
                                            .clickable { patch(selWidget.withStyle(colorIdx = cIdx)) },
                                    )
                                }
                            }
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                OutlinedButton(
                                    onClick = { patch(selWidget.withStyle(border = !selWidget.hasBorder)) },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                ) { Text(if (selWidget.hasBorder) "Border: ON" else "Border: OFF", color = pal.text, style = MaterialTheme.typography.labelSmall) }
                                OutlinedButton(
                                    onClick = { patch(selWidget.withStyle(fill = !selWidget.hasFill)) },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                ) { Text(if (selWidget.hasFill) "Fill: ON" else "Fill: OFF", color = pal.text, style = MaterialTheme.typography.labelSmall) }
                                OutlinedButton(
                                    onClick = { patch(selWidget.withLayoutFlags(hidden = !selWidget.hidden)) },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                ) { Text(if (selWidget.hidden) "Hidden" else "Visible", color = if (selWidget.hidden) pal.amber else pal.green, style = MaterialTheme.typography.labelSmall) }
                                OutlinedButton(
                                    onClick = { patch(selWidget.withLayoutFlags(page = (selWidget.page + 1) % 8)) },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                ) { Text(if (selWidget.page == 0) "Page: All" else "Page: ${selWidget.page}", color = pal.text, style = MaterialTheme.typography.labelSmall) }
                                OutlinedButton(
                                    onClick = { patch(selWidget.withStyle(fontScale = (selWidget.fontScale + 1) % 4)) },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                ) { Text("Font: ${selWidget.fontScale}", color = pal.text, style = MaterialTheme.typography.labelSmall) }
                                OutlinedButton(
                                    onClick = { patch(selWidget.withLayoutFlags(align = (selWidget.align + 1) % 3)) },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                ) { Text(listOf("Left", "Center", "Right").getOrElse(selWidget.align) { "Left" }, color = pal.text, style = MaterialTheme.typography.labelSmall) }
                                OutlinedButton(
                                    onClick = { patch(selWidget.withLayoutFlags(radius = (selWidget.radius + 1) % 4)) },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                ) { Text("R:${selWidget.radius}", color = pal.text, style = MaterialTheme.typography.labelSmall) }
                                if (selWidget.kind == LcdWidgetKind.SingleParam || selWidget.kind == LcdWidgetKind.RotaryKnob) {
                                    val (pName, _) = resolveQuickKnobDisplay(vm, selWidget.arg0)
                                    OutlinedButton(
                                        onClick = { pickingSingleParam = true },
                                        modifier = Modifier.heightIn(min = 44.dp),
                                    ) { Text("Target: $pName", color = pal.accent, style = MaterialTheme.typography.labelSmall) }
                                } else {
                                    OutlinedButton(
                                        onClick = { patch(selWidget.copy(arg0 = (selWidget.arg0 + 1) % 4)) },
                                        modifier = Modifier.heightIn(min = 44.dp),
                                    ) { Text("Style: ${selWidget.arg0}", color = pal.text, style = MaterialTheme.typography.labelSmall) }
                                }
                                OutlinedButton(
                                    onClick = {
                                        patch(selWidget.copy(zOrder = (selWidget.zOrder - 1).coerceAtLeast(0)))
                                    },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                ) { Text("Z- (${selWidget.zOrder})", color = pal.text, style = MaterialTheme.typography.labelSmall) }
                                OutlinedButton(
                                    onClick = {
                                        patch(selWidget.copy(zOrder = (selWidget.zOrder + 1).coerceAtMost(255)))
                                    },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                ) { Text("Z+", color = pal.text, style = MaterialTheme.typography.labelSmall) }
                                OutlinedButton(
                                    onClick = {
                                        val next = draft.widgets.toMutableList()
                                        next.removeAt(selectedIdx)
                                        draft = draft.copy(widgets = next)
                                        selectedIdx = (selectedIdx - 1).coerceAtLeast(0)
                                    },
                                    modifier = Modifier.heightIn(min = 44.dp),
                                ) { Text("Delete", color = pal.red, style = MaterialTheme.typography.labelSmall) }
                            }
                        }
                    }
                }

                // Custom Banner Text
                OutlinedTextField(
                    value = draft.customBanner,
                    onValueChange = { draft = draft.copy(customBanner = it.take(16)) },
                    label = { Text("Custom Banner Text (max 16 ASCII)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )

                // Custom View's 3 Hardware Knobs
                LiveKnobTargetRow(
                    vm = vm,
                    title = "Custom View Knobs (K1 / K2 / K3)",
                    values = draft.knobTargets,
                    defaults = GlobalSettings.DEFAULT_FSSD_QUICK_KNOBS,
                    onChange = { next -> draft = draft.copy(knobTargets = next) },
                )

                // Apply & Reset
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedButton(
                        onClick = {
                            vm.resetCustomLcdLayout(0, activeScreenId)
                            draft = CustomLcdLayout.factoryTemplate(0, activeScreenId)
                            selectedIdx = 0
                            statusMsg = "Reset ${CustomLcdLayout.SCREEN_NAMES[activeScreenId]} to Compact 3-Knob."
                        },
                        modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                    ) { Text("Reset Factory", color = pal.text) }
                    Button(
                        onClick = {
                            vm.saveCustomLcdLayout(draft.copy(screenId = activeScreenId), activateCustom = true)
                            statusMsg = "Applied ${CustomLcdLayout.SCREEN_NAMES[activeScreenId]} & activated Custom View."
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = pal.accentOrange, contentColor = pal.canvas),
                        modifier = Modifier.weight(1.3f).heightIn(min = 44.dp),
                    ) { Text("Apply to GP-150", fontWeight = FontWeight.Bold) }
                }
                if (statusMsg.isNotBlank()) {
                    Text(statusMsg, color = pal.green, style = MaterialTheme.typography.labelSmall)
                }
            }
        }
    }
}
