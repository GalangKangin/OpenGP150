// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Bluetooth
import androidx.compose.material.icons.rounded.Save
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.log10
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt
import org.opengp150.suite.MainViewModel
import org.opengp150.suite.protocol.BlockCatalog
import org.opengp150.suite.protocol.GlobalEqBand
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.protocol.MidiCcParamMap
import org.opengp150.suite.protocol.MidiLearnState
import org.opengp150.suite.protocol.ParamSpec
import org.opengp150.suite.protocol.StompTarget

@Composable
fun LearnBanner(vm: MainViewModel) {
    when (val lrn = vm.learnState) {
        is MidiLearnState.Idle -> Unit
        is MidiLearnState.ArmedStomp -> {
            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.Amber.copy(alpha = 0.18f)),
                border = BorderStroke(1.dp, StudioColors.Amber),
                modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
            ) {
                Row(
                    modifier = Modifier.padding(10.dp).fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "MIDI LEARN ARMED: Stomp #${lrn.slot + 1} — Press CC/Note switch",
                        color = StudioColors.Amber,
                        fontWeight = FontWeight.Bold,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedButton(onClick = { vm.cancelLearn() }) { Text("Cancel", maxLines = 1) }
                }
            }
        }
        is MidiLearnState.ArmedParam -> {
            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.Amber.copy(alpha = 0.18f)),
                border = BorderStroke(1.dp, StudioColors.Amber),
                modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
            ) {
                Row(
                    modifier = Modifier.padding(10.dp).fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "MIDI LEARN ARMED: Map #${lrn.mapIdx + 1} — Move MIDI knob!",
                        color = StudioColors.Amber,
                        fontWeight = FontWeight.Bold,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedButton(onClick = { vm.cancelLearn() }) { Text("Cancel", maxLines = 1) }
                }
            }
        }
        is MidiLearnState.Captured -> {
            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.Green.copy(alpha = 0.16f)),
                border = BorderStroke(1.dp, StudioColors.Green),
                modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
            ) {
                Row(
                    modifier = Modifier.padding(10.dp).fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val tag = if (lrn.isNote) "Note" else "CC"
                    Text(
                        "Captured Ch ${lrn.ch} $tag #${lrn.num}",
                        color = StudioColors.Green,
                        fontWeight = FontWeight.Bold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedButton(onClick = { vm.cancelLearn() }) { Text("OK", maxLines = 1) }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RigScreen(vm: MainViewModel) {
    val preset = vm.preset
    val mod = preset.modules.getOrNull(vm.selectedBlock)
    var showSaveAsDialog by remember { mutableStateOf(false) }

    if (showSaveAsDialog) {
        SavePresetDialog(
            initialSlot = preset.slot,
            initialName = preset.name,
            onDismiss = { showSaveAsDialog = false },
            onSave = { targetSlot, newName ->
                showSaveAsDialog = false
                vm.saveCurrentPreset(targetSlot, newName)
            },
        )
    }

    Column(
        modifier = Modifier.fillMaxSize().padding(12.dp).verticalScroll(rememberScrollState()),
    ) {
        LearnBanner(vm)
        vm.saveStatusMessage?.let { msg ->
            Card(
                colors = CardDefaults.cardColors(
                    containerColor = if (msg.startsWith("Saved")) {
                        StudioColors.Green.copy(alpha = 0.16f)
                    } else {
                        StudioColors.Red.copy(alpha = 0.16f)
                    },
                ),
                border = BorderStroke(
                    1.dp,
                    if (msg.startsWith("Saved")) StudioColors.Green else StudioColors.Red,
                ),
                modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
            ) {
                Text(
                    msg,
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                    color = if (msg.startsWith("Saved")) StudioColors.Green else StudioColors.Red,
                    fontWeight = FontWeight.Bold,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "P%03d%s  %s".format(preset.slot, if (vm.presetDirty) "*" else "", preset.name),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.Bold,
                color = StudioColors.Amber,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier
                    .weight(1f)
                    .clickable { showSaveAsDialog = true },
            )
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                OutlinedButton(
                    onClick = {
                        val prevSlot = if (preset.slot <= 1) 99 else preset.slot - 1
                        vm.switchPresetSlot(prevSlot)
                    },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                ) {
                    Text("Prev")
                }
                OutlinedButton(
                    onClick = {
                        val nextSlot = if (preset.slot >= 99) 1 else preset.slot + 1
                        vm.switchPresetSlot(nextSlot)
                    },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                ) {
                    Text("Next")
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        FlowRow(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Button(
                onClick = { vm.saveCurrentPreset(preset.slot, preset.name) },
                enabled = !vm.isSaving,
                colors = ButtonDefaults.buttonColors(
                    containerColor = if (vm.presetDirty) StudioColors.Amber else StudioColors.CardDark,
                    contentColor = if (vm.presetDirty) StudioColors.Canvas else StudioColors.Text,
                ),
                border = if (vm.presetDirty) null else BorderStroke(1.dp, StudioColors.Border),
                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 6.dp),
            ) {
                Icon(Icons.Rounded.Save, contentDescription = "Save Preset", modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(6.dp))
                Text(
                    when {
                        vm.isSaving -> "Saving..."
                        vm.presetDirty -> "Save*"
                        else -> "Save"
                    },
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            OutlinedButton(
                onClick = { showSaveAsDialog = true },
                enabled = !vm.isSaving,
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
            ) {
                Text("Save As / Rename", maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        Spacer(Modifier.height(8.dp))

        // 12-Slot Chain Tiles
        for (row in 0 until 2) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                for (col in 0 until 6) {
                    val slot = preset.order.getOrElse(row * 6 + col) { row * 6 + col }.coerceIn(0, 11)
                    val m = preset.modules.getOrNull(slot)
                    val isEmpty = m == null || BlockCatalog.isEmptyEffect(m.effectId)
                    val on = !isEmpty && m!!.enabled
                    val colTint = BlockCatalog.slotColor(slot, m?.effectId ?: 0L)
                    val sel = vm.selectedBlock == slot
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(6.dp))
                            .background(if (on) StudioColors.CardDark else StudioColors.SurfaceDark)
                            .border(
                                width = if (sel) 2.dp else 1.dp,
                                color = if (sel) StudioColors.Text else if (on) colTint else StudioColors.Border,
                                shape = RoundedCornerShape(6.dp),
                            )
                            .clickable { vm.selectedBlock = slot }
                            .padding(vertical = 8.dp, horizontal = 4.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Box(
                            Modifier.fillMaxWidth().height(4.dp).background(
                                if (isEmpty) StudioColors.Border else if (on) colTint else colTint.copy(alpha = 0.25f)
                            )
                        )
                        Spacer(Modifier.height(4.dp))
                        Text(
                            BlockCatalog.SLOT_NAMES[slot],
                            fontWeight = FontWeight.Bold,
                            color = if (on) StudioColors.Text else StudioColors.Muted,
                            style = MaterialTheme.typography.labelMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
            Spacer(Modifier.height(6.dp))
        }

        Spacer(Modifier.height(8.dp))
        if (mod != null) {
            val isEmpty = BlockCatalog.isEmptyEffect(mod.effectId)
            val cat = if (isEmpty) mod.slot else BlockCatalog.categoryFromId(mod.slot, mod.effectId)
            val modelIdx = BlockCatalog.modelFromId(mod.slot, mod.effectId)
            val catModels = BlockCatalog.categoryModels(cat)
            var modelMenuExpanded by remember(mod.slot, mod.effectId) { mutableStateOf(false) }

            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                border = BorderStroke(1.dp, StudioColors.Border),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(12.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(modifier = Modifier.weight(1f)) {
                            Column(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(6.dp))
                                    .clickable { modelMenuExpanded = true }
                                    .padding(end = 8.dp, top = 2.dp, bottom = 2.dp),
                            ) {
                                Text(
                                    "${BlockCatalog.SLOT_NAMES[mod.slot]} (${BlockCatalog.SLOT_NAMES[cat]})",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = BlockCatalog.slotColor(mod.slot, mod.effectId),
                                )
                                val blockTitle = when {
                                    isEmpty -> "Empty"
                                    cat == 3 -> {
                                        val ns = (mod.params.getOrElse(6) { 0f }.coerceIn(0f, 10f) + 0.5f).toInt()
                                        vm.namSlotDisplayName(ns)
                                    }
                                    cat == 6 -> {
                                        val cs = (mod.params.getOrElse(3) { 0f }.coerceIn(0f, 10f) + 0.5f).toInt()
                                        vm.cabSlotDisplayName(cs)
                                    }
                                    else -> BlockCatalog.effectTitle(mod.slot, mod.effectId)
                                }
                                Text(
                                    "$blockTitle ▾",
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = FontWeight.Bold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            DropdownMenu(
                                expanded = modelMenuExpanded,
                                onDismissRequest = { modelMenuExpanded = false },
                            ) {
                                catModels.forEachIndexed { idx, title ->
                                    DropdownMenuItem(
                                        text = {
                                            Text(
                                                title,
                                                fontWeight = if (!isEmpty && idx == modelIdx) FontWeight.Bold else FontWeight.Normal,
                                                color = if (!isEmpty && idx == modelIdx) StudioColors.Amber else StudioColors.Text,
                                            )
                                        },
                                        onClick = {
                                            modelMenuExpanded = false
                                            vm.setBlockEffect(mod.slot, BlockCatalog.effectIdForModel(cat, idx))
                                        },
                                    )
                                }
                                if (cat != 11) {
                                    DropdownMenuItem(
                                        text = { Text("Empty (Bypass Slot)", color = StudioColors.Muted) },
                                        onClick = {
                                            modelMenuExpanded = false
                                            vm.setBlockEffect(mod.slot, BlockCatalog.EFFECT_ID_EMPTY)
                                        },
                                    )
                                }
                            }
                        }
                        Switch(
                            checked = !isEmpty && mod.enabled,
                            enabled = !isEmpty,
                            onCheckedChange = { vm.toggleBlockPower(mod.slot) },
                        )
                    }
                    Spacer(Modifier.height(8.dp))
                    if (BlockCatalog.isDynamicsEffect(mod.slot, mod.effectId)) {
                        val grMag = (-vm.grDb).coerceIn(0f, 30f)
                        val grFrac = (grMag / 30f).coerceIn(0f, 1f)
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                "GR",
                                style = MaterialTheme.typography.labelSmall,
                                fontWeight = FontWeight.Bold,
                                color = StudioColors.Amber,
                                modifier = Modifier.width(28.dp),
                            )
                            Box(
                                modifier = Modifier
                                    .weight(1f)
                                    .height(10.dp)
                                    .clip(RoundedCornerShape(4.dp))
                                    .background(StudioColors.Canvas)
                                    .border(1.dp, StudioColors.Border, RoundedCornerShape(4.dp)),
                                contentAlignment = Alignment.CenterEnd,
                            ) {
                                Box(
                                    modifier = Modifier
                                        .fillMaxWidth(grFrac)
                                        .height(10.dp)
                                        .background(if (grMag >= 18f) StudioColors.Red else StudioColors.Amber),
                                )
                            }
                            Spacer(Modifier.width(8.dp))
                            Text(
                                "%.1f dB".format(-grMag),
                                style = MaterialTheme.typography.labelSmall,
                                color = if (grMag > 0.1f) StudioColors.Amber else StudioColors.Muted,
                                modifier = Modifier.width(56.dp),
                            )
                        }
                    }
                    if (!isEmpty) {
                        val specs = BlockCatalog.paramSpecs(mod.slot, mod.effectId)
                        if (cat == 7 && (modelIdx == 5 || modelIdx == 6)) {
                            var selBand by remember(mod.effectId) { mutableIntStateOf(0) }
                            val tags = if (modelIdx == 6) {
                                listOf("50", "120", "400", "500", "800", "4.5k", "10k", "Lvl")
                            } else {
                                listOf("100", "200", "400", "800", "1.6k", "3.2k", "6.4k", "Lvl")
                            }
                            Row(
                                modifier = Modifier.fillMaxWidth().height(92.dp),
                                horizontalArrangement = Arrangement.SpaceEvenly,
                                verticalAlignment = Alignment.Bottom,
                            ) {
                                for (b in 0 until 8) {
                                    val gDb = mod.params.getOrElse(b) { 0f }.coerceIn(-15f, 15f)
                                    val norm = ((gDb + 15f) / 30f).coerceIn(0f, 1f)
                                    val isSel = selBand == b
                                    Column(
                                        horizontalAlignment = Alignment.CenterHorizontally,
                                        modifier = Modifier
                                            .clickable { selBand = b }
                                            .padding(horizontal = 4.dp),
                                    ) {
                                        Text("${gDb.roundToInt()}", style = MaterialTheme.typography.labelSmall)
                                        Box(
                                            modifier = Modifier
                                                .width(18.dp)
                                                .height(54.dp)
                                                .clip(RoundedCornerShape(4.dp))
                                                .background(StudioColors.Canvas)
                                                .border(
                                                    1.dp,
                                                    if (isSel) StudioColors.Amber else StudioColors.Border,
                                                    RoundedCornerShape(4.dp),
                                                ),
                                            contentAlignment = Alignment.BottomCenter,
                                        ) {
                                            Box(
                                                modifier = Modifier
                                                    .fillMaxWidth()
                                                    .height((norm * 54f).coerceAtLeast(3f).dp)
                                                    .background(if (b == 7) StudioColors.Amber else StudioColors.Teal),
                                            )
                                        }
                                        Text(
                                            tags[b],
                                            style = MaterialTheme.typography.labelSmall,
                                            color = if (isSel) StudioColors.Amber else StudioColors.Muted,
                                        )
                                    }
                                }
                            }
                            specs.firstOrNull { it.idx == selBand }?.let { bandSpec ->
                                BlockParamRow(vm = vm, slot = mod.slot, cat = cat, mod = mod, spec = bandSpec, disabled = false)
                            }
                        } else if (cat == 8 && modelIdx == 7) {
                            val curMode = mod.params.getOrElse(2) { 0f }.roundToInt().coerceIn(0, 15)
                            Text("Mode: ${BlockCatalog.WHAMMY_MODES[curMode]}", style = MaterialTheme.typography.labelMedium)
                            Row(
                                modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                BlockCatalog.WHAMMY_MODES.forEachIndexed { idx, lbl ->
                                    FilterChip(
                                        selected = curMode == idx,
                                        onClick = {
                                            vm.updateBlockParam(mod.slot, 2, idx.toFloat(), commit = true, step = 1f)
                                            vm.updateBlockParam(mod.slot, 0, if (idx >= 10) 50f else 100f, commit = true, step = 0.1f)
                                        },
                                        label = { Text(lbl) },
                                    )
                                }
                            }
                            for (spec in specs) {
                                if (spec.idx == 2) continue
                                BlockParamRow(vm = vm, slot = mod.slot, cat = cat, mod = mod, spec = spec, disabled = false)
                            }
                        } else {
                            val cabIrSlot = if (cat == 6) mod.params.getOrElse(3) { 0f } else 0f
                            val namPwrVal = if (cat == 3) mod.params.getOrElse(10) { 0f } else 0f
                            for (spec in specs) {
                                val disabledIr = BlockCatalog.isCabParamDisabledForIr(mod.slot, spec.idx, cabIrSlot, mod.effectId)
                                val disabledPwr = BlockCatalog.isNamPowerParamDisabled(mod.slot, spec.idx, namPwrVal, mod.effectId)
                                val disabled = disabledIr || disabledPwr
                                val disabledReason = if (disabledPwr) "N/A (Power Off)" else "N/A (User IR)"
                                BlockParamRow(
                                    vm = vm,
                                    slot = mod.slot,
                                    cat = cat,
                                    mod = mod,
                                    spec = spec,
                                    disabled = disabled,
                                    disabledReason = disabledReason,
                                )
                            }
                        }
                    } else {
                        Text(
                            "Slot is empty in this preset — tap the header above to load an effect.",
                            color = StudioColors.Muted,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun BlockParamRow(
    vm: MainViewModel,
    slot: Int,
    cat: Int,
    mod: org.opengp150.suite.protocol.ModuleSnapshot,
    spec: ParamSpec,
    disabled: Boolean,
    disabledReason: String = "N/A (User IR)",
) {
    val raw = mod.params.getOrElse(spec.idx) { spec.min }
    val curVal = if (raw.isFinite()) raw.coerceIn(spec.min, spec.max) else spec.min
    val bound = vm.ccMaps.firstOrNull { it.enabled && it.blockSlot == slot && it.paramIdx == spec.idx }

    if (disabled) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(spec.label, modifier = Modifier.width(88.dp), style = MaterialTheme.typography.bodySmall, color = StudioColors.Muted)
            Text(disabledReason, style = MaterialTheme.typography.bodySmall, color = StudioColors.Muted, modifier = Modifier.weight(1f))
        }
        return
    }

    if (spec.isDiscrete) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(vertical = 3.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(spec.label, modifier = Modifier.width(88.dp), style = MaterialTheme.typography.bodySmall)
            if (spec.max == 1f && spec.min == 0f) {
                val isOn = curVal >= 0.5f
                FilterChip(
                    selected = isOn,
                    onClick = { vm.updateBlockParam(slot, spec.idx, if (isOn) 0f else 1f, commit = true, step = 1f) },
                    label = { Text(if (isOn) "ON" else "OFF") },
                )
            } else {
                val curInt = curVal.roundToInt().coerceIn(spec.min.roundToInt(), spec.max.roundToInt())
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedButton(
                        onClick = {
                            val next = (curInt - 1).coerceAtLeast(spec.min.roundToInt()).toFloat()
                            vm.updateBlockParam(slot, spec.idx, next, commit = true, step = 1f)
                        },
                        enabled = curInt > spec.min.roundToInt(),
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                    ) { Text("-") }
                    val discLabel = when {
                        cat == 3 && spec.idx == 6 -> vm.namSlotDisplayName(curInt)
                        cat == 6 && spec.idx == 3 -> vm.cabSlotDisplayName(curInt)
                        else -> BlockCatalog.formatValue(spec, curVal, cat)
                    }
                    Text(
                        discLabel,
                        style = MaterialTheme.typography.bodySmall,
                        fontWeight = FontWeight.Bold,
                    )
                    OutlinedButton(
                        onClick = {
                            val next = (curInt + 1).coerceAtMost(spec.max.roundToInt()).toFloat()
                            vm.updateBlockParam(slot, spec.idx, next, commit = true, step = 1f)
                        },
                        enabled = curInt < spec.max.roundToInt(),
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                    ) { Text("+") }
                }
            }
            OutlinedButton(
                onClick = { vm.armLearnParam(slot, spec.idx) },
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
            ) {
                Text(if (bound != null) "CC#${bound.ccNum}" else "Learn", style = MaterialTheme.typography.labelSmall)
            }
        }
    } else {
        val stepInc = if (vm.global.fineParamStep) {
            when {
                spec.step < 0.09f -> 0.05f
                spec.step >= 5f -> spec.step
                else -> 0.1f
            }
        } else {
            when {
                spec.step < 0.09f -> 0.05f
                spec.step >= 5f -> spec.step
                spec.max <= 10.5f && spec.min >= 0f -> 0.1f
                else -> spec.step.coerceAtLeast(1f)
            }
        }
        Column(modifier = Modifier.fillMaxWidth().padding(vertical = 2.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(spec.label, style = MaterialTheme.typography.bodySmall, color = StudioColors.Text)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        BlockCatalog.formatValue(spec, curVal, cat),
                        style = MaterialTheme.typography.labelMedium,
                        color = StudioColors.Amber,
                        fontWeight = FontWeight.Bold,
                    )
                    OutlinedButton(
                        onClick = { vm.armLearnParam(slot, spec.idx) },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                    ) {
                        Text(if (bound != null) "CC#${bound.ccNum}" else "Learn", style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OutlinedButton(
                    onClick = {
                        val next = (curVal - stepInc).coerceIn(spec.min, spec.max)
                        vm.updateBlockParam(slot, spec.idx, next, commit = true, step = stepInc)
                    },
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 0.dp),
                    modifier = Modifier.height(32.dp),
                ) { Text("-") }
                Slider(
                    value = curVal,
                    onValueChange = { nv ->
                        vm.isUserDragging = true
                        vm.updateBlockParam(slot, spec.idx, nv, commit = false, step = stepInc)
                    },
                    onValueChangeFinished = {
                        vm.isUserDragging = false
                        val finalVal = mod.params.getOrElse(spec.idx) { curVal }.coerceIn(spec.min, spec.max)
                        vm.updateBlockParam(slot, spec.idx, finalVal, commit = true, step = stepInc)
                    },
                    valueRange = spec.min..spec.max,
                    modifier = Modifier.weight(1f).padding(horizontal = 4.dp),
                )
                OutlinedButton(
                    onClick = {
                        val next = (curVal + stepInc).coerceIn(spec.min, spec.max)
                        vm.updateBlockParam(slot, spec.idx, next, commit = true, step = stepInc)
                    },
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 0.dp),
                    modifier = Modifier.height(32.dp),
                ) { Text("+") }
            }
        }
    }
}

@Composable
private fun SavePresetDialog(
    initialSlot: Int,
    initialName: String,
    onDismiss: () -> Unit,
    onSave: (slot: Int, name: String) -> Unit,
) {
    var slotVal by remember { mutableIntStateOf(initialSlot.coerceIn(1, 99)) }
    var nameText by remember { mutableStateOf(initialName.take(16)) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Save Preset to Flash", color = StudioColors.Amber, fontWeight = FontWeight.Bold) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Preset Name (max 16 chars):", style = MaterialTheme.typography.labelMedium)
                OutlinedTextField(
                    value = nameText,
                    onValueChange = { nameText = it.take(16) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("Name") },
                )
                Text("Target Slot (P001–P099):", style = MaterialTheme.typography.labelMedium)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    OutlinedButton(
                        onClick = { slotVal = if (slotVal <= 1) 99 else slotVal - 1 },
                    ) { Text("-") }
                    Text(
                        "P%03d".format(slotVal),
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.Bold,
                        color = StudioColors.Amber,
                    )
                    OutlinedButton(
                        onClick = { slotVal = if (slotVal >= 99) 1 else slotVal + 1 },
                    ) { Text("+") }
                }
            }
        },
        confirmButton = {
            Button(
                onClick = { onSave(slotVal, nameText.ifBlank { "Preset %03d".format(slotVal) }) },
                colors = ButtonDefaults.buttonColors(containerColor = StudioColors.Amber, contentColor = StudioColors.Canvas),
            ) { Text("Save to Flash") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun StompDeckScreen(vm: MainViewModel) {
    val stomps = vm.stomps
    val activeMask = vm.midiDiag.stompActiveMask
    Column(modifier = Modifier.fillMaxSize().padding(12.dp).verticalScroll(rememberScrollState())) {
        FlowRow(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            FilterChip(
                selected = vm.global.footswitchMode == 0,
                onClick = { vm.setFootswitchMode(0) },
                label = { Text("Patch Mode", maxLines = 1, overflow = TextOverflow.Ellipsis) },
            )
            FilterChip(
                selected = vm.global.footswitchMode == 1,
                onClick = { vm.setFootswitchMode(1) },
                label = { Text("Stomp Mode", maxLines = 1, overflow = TextOverflow.Ellipsis) },
            )
            Text(
                if (vm.midiDiag.clockLocked) "CLK ${vm.midiDiag.clockBpm} BPM" else "CLK Idle",
                color = if (vm.midiDiag.clockLocked) StudioColors.Green else StudioColors.Muted,
                style = MaterialTheme.typography.labelMedium,
                maxLines = 1,
                modifier = Modifier.align(Alignment.CenterVertically),
            )
        }
        Spacer(Modifier.height(6.dp))
        LearnBanner(vm)

        // 3x4 Stomp Deck Grid
        for (r in 0 until 3) {
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (c in 0 until 4) {
                    val idx = r * 4 + c
                    val st = stomps[idx]
                    val active = st.enabled && ((activeMask ushr idx) and 1) != 0
                    val sel = vm.selectedStomp == idx
                    val colTint = when (st.ledColor) {
                        1 -> StudioColors.Red; 2 -> StudioColors.Green; 3 -> StudioColors.Amber
                        4 -> StudioColors.Accent; 5 -> StudioColors.Magenta; 6 -> Color(0xFF26A69A)
                        else -> BlockCatalog.slotColor(st.targets.firstOrNull()?.slot ?: 2)
                    }
                    Card(
                        colors = CardDefaults.cardColors(
                            containerColor = if (active) StudioColors.CardDark else StudioColors.SurfaceDark,
                        ),
                        border = BorderStroke(
                            width = if (sel) 2.dp else 1.dp,
                            color = if (sel) StudioColors.Text else if (active) colTint else StudioColors.Border,
                        ),
                        modifier = Modifier.weight(1f).clickable { vm.selectedStomp = idx },
                    ) {
                        Column(Modifier.padding(8.dp)) {
                            Box(
                                Modifier.fillMaxWidth().height(5.dp).background(
                                    if (!st.enabled) StudioColors.Border else if (active) colTint else colTint.copy(alpha = 0.3f)
                                )
                            )
                            Spacer(Modifier.height(4.dp))
                            Text(
                                when (idx) { 0 -> "FS A"; 1 -> "FS B"; else -> "M${idx + 1}" },
                                fontWeight = FontWeight.Bold,
                                color = StudioColors.Amber,
                                style = MaterialTheme.typography.labelMedium,
                            )
                            val trig = when {
                                st.triggerKind == 0 && idx < 2 -> "HW FS"
                                st.triggerKind == 2 -> "N#${st.triggerNum}"
                                else -> "CC#${st.triggerNum}"
                            }
                            Text(trig, style = MaterialTheme.typography.labelSmall, color = StudioColors.Muted)
                            Spacer(Modifier.height(4.dp))
                            Button(
                                onClick = { vm.triggerStomp(idx) },
                                enabled = st.enabled,
                                colors = ButtonDefaults.buttonColors(
                                    containerColor = if (active) colTint else StudioColors.Border,
                                ),
                                modifier = Modifier.fillMaxWidth().height(30.dp),
                            ) {
                                Text(
                                    if (!st.enabled) "OFF" else if (active) "ON" else "BYP",
                                    style = MaterialTheme.typography.labelSmall,
                                )
                            }
                        }
                    }
                }
            }
            Spacer(Modifier.height(6.dp))
        }

        // Inspector for Selected Stomp
        val sIdx = vm.selectedStomp.coerceIn(0, 11)
        val cur = stomps[sIdx]
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(12.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "Inspect Stomp #${sIdx + 1}",
                        fontWeight = FontWeight.Bold,
                        color = StudioColors.Accent,
                    )
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(onClick = { vm.armLearnStomp(sIdx) }) { Text("MIDI Learn") }
                        Switch(
                            checked = cur.enabled,
                            onCheckedChange = { vm.saveStompSlot(sIdx, cur.copy(enabled = it)) },
                        )
                    }
                }
                Spacer(Modifier.height(6.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    listOf(0 to "Latch", 1 to "Momentary", 2 to "CC Thresh").forEach { (b, lbl) ->
                        FilterChip(
                            selected = cur.behavior == b,
                            onClick = { vm.saveStompSlot(sIdx, cur.copy(behavior = b)) },
                            label = { Text(lbl) },
                        )
                    }
                }
                Spacer(Modifier.height(6.dp))
                val t0 = cur.targets.firstOrNull() ?: StompTarget()
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "Target 1: ${BlockCatalog.STOMP_TARGET_LABELS.getOrElse(t0.kind) { "None" }}",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        OutlinedButton(onClick = {
                            val nextKind = (t0.kind + 1) % BlockCatalog.STOMP_TARGET_LABELS.size
                            val updated = listOf(t0.copy(kind = nextKind)) + cur.targets.drop(1)
                            vm.saveStompSlot(sIdx, cur.copy(targets = updated))
                        }) { Text("Cycle Action") }
                        OutlinedButton(onClick = {
                            val nextSlot = (t0.slot + 1) % 12
                            val updated = listOf(t0.copy(slot = nextSlot)) + cur.targets.drop(1)
                            vm.saveStompSlot(sIdx, cur.copy(targets = updated))
                        }) { Text("Slot: ${BlockCatalog.SLOT_NAMES[t0.slot.coerceIn(0, 11)]}") }
                    }
                }
            }
        }
    }
}

@Composable
fun MidiMapperScreen(vm: MainViewModel) {
    val md = vm.midiDiag
    LazyColumn(
        modifier = Modifier.fillMaxSize().padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item {
            LearnBanner(vm)
            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                border = BorderStroke(1.dp, StudioColors.Border),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(12.dp)) {
                    Text("LIVE MIDI MONITOR", fontWeight = FontWeight.Bold, color = StudioColors.Accent)
                    Spacer(Modifier.height(4.dp))
                    Text(
                        "USB RX: ${md.usbMidiRx}   BLE RX: ${md.bleMidiRx}   TRS RX: ${md.trsMidiRx}   TX: ${md.usbMidiTx}",
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    Text(
                        "Last: 0x%02X %d %d | Ch: %s | Clock: %s".format(
                            md.lastStatus,
                            md.lastD1,
                            md.lastD2,
                            if (md.midiCh == 0) "Omni" else md.midiCh.toString(),
                            if (md.clockLocked) "${md.clockBpm} BPM" else "Idle",
                        ),
                        style = MaterialTheme.typography.bodySmall,
                        color = StudioColors.Muted,
                    )
                }
            }
        }
        items((0 until 12).toList()) { idx ->
            val m = vm.ccMaps[idx]
            val blkName = when (m.blockSlot) {
                MidiCcParamMap.SLOT_GLOBAL_VOL -> "Global Vol"
                MidiCcParamMap.SLOT_GLOBAL_INPUT -> "Input Gain"
                else -> BlockCatalog.SLOT_NAMES.getOrElse(m.blockSlot) { "BLK" }
            }
            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                border = BorderStroke(1.dp, StudioColors.Border),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    modifier = Modifier.padding(10.dp).fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(
                            "#${idx + 1}  CC#${m.ccNum} -> $blkName Param ${m.paramIdx + 1}",
                            fontWeight = FontWeight.SemiBold,
                        )
                        Text(
                            "Range ${m.minPct}%..${m.maxPct}% | Ch ${if (m.midiCh == 0) "Omni" else m.midiCh} | Curve ${listOf("Lin", "Log", "Exp")[m.curve]}",
                            style = MaterialTheme.typography.bodySmall,
                            color = StudioColors.Muted,
                        )
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                        OutlinedButton(onClick = { vm.armLearnParam(m.blockSlot, m.paramIdx) }) {
                            Text("Learn")
                        }
                        Switch(
                            checked = m.enabled,
                            onCheckedChange = { vm.saveCcMap(idx, m.copy(enabled = it)) },
                        )
                    }
                }
            }
        }
    }
}

@Composable
fun VaultScreen(vm: MainViewModel) {
    val context = LocalContext.current
    var pendingIsNam by remember { mutableIntStateOf(1) }
    var pendingSlot by remember { mutableIntStateOf(0) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            vm.importVaultFile(context, uri, pendingIsNam == 1, pendingSlot)
        }
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize().padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item { OtaCard(vm) }
        if (vm.uploadProgress != null || vm.statusText.isNotBlank()) {
            item {
                Card(
                    colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                    border = BorderStroke(
                        1.dp,
                        if (vm.uploadProgress != null) StudioColors.Accent else StudioColors.Border,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        val p = vm.uploadProgress
                        if (p != null) {
                            Text(
                                "UPLOADING ASSET (${(p * 100).toInt()}%)",
                                fontWeight = FontWeight.Bold,
                                color = StudioColors.Accent,
                                style = MaterialTheme.typography.labelMedium,
                            )
                            LinearProgressIndicator(
                                progress = { p },
                                modifier = Modifier.fillMaxWidth().height(8.dp),
                                color = StudioColors.Accent,
                            )
                            Text(vm.uploadStage, style = MaterialTheme.typography.bodySmall, color = StudioColors.Text)
                        } else {
                            Text(vm.statusText, style = MaterialTheme.typography.bodySmall, color = StudioColors.Text)
                        }
                    }
                }
            }
        }
        item {
            Text("NAM A2-LITE VAULT (10 SLOTS)", fontWeight = FontWeight.Bold, color = StudioColors.Red)
        }
        items(vm.namSlots) { (slot, name) ->
            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                border = BorderStroke(1.dp, StudioColors.Border),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    modifier = Modifier.padding(10.dp).fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("NAM #${slot + 1}: $name", modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    OutlinedButton(
                        enabled = vm.uploadProgress == null,
                        onClick = {
                            pendingIsNam = 1; pendingSlot = slot
                            picker.launch(arrayOf("*/*"))
                        },
                    ) { Text("Load .nam") }
                }
            }
        }
        item {
            Spacer(Modifier.height(6.dp))
            Text("CABINET IR VAULT (10 SLOTS)", fontWeight = FontWeight.Bold, color = StudioColors.Green)
        }
        items(vm.cabSlots) { (slot, name) ->
            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                border = BorderStroke(1.dp, StudioColors.Border),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    modifier = Modifier.padding(10.dp).fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("CAB #${slot + 1}: $name", modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    OutlinedButton(
                        enabled = vm.uploadProgress == null,
                        onClick = {
                            pendingIsNam = 0; pendingSlot = slot
                            picker.launch(arrayOf("audio/*", "*/*"))
                        },
                    ) { Text("Load .wav") }
                }
            }
        }
    }
}

@Composable
fun SettingsTunerScreen(
    vm: MainViewModel,
    onConnectBle: (() -> Unit)? = null,
) {
    val context = LocalContext.current
    var showGlobalEq by remember { mutableStateOf(false) }
    if (showGlobalEq) {
        GlobalEqSubmenu(vm = vm, onBack = { showGlobalEq = false })
        return
    }
    val g = vm.global
    val tuner = vm.tuner
    val noteNames = listOf("C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B")

    Column(modifier = Modifier.fillMaxSize().padding(12.dp).verticalScroll(rememberScrollState())) {
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("CONNECTION", fontWeight = FontWeight.Bold, color = StudioColors.Accent)
                    Text(
                        vm.connectionKind.label,
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = FontWeight.Bold,
                        color = when (vm.connectionKind) {
                            org.opengp150.suite.transport.TransportKind.BLE_MIDI -> StudioColors.Accent
                            org.opengp150.suite.transport.TransportKind.USB_OTG -> StudioColors.Green
                            org.opengp150.suite.transport.TransportKind.DEMO -> StudioColors.Amber
                        },
                    )
                }
                Text(vm.connectionLabel, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.bodyMedium)
                Text(vm.statusText, style = MaterialTheme.typography.bodySmall, color = StudioColors.Muted)
                vm.uploadProgress?.let { p ->
                    LinearProgressIndicator(
                        progress = { p },
                        modifier = Modifier.fillMaxWidth(),
                        color = StudioColors.Accent,
                    )
                    Text(
                        "${(p * 100).toInt()}%  ${vm.uploadStage}",
                        style = MaterialTheme.typography.labelSmall,
                        color = StudioColors.Muted,
                    )
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Button(
                        onClick = { (onConnectBle ?: { vm.openBleScanner(context) }).invoke() },
                        colors = ButtonDefaults.buttonColors(containerColor = StudioColors.Accent),
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp),
                        modifier = Modifier.weight(1.2f),
                    ) {
                        Icon(
                            Icons.Default.Bluetooth,
                            contentDescription = null,
                            modifier = Modifier.size(16.dp),
                        )
                        Spacer(Modifier.width(4.dp))
                        Text("Connect BLE", maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = FontWeight.Bold)
                    }
                    OutlinedButton(
                        onClick = { vm.tryConnectUsb(context) },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                        modifier = Modifier.weight(1f),
                    ) {
                        Text("USB-C OTG", maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    OutlinedButton(
                        onClick = { vm.switchToDemo() },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                        modifier = Modifier.weight(0.75f),
                    ) {
                        Text("Demo", maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }

        Spacer(Modifier.height(10.dp))
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(12.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val nLabel = if (tuner.noteIdx in 0..11) "${noteNames[tuner.noteIdx]}${tuner.octave}" else "--"
                    Text("CHROMATIC TUNER: $nLabel (${tuner.cents} cents)", fontWeight = FontWeight.Bold)
                    Switch(
                        checked = tuner.enabled,
                        onCheckedChange = { vm.updateTuner(tuner.copy(enabled = it)) },
                    )
                }
                LinearProgressIndicator(
                    progress = { ((tuner.cents + 50).coerceIn(0, 100)) / 100f },
                    modifier = Modifier.fillMaxWidth().padding(top = 6.dp),
                )
            }
        }

        Spacer(Modifier.height(10.dp))
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("GLOBAL MIDI & HARDWARE I/O", fontWeight = FontWeight.Bold, color = StudioColors.Amber)

                Text("EXP/FS 6.35mm Jack Mode:", style = MaterialTheme.typography.labelMedium)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    listOf(0 to "Dual FS", 1 to "Ext EXP", 2 to "TRS MIDI").forEach { (m, lbl) ->
                        FilterChip(
                            selected = g.extJackMode == m,
                            onClick = { vm.updateGlobal(g.copy(extJackMode = m, expSource = if (m != 1) 0 else g.expSource)) },
                            label = { Text(lbl) },
                        )
                    }
                }

                Text("MIDI Input Source:", style = MaterialTheme.typography.labelMedium)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    listOf(0 to "TRS", 1 to "USB", 2 to "BLE", 3 to "All").forEach { (s, lbl) ->
                        FilterChip(
                            selected = g.midiInSource == s,
                            onClick = { vm.updateGlobal(g.copy(midiInSource = s)) },
                            label = { Text(lbl) },
                        )
                    }
                }

                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("MIDI TX Feedback")
                    Switch(checked = g.midiTxFeedback, onCheckedChange = { vm.updateGlobal(g.copy(midiTxFeedback = it)) })
                }
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("MIDI Clock Delay Sync")
                    Switch(checked = g.midiClockSync, onCheckedChange = { vm.updateGlobal(g.copy(midiClockSync = it)) })
                }
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("Auto-Save Preset on Switch")
                    Switch(checked = g.autoSavePreset, onCheckedChange = { vm.updateGlobal(g.copy(autoSavePreset = it)) })
                }
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("Extra-Fine Knob Step (0.1)")
                    Switch(checked = g.fineParamStep, onCheckedChange = { vm.updateGlobal(g.copy(fineParamStep = it)) })
                }

                Text("Master Output: ${g.outputVol}%")
                Slider(
                    value = g.outputVol.toFloat(),
                    onValueChange = { vm.updateGlobal(g.copy(outputVol = it.toInt())) },
                    valueRange = 0f..100f,
                )

                Text("EXP1 Target:", style = MaterialTheme.typography.labelMedium)
                Row(
                    modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    BlockCatalog.EXP_TARGETS.forEachIndexed { idx, lbl ->
                        FilterChip(
                            selected = g.expTarget == idx,
                            onClick = { vm.updateGlobal(g.copy(expTarget = idx)) },
                            label = { Text(lbl) },
                        )
                    }
                }
            }
        }

        Spacer(Modifier.height(10.dp))
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(12.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column {
                    Text("GLOBAL PARAMETRIC EQ", fontWeight = FontWeight.Bold, color = StudioColors.Teal)
                    Text(
                        if (g.eqEnabled) "Active (${if (g.eqPost) "Post" else "Pre"}-Chain)" else "Bypassed",
                        style = MaterialTheme.typography.bodySmall,
                        color = StudioColors.Muted,
                    )
                }
                Button(onClick = { showGlobalEq = true }) {
                    Text("Global EQ >")
                }
            }
        }
    }
}

private fun biquadMagDb(coeffs: FloatArray, w: Double): Double {
    val c1 = cos(w)
    val s1 = sin(w)
    val c2 = 2.0 * c1 * c1 - 1.0
    val s2 = 2.0 * s1 * c1
    val nr = coeffs[0] + coeffs[1] * c1 + coeffs[2] * c2
    val ni = -(coeffs[1] * s1 + coeffs[2] * s2)
    val dr = 1.0 + coeffs[3] * c1 + coeffs[4] * c2
    val di = -(coeffs[3] * s1 + coeffs[4] * s2)
    val mag2 = ((nr * nr + ni * ni) / (dr * dr + di * di).coerceAtLeast(1e-12)).coerceAtLeast(1e-12)
    return 10.0 * log10(mag2)
}

private fun evalGlobalEqMagDb(g: GlobalSettings, freqHz: Double): Float {
    val sr = 48000.0
    var accDb = 0.0
    if (g.eqLowCutHz in 20..500) {
        val w0 = 2.0 * PI * g.eqLowCutHz / sr
        val c = cos(w0)
        val alpha = sin(w0) / sqrt(2.0)
        val inv = 1.0 / (1.0 + alpha)
        val coeffs = floatArrayOf(
            ((1.0 + c) * 0.5 * inv).toFloat(),
            (-(1.0 + c) * inv).toFloat(),
            ((1.0 + c) * 0.5 * inv).toFloat(),
            (-2.0 * c * inv).toFloat(),
            ((1.0 - alpha) * inv).toFloat(),
        )
        accDb += biquadMagDb(coeffs, 2.0 * PI * freqHz / sr)
    }
    if (g.eqHighCutHz in 2000..20000) {
        val w0 = 2.0 * PI * g.eqHighCutHz / sr
        val c = cos(w0)
        val alpha = sin(w0) / sqrt(2.0)
        val inv = 1.0 / (1.0 + alpha)
        val coeffs = floatArrayOf(
            ((1.0 - c) * 0.5 * inv).toFloat(),
            ((1.0 - c) * inv).toFloat(),
            ((1.0 - c) * 0.5 * inv).toFloat(),
            (-2.0 * c * inv).toFloat(),
            ((1.0 - alpha) * inv).toFloat(),
        )
        accDb += biquadMagDb(coeffs, 2.0 * PI * freqHz / sr)
    }
    g.eqBands.forEachIndexed { idx, b ->
        val gdb = b.gainDb10 * 0.1
        if (kotlin.math.abs(gdb) > 0.05) {
            val f = b.freqHz.coerceIn(20, 20000).toDouble()
            val q = (b.qX10.coerceIn(3, 100) * 0.1)
            val a = 10.0.pow(gdb / 40.0)
            val w0 = 2.0 * PI * f / sr
            val c = cos(w0)
            val s = sin(w0)
            val alpha = s / (2.0 * q)
            val coeffs = when {
                idx == 0 && (g.eqBandTypes and 1) == 0 -> {
                    val tsa = 2.0 * sqrt(a) * alpha
                    val inv = 1.0 / ((a + 1.0) + (a - 1.0) * c + tsa)
                    floatArrayOf(
                        (a * ((a + 1.0) - (a - 1.0) * c + tsa) * inv).toFloat(),
                        (2.0 * a * ((a - 1.0) - (a + 1.0) * c) * inv).toFloat(),
                        (a * ((a + 1.0) - (a - 1.0) * c - tsa) * inv).toFloat(),
                        (-2.0 * ((a - 1.0) + (a + 1.0) * c) * inv).toFloat(),
                        (((a + 1.0) + (a - 1.0) * c - tsa) * inv).toFloat(),
                    )
                }
                idx == 3 && (g.eqBandTypes and 2) == 0 -> {
                    val tsa = 2.0 * sqrt(a) * alpha
                    val inv = 1.0 / ((a + 1.0) - (a - 1.0) * c + tsa)
                    floatArrayOf(
                        (a * ((a + 1.0) + (a - 1.0) * c + tsa) * inv).toFloat(),
                        (-2.0 * a * ((a - 1.0) + (a + 1.0) * c) * inv).toFloat(),
                        (a * ((a + 1.0) + (a - 1.0) * c - tsa) * inv).toFloat(),
                        (2.0 * ((a - 1.0) - (a + 1.0) * c) * inv).toFloat(),
                        (((a + 1.0) - (a - 1.0) * c - tsa) * inv).toFloat(),
                    )
                }
                else -> {
                    val inv = 1.0 / (1.0 + alpha / a)
                    floatArrayOf(
                        ((1.0 + alpha * a) * inv).toFloat(),
                        (-2.0 * c * inv).toFloat(),
                        ((1.0 - alpha * a) * inv).toFloat(),
                        (-2.0 * c * inv).toFloat(),
                        ((1.0 - alpha / a) * inv).toFloat(),
                    )
                }
            }
            accDb += biquadMagDb(coeffs, 2.0 * PI * freqHz / sr)
        }
    }
    return accDb.toFloat().coerceIn(-12f, 12f)
}

@Composable
private fun GlobalEqSubmenu(vm: MainViewModel, onBack: () -> Unit) {
    val g = vm.global
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OutlinedButton(onClick = onBack) { Text("< Back") }
            Text("GLOBAL PARAMETRIC EQ", fontWeight = FontWeight.Bold, color = StudioColors.Teal)
            Switch(checked = g.eqEnabled, onCheckedChange = { vm.updateGlobal(g.copy(eqEnabled = it)) })
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(selected = !g.eqPost, onClick = { vm.updateGlobal(g.copy(eqPost = false)) }, label = { Text("Pre") })
            FilterChip(selected = g.eqPost, onClick = { vm.updateGlobal(g.copy(eqPost = true)) }, label = { Text("Post") })
            OutlinedButton(onClick = {
                vm.updateGlobal(g.copy(eqLowCutHz = 0, eqHighCutHz = 0, eqBandTypes = 0, eqBands = GlobalEqBand.defaults()))
            }) { Text("Flat") }
        }
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.Canvas),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = Modifier.fillMaxWidth().height(120.dp),
        ) {
            Canvas(modifier = Modifier.fillMaxSize().padding(8.dp)) {
                val midY = size.height * 0.5f
                drawLine(StudioColors.Border, Offset(0f, midY), Offset(size.width, midY), strokeWidth = 2f)
                val path = Path()
                for (i in 0 until 64) {
                    val t = i / 63f
                    val hz = 20.0 * 1000.0.pow(t.toDouble())
                    val db = evalGlobalEqMagDb(g, hz)
                    val x = t * size.width
                    val y = ((12f - db) / 24f) * size.height
                    if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
                }
                drawPath(path, if (g.eqEnabled) StudioColors.Teal else StudioColors.Muted, style = Stroke(width = 4f))
            }
        }
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(12.dp)) {
                Text("Low Cut: ${if (g.eqLowCutHz == 0) "Off" else "${g.eqLowCutHz} Hz"}")
                Slider(
                    value = g.eqLowCutHz.toFloat(),
                    onValueChange = { v ->
                        val hz = if (v < 20f) 0 else v.roundToInt().coerceIn(20, 500)
                        vm.updateGlobal(g.copy(eqLowCutHz = hz))
                    },
                    valueRange = 0f..500f,
                )
                Text("High Cut: ${if (g.eqHighCutHz == 0) "Off" else "${g.eqHighCutHz} Hz"}")
                Slider(
                    value = if (g.eqHighCutHz == 0) 20000f else g.eqHighCutHz.toFloat(),
                    onValueChange = { v ->
                        val hz = if (v >= 19950f) 0 else v.roundToInt().coerceIn(2000, 20000)
                        vm.updateGlobal(g.copy(eqHighCutHz = hz))
                    },
                    valueRange = 2000f..20000f,
                )
            }
        }
        val bands = g.eqBands.ifEmpty { GlobalEqBand.defaults() }
        bands.forEachIndexed { idx, b ->
            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                border = BorderStroke(1.dp, StudioColors.Border),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(12.dp)) {
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Text("Band ${idx + 1}: ${b.freqHz} Hz | ${"%.1f".format(b.gainDb10 * 0.1f)} dB | Q ${"%.1f".format(b.qX10 * 0.1f)}", fontWeight = FontWeight.Bold)
                        if (idx == 0 || idx == 3) {
                            val bit = if (idx == 0) 1 else 2
                            val isPk = (g.eqBandTypes and bit) != 0
                            FilterChip(
                                selected = isPk,
                                onClick = { vm.updateGlobal(g.copy(eqBandTypes = g.eqBandTypes xor bit)) },
                                label = { Text(if (isPk) "Peak" else if (idx == 0) "LowShelf" else "HiShelf") },
                            )
                        }
                    }
                    Slider(
                        value = b.freqHz.toFloat(),
                        onValueChange = { nv ->
                            val next = bands.toMutableList()
                            next[idx] = b.copy(freqHz = nv.roundToInt().coerceIn(20, 20000))
                            vm.updateGlobal(g.copy(eqBands = next))
                        },
                        valueRange = 20f..20000f,
                    )
                    Slider(
                        value = b.gainDb10 * 0.1f,
                        onValueChange = { nv ->
                            val next = bands.toMutableList()
                            next[idx] = b.copy(gainDb10 = (nv * 10f).roundToInt().coerceIn(-120, 120))
                            vm.updateGlobal(g.copy(eqBands = next))
                        },
                        valueRange = -12f..12f,
                    )
                    Slider(
                        value = b.qX10 * 0.1f,
                        onValueChange = { nv ->
                            val next = bands.toMutableList()
                            next[idx] = b.copy(qX10 = (nv * 10f).roundToInt().coerceIn(3, 100))
                            vm.updateGlobal(g.copy(eqBands = next))
                        },
                        valueRange = 0.3f..10f,
                    )
                }
            }
        }
    }
}
