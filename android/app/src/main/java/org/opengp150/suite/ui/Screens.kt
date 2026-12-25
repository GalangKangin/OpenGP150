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
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Bluetooth
import androidx.compose.material.icons.filled.Check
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
import androidx.compose.material3.Surface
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
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.hypot
import kotlin.math.roundToInt
import org.opengp150.suite.MainViewModel
import org.opengp150.suite.protocol.BlockCatalog
import org.opengp150.suite.protocol.DrumState
import org.opengp150.suite.protocol.ExpMorphTarget
import org.opengp150.suite.protocol.GlobalEqBand
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.protocol.LooperState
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

        Surface(
            color = StudioColors.CardDark,
            border = BorderStroke(1.dp, StudioColors.Border),
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                OutlinedButton(
                    onClick = {
                        val prevSlot = if (preset.slot <= 1) 99 else preset.slot - 1
                        vm.switchPresetSlot(prevSlot)
                    },
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                    modifier = Modifier.height(32.dp),
                ) { Text("<", fontWeight = FontWeight.Bold) }
                Text(
                    "P%03d%s  %s".format(preset.slot, if (vm.presetDirty) "*" else "", preset.name),
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.Bold,
                    color = StudioColors.Amber,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f).clickable { showSaveAsDialog = true },
                )
                OutlinedButton(
                    onClick = {
                        val nextSlot = if (preset.slot >= 99) 1 else preset.slot + 1
                        vm.switchPresetSlot(nextSlot)
                    },
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                    modifier = Modifier.height(32.dp),
                ) { Text(">", fontWeight = FontWeight.Bold) }
                Button(
                    onClick = { vm.saveCurrentPreset(preset.slot, preset.name) },
                    enabled = !vm.isSaving,
                    colors = ButtonDefaults.buttonColors(
                        containerColor = if (vm.presetDirty) StudioColors.Amber else StudioColors.CardElevated,
                        contentColor = if (vm.presetDirty) StudioColors.Canvas else StudioColors.Text,
                    ),
                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                    modifier = Modifier.height(32.dp),
                ) {
                    Icon(Icons.Rounded.Save, contentDescription = "Save Preset", modifier = Modifier.size(14.dp))
                    Spacer(Modifier.width(4.dp))
                    Text(
                        when {
                            vm.isSaving -> "..."
                            vm.presetDirty -> "Save*"
                            else -> "Save"
                        },
                        fontWeight = FontWeight.Bold,
                        style = MaterialTheme.typography.labelSmall,
                        maxLines = 1,
                        softWrap = false,
                    )
                }
                OutlinedButton(
                    onClick = { showSaveAsDialog = true },
                    enabled = !vm.isSaving,
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                    modifier = Modifier.height(32.dp),
                ) {
                    Text("Rename", style = MaterialTheme.typography.labelSmall, maxLines = 1, softWrap = false)
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        // Gapless Scenes (S1..S4) + 3-Minute Hardware Looper strip
        Surface(
            color = StudioColors.CardDark,
            border = BorderStroke(1.dp, StudioColors.Border),
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text("SCENES", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold, color = StudioColors.Muted)
                    val defaultSceneColors = listOf(StudioColors.Accent, StudioColors.Amber, StudioColors.Red, StudioColors.Green)
                    val ledNames = listOf("Auto", "Red", "Green", "Amber", "Blue", "Mag", "Cyan")
                    val ledPalette = listOf(
                        StudioColors.Accent, StudioColors.Red, StudioColors.Green, StudioColors.Amber,
                        StudioColors.Accent, StudioColors.Magenta, StudioColors.Teal,
                    )
                    val scColors = vm.global.sceneLedColors
                    for (sIdx in 0..3) {
                        val active = vm.activeScene == sIdx
                        val cCode = scColors.getOrElse(sIdx) { 0 }.coerceIn(0, 6)
                        val col = if (cCode == 0) defaultSceneColors[sIdx] else ledPalette[cCode]
                        Button(
                            onClick = { vm.selectScene(sIdx) },
                            colors = ButtonDefaults.buttonColors(
                                containerColor = if (active) col else StudioColors.CardElevated,
                                contentColor = if (active) StudioColors.Canvas else col,
                            ),
                            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 2.dp),
                            modifier = Modifier.height(28.dp),
                        ) {
                            Text("S${sIdx + 1}", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold)
                        }
                    }
                    val curSceneCode = scColors.getOrElse(vm.activeScene) { 0 }.coerceIn(0, 6)
                    val curLedCol = if (curSceneCode == 0) defaultSceneColors[vm.activeScene.coerceIn(0, 3)] else ledPalette[curSceneCode]
                    OutlinedButton(
                        onClick = {
                            val nextColors = MutableList(4) { i -> scColors.getOrElse(i) { 0 }.coerceIn(0, 6) }
                            val si = vm.activeScene.coerceIn(0, 3)
                            nextColors[si] = (nextColors[si] + 1) % 7
                            vm.updateGlobal(vm.global.copy(sceneLedColors = nextColors))
                        },
                        border = BorderStroke(1.dp, curLedCol),
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                        modifier = Modifier.height(28.dp),
                    ) { Text("LED:${ledNames[curSceneCode]}", color = curLedCol, style = MaterialTheme.typography.labelSmall) }
                    Spacer(Modifier.weight(1f))
                    OutlinedButton(
                        onClick = { vm.copySceneToNext() },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                        modifier = Modifier.height(28.dp),
                    ) { Text("Copy->", style = MaterialTheme.typography.labelSmall) }
                    OutlinedButton(
                        onClick = { vm.resetActiveScene() },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                        modifier = Modifier.height(28.dp),
                    ) { Text("Reset", style = MaterialTheme.typography.labelSmall) }
                    OutlinedButton(
                        onClick = { vm.armLearnParam(MidiCcParamMap.SLOT_SCENE_SELECT, 0) },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                        modifier = Modifier.height(28.dp),
                    ) { Text("Learn Scn", style = MaterialTheme.typography.labelSmall) }
                }
                Spacer(Modifier.height(6.dp))
                val lp = vm.looper
                val lpCol = when (lp.state) {
                    LooperState.RECORDING -> StudioColors.Red
                    LooperState.PLAYING -> StudioColors.Green
                    LooperState.OVERDUBBING -> StudioColors.Amber
                    LooperState.STOPPED -> StudioColors.Text
                    LooperState.EMPTY -> StudioColors.Muted
                }
                val posS = lp.posMs / 1000L
                val denomS = (if (lp.lenMs > 0L) lp.lenMs else lp.maxMs).coerceAtLeast(1000L) / 1000L
                val frac = when {
                    lp.lenMs > 0L -> (lp.posMs.toFloat() / lp.lenMs.toFloat()).coerceIn(0f, 1f)
                    lp.state == LooperState.RECORDING -> (lp.posMs.toFloat() / lp.maxMs.coerceAtLeast(1L).toFloat()).coerceIn(0f, 1f)
                    else -> 0f
                }
                Row(
                    modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(lp.state.tag, color = lpCol, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold)
                    Text(
                        "%02d:%02d/%02d:%02d".format(posS / 60L, posS % 60L, denomS / 60L, denomS % 60L),
                        style = MaterialTheme.typography.labelSmall,
                        color = StudioColors.Text,
                    )
                    Button(
                        onClick = { vm.looperAction(0) },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                        modifier = Modifier.height(28.dp),
                    ) { Text("Rec/Play", style = MaterialTheme.typography.labelSmall) }
                    OutlinedButton(
                        onClick = { vm.looperAction(1) },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                        modifier = Modifier.height(28.dp),
                    ) { Text("Stop", style = MaterialTheme.typography.labelSmall) }
                    OutlinedButton(
                        onClick = { vm.looperAction(2) },
                        enabled = lp.undoAvail,
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                        modifier = Modifier.height(28.dp),
                    ) { Text("Undo", style = MaterialTheme.typography.labelSmall) }
                    OutlinedButton(
                        onClick = { vm.looperAction(3) },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                        modifier = Modifier.height(28.dp),
                    ) { Text("Clear", style = MaterialTheme.typography.labelSmall) }
                    FilterChip(
                        selected = !lp.postFx,
                        onClick = { vm.updateLooperConfig(lp.levelPct, lp.feedbackPct, false) },
                        label = { Text("Pre-FX", style = MaterialTheme.typography.labelSmall) },
                    )
                    FilterChip(
                        selected = lp.postFx,
                        onClick = { vm.updateLooperConfig(lp.levelPct, lp.feedbackPct, true) },
                        label = { Text("Post-FX", style = MaterialTheme.typography.labelSmall) },
                    )
                    FilterChip(
                        selected = vm.global.looperBarSync,
                        onClick = { vm.updateGlobal(vm.global.copy(looperBarSync = !vm.global.looperBarSync)) },
                        label = { Text("Bar-Sync", style = MaterialTheme.typography.labelSmall) },
                    )
                }
                LinearProgressIndicator(
                    progress = { frac },
                    color = lpCol,
                    trackColor = StudioColors.Canvas,
                    modifier = Modifier.fillMaxWidth().padding(top = 4.dp).height(4.dp),
                )
                Row(
                    modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text("Lvl ${lp.levelPct}%", style = MaterialTheme.typography.labelSmall, color = StudioColors.Muted)
                    Slider(
                        value = lp.levelPct.toFloat(),
                        onValueChange = { vm.updateLooperConfig(it.roundToInt().coerceIn(0, 100), lp.feedbackPct, lp.postFx) },
                        valueRange = 0f..100f,
                        modifier = Modifier.weight(1f).height(24.dp),
                    )
                    Text("FB ${lp.feedbackPct}%", style = MaterialTheme.typography.labelSmall, color = StudioColors.Muted)
                    Slider(
                        value = lp.feedbackPct.toFloat(),
                        onValueChange = { vm.updateLooperConfig(lp.levelPct, it.roundToInt().coerceIn(0, 100), lp.postFx) },
                        valueRange = 0f..100f,
                        modifier = Modifier.weight(1f).height(24.dp),
                    )
                }
            }
        }
        Spacer(Modifier.height(8.dp))
        var dragFromPos by remember { mutableStateOf<Int?>(null) }
        var dragOffset by remember { mutableStateOf(Offset.Zero) }
        val tileBounds = remember { mutableMapOf<Int, Rect>() }
        val hoverTargetPos = remember(dragFromPos, dragOffset) {
            val from = dragFromPos ?: return@remember null
            val src = tileBounds[from] ?: return@remember null
            val dropPt = src.center + dragOffset
            tileBounds.minByOrNull { (_, r) -> hypot(r.center.x - dropPt.x, r.center.y - dropPt.y) }?.key
        }

        for (row in 0 until 2) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                for (col in 0 until 6) {
                    val pos = row * 6 + col
                    val slot = preset.order.getOrElse(pos) { pos }.coerceIn(0, 11)
                    val m = preset.modules.getOrNull(slot)
                    val isEmpty = m == null || BlockCatalog.isEmptyEffect(m.effectId)
                    val on = !isEmpty && m!!.enabled
                    val colTint = BlockCatalog.slotColor(slot, m?.effectId ?: 0L)
                    val sel = vm.selectedBlock == slot
                    val isDragSrc = dragFromPos == pos
                    val isDropTarget = dragFromPos != null && dragFromPos != pos && hoverTargetPos == pos
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .onGloballyPositioned { coords ->
                                val tl = coords.positionInWindow()
                                tileBounds[pos] = Rect(tl, Size(coords.size.width.toFloat(), coords.size.height.toFloat()))
                            }
                            .graphicsLayer { alpha = if (isDragSrc) 0.35f else 1f }
                            .clip(RoundedCornerShape(6.dp))
                            .background(if (on) StudioColors.CardDark else StudioColors.SurfaceDark)
                            .border(
                                width = if (isDropTarget || sel) 2.dp else 1.dp,
                                color = when {
                                    isDropTarget -> StudioColors.AccentOrange
                                    sel -> StudioColors.Text
                                    on -> colTint
                                    else -> StudioColors.Border
                                },
                                shape = RoundedCornerShape(6.dp),
                            )
                            .pointerInput(pos, preset.order) {
                                detectDragGesturesAfterLongPress(
                                    onDragStart = {
                                        dragFromPos = pos
                                        dragOffset = Offset.Zero
                                    },
                                    onDrag = { change, amount ->
                                        change.consume()
                                        dragOffset += amount
                                    },
                                    onDragCancel = {
                                        dragFromPos = null
                                        dragOffset = Offset.Zero
                                    },
                                    onDragEnd = {
                                        val from = dragFromPos
                                        val src = from?.let { tileBounds[it] }
                                        if (from != null && src != null) {
                                            val dropPt = src.center + dragOffset
                                            val target = tileBounds.minByOrNull { (_, r) ->
                                                hypot(r.center.x - dropPt.x, r.center.y - dropPt.y)
                                            }?.key
                                            if (target != null && target != from) {
                                                vm.reorderChain(from, target)
                                            }
                                        }
                                        dragFromPos = null
                                        dragOffset = Offset.Zero
                                    },
                                )
                            }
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
                        val slotCat = if (isEmpty) slot else BlockCatalog.categoryFromId(slot, m!!.effectId)
                        Text(
                            if (isEmpty) BlockCatalog.SLOT_NAMES[slot] else BlockCatalog.categoryShortName(slotCat),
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
                                    "${BlockCatalog.SLOT_NAMES[mod.slot]} (${BlockCatalog.categoryShortName(cat)})",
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
                                        if (cs > 0) {
                                            vm.cabSlotDisplayName(cs)
                                        } else {
                                            val cabI = (mod.params.getOrElse(6) { 0f }.coerceIn(0f, 7f) + 0.5f).toInt()
                                            val ma = (mod.params.getOrElse(7) { 0f }.coerceIn(0f, 3f) + 0.5f).toInt()
                                            val mb = (mod.params.getOrElse(10) { 1f }.coerceIn(0f, 3f) + 0.5f).toInt()
                                            val va = mod.params.getOrElse(4) { 80f }
                                            val vb = mod.params.getOrElse(5) { 50f }
                                            val micStr = when {
                                                va > 0.1f && vb > 0.1f -> "${BlockCatalog.CAB_MIC_TAGS.getOrElse(ma) { "57" }} + ${BlockCatalog.CAB_MIC_TAGS.getOrElse(mb) { "121" }}"
                                                va > 0.1f -> BlockCatalog.CAB_MIC_NAMES.getOrElse(ma) { "Dyn 57" }
                                                vb > 0.1f -> BlockCatalog.CAB_MIC_NAMES.getOrElse(mb) { "Rib 121" }
                                                else -> "Muted"
                                            }
                                            "${BlockCatalog.CAB_MODEL_NAMES.getOrElse(cabI) { "Cab" }} · $micStr"
                                        }
                                    }
                                    cat == BlockCatalog.CAT_AMP_MIX -> {
                                        val maxSrc = (7 + BlockCatalog.NAM_BANK).toFloat()
                                        val sa = (mod.params.getOrElse(0) { 0f }.coerceIn(0f, maxSrc) + 0.5f).toInt()
                                        val sb = (mod.params.getOrElse(6) { 2f }.coerceIn(0f, maxSrc) + 0.5f).toInt()
                                        val lblA = if (sa >= 8) vm.namSlotDisplayName(sa - 7) else BlockCatalog.categoryModels(4).getOrElse(sa) { "Amp A" }
                                        val lblB = if (sb >= 8) vm.namSlotDisplayName(sb - 7) else BlockCatalog.categoryModels(4).getOrElse(sb) { "Amp B" }
                                        val isSeries = mod.params.getOrElse(15) { 0f } >= 0.5f
                                        if (isSeries) "$lblA -> $lblB" else "$lblA + $lblB"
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
                                if (isEmpty || cat != BlockCatalog.CAT_AMP_MIX) {
                                    DropdownMenuItem(
                                        text = { Text("Load AMP MIX (Dual A/B)", color = StudioColors.Magenta, fontWeight = FontWeight.Bold) },
                                        onClick = {
                                            modelMenuExpanded = false
                                            vm.setBlockEffect(mod.slot, BlockCatalog.effectIdForModel(BlockCatalog.CAT_AMP_MIX, 0))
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
                        StudioCompactSwitch(
                            checked = !isEmpty && mod.enabled,
                            onCheckedChange = { if (!isEmpty) vm.toggleBlockPower(mod.slot) },
                            accentColor = BlockCatalog.slotColor(mod.slot, mod.effectId),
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
                        if (cat == BlockCatalog.CAT_EQ && (modelIdx == BlockCatalog.EQ_GTR7 || modelIdx == BlockCatalog.EQ_BASS7)) {
                            var selBand by remember(mod.effectId) { mutableIntStateOf(0) }
                            val tags = if (modelIdx == BlockCatalog.EQ_BASS7) {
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
                        } else if (cat == BlockCatalog.CAT_EQ && modelIdx == BlockCatalog.EQ_PARA5) {
                            val blockCol = BlockCatalog.slotColor(mod.slot, mod.effectId)
                            var peqTab by remember(mod.slot) { mutableIntStateOf(0) }
                            val peqG = KnobMath.peqBlockAsGlobalSettings(modelIdx, mod.params)
                            if (peqG != null) {
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text(
                                        "5-BAND PARAMETRIC EQ (20 Hz – 20 kHz)",
                                        style = MaterialTheme.typography.labelSmall,
                                        fontWeight = FontWeight.Bold,
                                        color = blockCol,
                                    )
                                    OutlinedButton(
                                        onClick = {
                                            listOf(0 to 20f, 2 to 0f, 5 to 0f, 8 to 0f, 11 to 0f, 14 to 0f, 16 to 20000f, 17 to 0f).forEach { (pi, dv) ->
                                                vm.updateBlockParam(mod.slot, pi, dv, commit = true, step = 0.1f)
                                            }
                                        },
                                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                        modifier = Modifier.height(28.dp),
                                    ) { Text("Flat", style = MaterialTheme.typography.labelSmall) }
                                }
                                Spacer(Modifier.height(4.dp))
                                StudioEqVisualizer(
                                    eqSettings = peqG,
                                    enabled = mod.enabled,
                                    accentColor = blockCol,
                                    bandLabels = listOf("B1", "B2", "B3", "B4", "B5"),
                                    onBandDrag = { bi, hz, db, commit ->
                                        val (fLo, fHi) = when (bi) {
                                            0 -> 30f to 400f
                                            1 -> 100f to 1200f
                                            2 -> 250f to 4000f
                                            3 -> 800f to 8000f
                                            else -> 2000f to 16000f
                                        }
                                        peqTab = bi
                                        vm.updateBlockParam(mod.slot, 1 + bi * 3, hz.coerceIn(fLo, fHi), commit = commit, step = 5f)
                                        vm.updateBlockParam(mod.slot, 2 + bi * 3, db.coerceIn(-15f, 15f), commit = commit, step = 0.1f)
                                    },
                                )
                                Spacer(Modifier.height(6.dp))
                            }
                            Row(
                                modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                listOf("B1 Low", "B2 LoMid", "B3 Mid", "B4 HiMid", "B5 High", "Cuts/Lvl").forEachIndexed { idx, lbl ->
                                    FilterChip(
                                        selected = peqTab == idx,
                                        onClick = { peqTab = idx },
                                        label = { Text(lbl, maxLines = 1) },
                                    )
                                }
                            }
                            Spacer(Modifier.height(4.dp))
                            val tabIdxs = when (peqTab) {
                                0 -> listOf(1, 2, 3)
                                1 -> listOf(4, 5, 6)
                                2 -> listOf(7, 8, 9)
                                3 -> listOf(10, 11, 12)
                                4 -> listOf(13, 14, 15)
                                else -> listOf(0, 16, 17)
                            }
                            val tabSpecs = tabIdxs.mapNotNull { pi -> specs.firstOrNull { it.idx == pi } }
                            StudioParamGrid(vm = vm, mod = mod, cat = cat, specs = tabSpecs)
                        } else if (cat == BlockCatalog.CAT_EQ) {
                            StudioParamGrid(vm = vm, mod = mod, cat = cat, specs = specs)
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
                        } else if (cat == BlockCatalog.CAT_AMP_MIX) {
                            var ampMixTab by remember(mod.slot) { mutableIntStateOf(0) }
                            val tabCol = when (ampMixTab) {
                                0 -> StudioColors.Accent
                                1 -> StudioColors.Magenta
                                else -> BlockCatalog.slotColor(mod.slot, mod.effectId)
                            }
                            StudioSegmentedControl(
                                options = listOf("Amp A", "Amp B", "Mix"),
                                selectedIndex = ampMixTab,
                                onSelect = { ampMixTab = it },
                                accentColor = tabCol,
                            )
                            Spacer(Modifier.height(8.dp))
                            when (ampMixTab) {
                                0 -> StudioParamGrid(vm = vm, mod = mod, cat = cat, specs = specs.filter { it.idx in 0..5 })
                                1 -> StudioParamGrid(vm = vm, mod = mod, cat = cat, specs = specs.filter { it.idx in 6..11 })
                                else -> {
                                    StudioParamGrid(vm = vm, mod = mod, cat = cat, specs = specs.filter { it.idx in 12..13 })
                                    val flags = (mod.params.getOrElse(14) { 0f }.coerceIn(0f, 3f) + 0.5f).toInt()
                                    val phInv = (flags and 1) != 0
                                    val stPan = (flags and 2) != 0
                                    Spacer(Modifier.height(6.dp))
                                    Row(
                                        modifier = Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text("Phase B", style = MaterialTheme.typography.bodySmall)
                                        StudioSegmentedControl(
                                            options = listOf("0°", "180°"),
                                            selectedIndex = if (phInv) 1 else 0,
                                            onSelect = { sel ->
                                                val nf = (flags and 1.inv()) or sel
                                                vm.updateBlockParam(mod.slot, 14, nf.toFloat(), commit = true, step = 1f)
                                            },
                                            accentColor = StudioColors.Magenta,
                                            modifier = Modifier.width(120.dp),
                                        )
                                    }
                                    Spacer(Modifier.height(6.dp))
                                    Row(
                                        modifier = Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text("Routing", style = MaterialTheme.typography.bodySmall)
                                        StudioSegmentedControl(
                                            options = listOf("Mono Sum", "Stereo A/B"),
                                            selectedIndex = if (stPan) 1 else 0,
                                            onSelect = { sel ->
                                                val nf = (flags and 2.inv()) or (sel shl 1)
                                                vm.updateBlockParam(mod.slot, 14, nf.toFloat(), commit = true, step = 1f)
                                            },
                                            accentColor = tabCol,
                                            modifier = Modifier.width(180.dp),
                                        )
                                    }
                                    Spacer(Modifier.height(6.dp))
                                    val isSeriesMode = mod.params.getOrElse(15) { 0f } >= 0.5f
                                    Row(
                                        modifier = Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text("Signal Mode", style = MaterialTheme.typography.bodySmall)
                                        StudioSegmentedControl(
                                            options = listOf("Parallel", "Series A->B"),
                                            selectedIndex = if (isSeriesMode) 1 else 0,
                                            onSelect = { sel ->
                                                vm.updateBlockParam(mod.slot, 15, sel.toFloat(), commit = true, step = 1f)
                                            },
                                            accentColor = tabCol,
                                            modifier = Modifier.width(180.dp),
                                        )
                                    }
                                }
                            }
                        } else if (cat == 6) {
                            var micTab by remember(mod.slot) { mutableIntStateOf(0) }
                            val irActive = mod.params.getOrElse(3) { 0f } >= 0.5f
                            val isStereoCab = mod.params.getOrElse(15) { 0f } >= 0.5f
                            Row(
                                modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    "Channel Mode",
                                    style = MaterialTheme.typography.bodySmall,
                                    fontWeight = FontWeight.SemiBold,
                                )
                                StudioSegmentedControl(
                                    options = listOf("Mono", "Stereo"),
                                    selectedIndex = if (isStereoCab) 1 else 0,
                                    onSelect = { sel ->
                                        vm.updateBlockParam(mod.slot, 15, sel.toFloat(), commit = true, step = 1f)
                                    },
                                    accentColor = BlockCatalog.slotColor(mod.slot, mod.effectId),
                                    modifier = Modifier.width(156.dp),
                                )
                            }
                            StudioParamGrid(
                                vm = vm,
                                mod = mod,
                                cat = cat,
                                specs = specs.filter { it.idx in listOf(3, 6, 0, 1, 2) },
                            )
                            Spacer(Modifier.height(6.dp))
                            if (irActive) {
                                Text(
                                    "Built-in Dual-Mic & Room N/A (User IR active)",
                                    style = MaterialTheme.typography.labelMedium,
                                    color = StudioColors.Amber,
                                )
                                Spacer(Modifier.height(4.dp))
                            }
                            val volA = mod.params.getOrElse(4) { 80f }.coerceIn(0f, 100f)
                            val volB = mod.params.getOrElse(5) { 50f }.coerceIn(0f, 100f)
                            val maIdx = (mod.params.getOrElse(7) { 0f }.coerceIn(0f, 3f) + 0.5f).toInt()
                            val mbIdx = (mod.params.getOrElse(10) { 1f }.coerceIn(0f, 3f) + 0.5f).toInt()
                            val posA = mod.params.getOrElse(8) { 25f }.coerceIn(0f, 100f)
                            val dstA = mod.params.getOrElse(9) { 20f }.coerceIn(0f, 100f)
                            val posB = mod.params.getOrElse(11) { 55f }.coerceIn(0f, 100f)
                            val dstB = mod.params.getOrElse(12) { 30f }.coerceIn(0f, 100f)
                            val flags = (mod.params.getOrElse(13) { 0f }.coerceIn(0f, 7f) + 0.5f).toInt()

                            StudioDualMicCabVisualizer(
                                enabled = !irActive,
                                micATag = BlockCatalog.CAB_MIC_TAGS.getOrElse(maIdx) { "57" },
                                volA = volA,
                                posA = posA,
                                distA = dstA,
                                micBTag = BlockCatalog.CAB_MIC_TAGS.getOrElse(mbIdx) { "121" },
                                volB = volB,
                                posB = posB,
                                distB = dstB,
                                selectedMic = micTab,
                                onSelectMic = { micTab = it },
                                onDragMic = { mIdx, pVal, dVal, commit ->
                                    val (piP, piD) = if (mIdx == 0) 8 to 9 else 11 to 12
                                    vm.updateBlockParam(mod.slot, piP, pVal, commit = commit, step = 0.1f)
                                    vm.updateBlockParam(mod.slot, piD, dVal, commit = commit, step = 0.1f)
                                },
                            )
                            if (!irActive) {
                                Spacer(Modifier.height(8.dp))
                                for ((mIdx, vIdx, oIdx, lbl, col) in listOf(
                                    listOf(0, 4, 5, "A · ${BlockCatalog.CAB_MIC_NAMES.getOrElse(maIdx) { "Dyn 57" }}", StudioColors.Accent),
                                    listOf(1, 5, 4, "B · ${BlockCatalog.CAB_MIC_NAMES.getOrElse(mbIdx) { "Rib 121" }}", StudioColors.Amber),
                                )) {
                                    val mi = mIdx as Int
                                    val vi = vIdx as Int
                                    val oi = oIdx as Int
                                    val curVol = if (mi == 0) volA else volB
                                    Row(
                                        modifier = Modifier.fillMaxWidth(),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text(
                                            lbl as String,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = if (curVol > 0.1f) col as Color else StudioColors.Muted,
                                            fontWeight = FontWeight.Bold,
                                            modifier = Modifier.width(88.dp).clickable { micTab = mi },
                                        )
                                        Slider(
                                            value = curVol,
                                            onValueChange = { vm.updateBlockParam(mod.slot, vi, it, commit = false, step = 0.1f) },
                                            onValueChangeFinished = { vm.updateBlockParam(mod.slot, vi, curVol, commit = true, step = 0.1f) },
                                            valueRange = 0f..100f,
                                            modifier = Modifier.weight(1f),
                                        )
                                        OutlinedButton(
                                            onClick = {
                                                val nv = if (curVol <= 0.1f) (if (mi == 0) 80f else 50f) else 0f
                                                vm.updateBlockParam(mod.slot, vi, nv, commit = true, step = 0.1f)
                                            },
                                            contentPadding = PaddingValues(horizontal = 6.dp, vertical = 2.dp),
                                        ) { Text(if (curVol <= 0.1f) "UNM" else "M", style = MaterialTheme.typography.labelSmall) }
                                        Spacer(Modifier.width(4.dp))
                                        OutlinedButton(
                                            onClick = {
                                                if (curVol <= 0.1f) {
                                                    vm.updateBlockParam(mod.slot, vi, if (mi == 0) 80f else 50f, commit = true, step = 0.1f)
                                                }
                                                vm.updateBlockParam(mod.slot, oi, 0f, commit = true, step = 0.1f)
                                            },
                                            contentPadding = PaddingValues(horizontal = 6.dp, vertical = 2.dp),
                                        ) { Text("S", style = MaterialTheme.typography.labelSmall) }
                                    }
                                }
                                StudioSegmentedControl(
                                    options = listOf("Mic A (${BlockCatalog.CAB_MIC_TAGS.getOrElse(maIdx) { "57" }})", "Mic B (${BlockCatalog.CAB_MIC_TAGS.getOrElse(mbIdx) { "121" }})"),
                                    selectedIndex = micTab,
                                    onSelect = { micTab = it },
                                    accentColor = if (micTab == 0) StudioColors.Accent else StudioColors.Amber,
                                )
                                Spacer(Modifier.height(6.dp))
                                val micIdxs = if (micTab == 0) listOf(7, 8, 9, 14) else listOf(10, 11, 12, 14)
                                StudioParamGrid(
                                    vm = vm,
                                    mod = mod,
                                    cat = cat,
                                    specs = specs.filter { it.idx in micIdxs },
                                )
                                val bitAxis = if (micTab == 0) 1 else 2
                                val offAxis = (flags and bitAxis) != 0
                                Row(
                                    modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text(if (micTab == 0) "Mic A Axis" else "Mic B Axis", style = MaterialTheme.typography.bodySmall)
                                    StudioSegmentedControl(
                                        options = listOf("0° On-Axis", "45° Off-Axis"),
                                        selectedIndex = if (offAxis) 1 else 0,
                                        onSelect = { sel ->
                                            val nf = if (sel == 1) (flags or bitAxis) else (flags and bitAxis.inv())
                                            vm.updateBlockParam(mod.slot, 13, nf.toFloat(), commit = true, step = 1f)
                                        },
                                        accentColor = if (micTab == 0) StudioColors.Accent else StudioColors.Amber,
                                        modifier = Modifier.width(190.dp),
                                    )
                                }
                                if (micTab == 1) {
                                    val phaseInv = (flags and 4) != 0
                                    Row(
                                        modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text("Mic B Phase", style = MaterialTheme.typography.bodySmall)
                                        StudioSegmentedControl(
                                            options = listOf("0° Normal", "180° Invert"),
                                            selectedIndex = if (phaseInv) 1 else 0,
                                            onSelect = { sel ->
                                                val nf = if (sel == 1) (flags or 4) else (flags and 4.inv())
                                                vm.updateBlockParam(mod.slot, 13, nf.toFloat(), commit = true, step = 1f)
                                            },
                                            accentColor = StudioColors.Red,
                                            modifier = Modifier.width(190.dp),
                                        )
                                    }
                                }
                            }
                        } else {
                            StudioParamGrid(vm = vm, mod = mod, cat = cat, specs = specs)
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
                StudioSegmentedControl(
                    options = listOf("ON", "OFF"),
                    selectedIndex = if (curVal >= 0.5f) 0 else 1,
                    onSelect = { idx ->
                        vm.updateBlockParam(slot, spec.idx, if (idx == 0) 1f else 0f, commit = true, step = 1f)
                    },
                    accentColor = BlockCatalog.slotColor(slot, mod.effectId),
                    modifier = Modifier.width(104.dp),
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
                        cat == BlockCatalog.CAT_AMP_MIX && (spec.idx == 0 || spec.idx == 6) -> {
                            if (curInt >= 8) vm.namSlotDisplayName(curInt - 7)
                            else BlockCatalog.formatValue(spec, curVal, cat)
                        }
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
private fun StudioParamGrid(
    vm: MainViewModel,
    mod: org.opengp150.suite.protocol.ModuleSnapshot,
    cat: Int,
    specs: List<ParamSpec>,
) {
    val cabIrSlot = if (cat == 6) mod.params.getOrElse(3) { 0f } else 0f
    val namPwrVal = if (cat == 3) mod.params.getOrElse(10) { 0f } else 0f
    val accentCol = BlockCatalog.slotColor(mod.slot, mod.effectId)
    val discreteSpecs = specs.filter { spec ->
        val disabled = BlockCatalog.isCabParamDisabledForIr(mod.slot, spec.idx, cabIrSlot, mod.effectId) ||
            BlockCatalog.isNamPowerParamDisabled(mod.slot, spec.idx, namPwrVal, mod.effectId)
        spec.isDiscrete || disabled
    }
    val knobSpecs = specs.filterNot { it in discreteSpecs }

    discreteSpecs.forEach { spec ->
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
    if (knobSpecs.isNotEmpty()) {
        Spacer(Modifier.height(6.dp))
        val cols = if (LocalConfiguration.current.screenWidthDp >= 600) 4 else 3
        knobSpecs.chunked(cols).forEach { rowSpecs ->
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                rowSpecs.forEach { spec ->
                    val curVal = mod.params.getOrElse(spec.idx) { spec.min }
                    val bound = vm.ccMaps.firstOrNull { it.enabled && it.blockSlot == mod.slot && it.paramIdx == spec.idx }
                    StudioRotaryKnob(
                        spec = spec,
                        cat = cat,
                        value = curVal,
                        accentColor = accentCol,
                        fineStepMode = vm.global.fineParamStep,
                        boundCc = bound?.ccNum,
                        onValueChange = { nv, commit ->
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
                            vm.updateBlockParam(mod.slot, spec.idx, nv, commit = commit, step = stepInc)
                        },
                        onArmLearn = { vm.armLearnParam(mod.slot, spec.idx) },
                        modifier = Modifier.weight(1f),
                    )
                }
                repeat(cols - rowSpecs.size) {
                    Spacer(Modifier.weight(1f))
                }
            }
            Spacer(Modifier.height(6.dp))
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
    val context = LocalContext.current
    val isWide = LocalConfiguration.current.screenWidthDp >= 600
    var visualMode by remember { mutableStateOf(true) }
    var actionTab by remember { mutableIntStateOf(0) } // 0=FX Multi, 1=A/B Swap, 2=System, 3=Param CC
    var swapPickSide by remember { mutableIntStateOf(0) } // 0=Source A, 1=Source B

    val stomps = vm.stomps
    val activeMask = vm.midiDiag.stompActiveMask
    val md = vm.midiDiag
    val rxTotal = md.usbMidiRx + md.bleMidiRx + md.trsMidiRx

    val sIdx = vm.selectedStomp.coerceIn(0, 11)
    val cur = stomps.getOrElse(sIdx) { org.opengp150.suite.protocol.StompAssign() }
    val t0 = cur.targets.firstOrNull() ?: StompTarget()

    fun effectiveBlockMask(st: org.opengp150.suite.protocol.StompAssign): Int {
        if (st.blockMask != 0) return st.blockMask
        var m = 0
        for (t in st.targets) {
            if (t.kind == 1) m = m or (1 shl t.slot.coerceIn(0, 11))
        }
        return m
    }

    fun slotTileLabel(slotIdx: Int): String {
        val mod = vm.preset.modules.getOrNull(slotIdx)
        val cat = if (mod != null && !BlockCatalog.isEmptyEffect(mod.effectId)) {
            BlockCatalog.categoryFromId(slotIdx, mod.effectId)
        } else {
            slotIdx
        }
        val base = if (cat == BlockCatalog.CAT_AMP_MIX) {
            "AMIX"
        } else {
            BlockCatalog.categoryShortName(cat)
        }
        var total = 0
        var ord = 0
        for (i in 0 until 12) {
            val m = vm.preset.modules.getOrNull(i) ?: continue
            if (BlockCatalog.isEmptyEffect(m.effectId)) continue
            val c = BlockCatalog.categoryFromId(i, m.effectId)
            if (c == cat) {
                total += 1
                if (i == slotIdx) ord = total
            }
        }
        return if (total > 1 && ord > 0) "$base $ord" else base
    }

    fun summaryPill(st: org.opengp150.suite.protocol.StompAssign): String {
        if (!st.enabled) return "OFF"
        val t = st.targets.firstOrNull() ?: return "NONE"
        return when (t.kind) {
            1 -> slotTileLabel(t.slot.coerceIn(0, 11))
            2 -> "AMIX A/B"
            4 -> "TAP"
            5 -> "TUNER"
            7 -> "PST +"
            8 -> "PST -"
            10 -> "SCENE S${(t.param % 4) + 1}"
            11 -> "SCENE +"
            13 -> "LOOP REC"
            14 -> "LOOP STP"
            15 -> {
                val mask = effectiveBlockMask(st)
                val names = (0 until 12).filter { ((mask ushr it) and 1) != 0 }.map { slotTileLabel(it) }
                if (names.isEmpty()) "MULTI" else names.take(3).joinToString("·")
            }
            16 -> "${slotTileLabel(t.slot.coerceIn(0, 11))}↔${slotTileLabel(t.param.coerceIn(0, 11))}"
            17 -> "LOOP CLR"
            else -> BlockCatalog.STOMP_TARGET_LABELS.getOrElse(t.kind) { "NONE" }
        }
    }

    @Composable
    fun ControllerStripCard(modifier: Modifier = Modifier) {
        Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                "GP-150 HARDWARE FOOTSWITCHES & EXTERNAL MIDI BANK",
                style = MaterialTheme.typography.labelSmall,
                fontWeight = FontWeight.Bold,
                color = StudioColors.Muted,
            )
            for (r in 0 until 3) {
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (c in 0 until 4) {
                        val idx = r * 4 + c
                        val st = stomps[idx]
                        val active = st.enabled && ((activeMask ushr idx) and 1) != 0
                        val sel = vm.selectedStomp == idx
                        val colTint = when (st.ledColor) {
                            1 -> StudioColors.Red; 2 -> StudioColors.Green; 3 -> StudioColors.Amber
                            4 -> StudioColors.Accent; 5 -> StudioColors.Magenta; 6 -> StudioColors.Teal
                            else -> BlockCatalog.slotColor(st.targets.firstOrNull()?.slot ?: 2)
                        }
                        val swTitle = when (idx) {
                            0 -> "FS A"
                            1 -> "FS B"
                            2 -> "SW A"
                            3 -> "SW B"
                            4 -> "SW C"
                            5 -> "SW D"
                            else -> "M${idx + 1}"
                        }
                        val trig = when {
                            st.triggerKind == 0 && idx < 2 -> "HW FS"
                            st.triggerKind == 2 -> "N#${st.triggerNum}"
                            else -> "CC#${st.triggerNum}"
                        }
                        Card(
                            colors = CardDefaults.cardColors(
                                containerColor = if (sel) StudioColors.CardElevated else if (active) StudioColors.CardDark else StudioColors.SurfaceDark,
                            ),
                            border = BorderStroke(
                                width = if (sel) 2.dp else 1.dp,
                                color = if (sel) StudioColors.Accent else if (active) colTint else StudioColors.Border,
                            ),
                            modifier = Modifier.weight(1f).clickable {
                                vm.selectedStomp = idx
                                actionTab = when (st.targets.firstOrNull()?.kind ?: 0) {
                                    16 -> 1
                                    in listOf(4, 5, 7, 8, 9, 10, 11, 12, 13, 14, 17) -> 2
                                    else -> 0
                                }
                            },
                        ) {
                            Column(Modifier.padding(6.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                Box(
                                    Modifier.fillMaxWidth().height(4.dp).clip(RoundedCornerShape(2.dp)).background(
                                        if (!st.enabled) StudioColors.Border else if (active) colTint else colTint.copy(alpha = 0.35f)
                                    )
                                )
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text(
                                        swTitle,
                                        fontWeight = FontWeight.Bold,
                                        color = if (idx < 2) StudioColors.Amber else StudioColors.Text,
                                        style = MaterialTheme.typography.labelMedium,
                                        maxLines = 1,
                                    )
                                    Text(
                                        trig,
                                        style = MaterialTheme.typography.labelSmall,
                                        color = StudioColors.Accent,
                                        maxLines = 1,
                                    )
                                }
                                Surface(
                                    color = StudioColors.Canvas,
                                    shape = RoundedCornerShape(4.dp),
                                    modifier = Modifier.fillMaxWidth(),
                                ) {
                                    Text(
                                        summaryPill(st),
                                        style = MaterialTheme.typography.labelSmall,
                                        color = if (st.enabled) StudioColors.Text else StudioColors.Muted,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.padding(horizontal = 4.dp, vertical = 2.dp),
                                    )
                                }
                                if (idx >= 2) {
                                    Text(
                                        "TRS/USB/BT",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = StudioColors.Muted,
                                        maxLines = 1,
                                    )
                                } else {
                                    Button(
                                        onClick = { vm.triggerStomp(idx) },
                                        enabled = st.enabled,
                                        colors = ButtonDefaults.buttonColors(
                                            containerColor = if (active) colTint else StudioColors.CardDark,
                                            contentColor = if (active) StudioColors.Canvas else StudioColors.Text,
                                        ),
                                        contentPadding = PaddingValues(0.dp),
                                        modifier = Modifier.fillMaxWidth().height(22.dp),
                                    ) {
                                        Text(
                                            if (active) "ON" else "BYP",
                                            style = MaterialTheme.typography.labelSmall,
                                            fontWeight = FontWeight.Bold,
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }

            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                border = BorderStroke(1.dp, StudioColors.Border),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text("BT MIDI CONTROLLER BRIDGE", fontWeight = FontWeight.Bold, color = StudioColors.Accent, style = MaterialTheme.typography.labelMedium)
                            Text(
                                vm.btBridgeConnectedName?.let { "Bridged: $it (${vm.btBridgeRxCount} fwd)" }
                                    ?: "Pair wireless BLE MIDI foot controller -> GP-150",
                                style = MaterialTheme.typography.bodySmall,
                                color = if (vm.btBridgeConnectedName != null) StudioColors.Green else StudioColors.Muted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        if (vm.btBridgeConnectedName != null) {
                            OutlinedButton(
                                onClick = { vm.disconnectBtMidiController() },
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                modifier = Modifier.height(28.dp),
                            ) { Text("Disconnect", style = MaterialTheme.typography.labelSmall) }
                        } else {
                            OutlinedButton(
                                onClick = { vm.scanBtMidiControllers(context) },
                                enabled = !vm.btBridgeScanning,
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                modifier = Modifier.height(28.dp),
                            ) { Text(if (vm.btBridgeScanning) "Scanning..." else "Scan BT Pedal", style = MaterialTheme.typography.labelSmall) }
                        }
                    }
                    if (vm.btBridgeDevices.isNotEmpty() && vm.btBridgeConnectedName == null) {
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            for (dev in vm.btBridgeDevices.take(4)) {
                                OutlinedButton(
                                    onClick = { vm.connectBtMidiController(context, dev) },
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                    modifier = Modifier.height(26.dp),
                                ) {
                                    Text("${dev.name} (${dev.rssi}dBm)", style = MaterialTheme.typography.labelSmall)
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    @Composable
    fun VisualTargetPickerCard(modifier: Modifier = Modifier) {
        val swName = when (sIdx) {
            0 -> "FS A"; 1 -> "FS B"; 2 -> "SW A"; 3 -> "SW B"; 4 -> "SW C"; 5 -> "SW D"; else -> "M${sIdx + 1}"
        }
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(
                            "$swName  (${if (cur.triggerKind == 0 && sIdx < 2) "Hardware FS" else "CC#${cur.triggerNum}"})",
                            fontWeight = FontWeight.Bold,
                            color = StudioColors.Accent,
                        )
                        Text(
                            "Channel: ${if (cur.midiCh == 0) "Omni" else "Ch ${cur.midiCh}"} | TRS + USB + BT MIDI",
                            style = MaterialTheme.typography.labelSmall,
                            color = StudioColors.Muted,
                        )
                    }
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        OutlinedButton(
                            onClick = { vm.armLearnStomp(sIdx) },
                            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                            modifier = Modifier.height(30.dp),
                        ) { Text("MIDI Learn", style = MaterialTheme.typography.labelSmall) }
                        StudioCompactSwitch(
                            checked = cur.enabled,
                            onCheckedChange = { vm.saveStompSlot(sIdx, cur.copy(enabled = it)) },
                            accentColor = StudioColors.Green,
                        )
                    }
                }

                val uiBehaviorIdx = when (cur.behavior) {
                    0 -> 0
                    2 -> 1
                    else -> 2
                }
                StudioSegmentedControl(
                    options = listOf("Toggle on Press", "Follow CC (0/127)", "Momentary"),
                    selectedIndex = uiBehaviorIdx,
                    onSelect = { idx ->
                        val fwBeh = when (idx) {
                            0 -> 0
                            1 -> 2
                            else -> 1
                        }
                        vm.saveStompSlot(sIdx, cur.copy(behavior = fwBeh, enabled = true))
                    },
                    accentColor = StudioColors.Teal,
                    modifier = Modifier.fillMaxWidth(),
                )

                StudioSegmentedControl(
                    options = listOf("FX Multi-Toggle", "A/B Swap", "System", "Param CC"),
                    selectedIndex = actionTab.coerceIn(0, 3),
                    onSelect = { actionTab = it },
                    accentColor = StudioColors.Accent,
                    modifier = Modifier.fillMaxWidth(),
                )

                when (actionTab) {
                    0 -> {
                        val curMask = effectiveBlockMask(cur)
                        Text(
                            "Tap modules to multi-toggle with one press (e.g. DLY + RVB):",
                            style = MaterialTheme.typography.labelSmall,
                            color = StudioColors.Muted,
                        )
                        for (row in 0 until 2) {
                            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                for (col in 0 until 6) {
                                    val slot = row * 6 + col
                                    val selected = ((curMask ushr slot) and 1) != 0
                                    val accent = BlockCatalog.slotColor(slot)
                                    val lbl = slotTileLabel(slot)
                                    Box(
                                        modifier = Modifier
                                            .weight(1f)
                                            .height(52.dp)
                                            .clip(RoundedCornerShape(6.dp))
                                            .background(if (selected) accent.copy(alpha = 0.22f) else StudioColors.SurfaceDark)
                                            .border(
                                                width = if (selected) 1.5.dp else 1.dp,
                                                color = if (selected) StudioColors.Accent else StudioColors.Border,
                                                shape = RoundedCornerShape(6.dp),
                                            )
                                            .clickable {
                                                val nextMask = curMask xor (1 shl slot)
                                                val firstSlot = (0 until 12).firstOrNull { ((nextMask ushr it) and 1) != 0 } ?: slot
                                                val popCount = Integer.bitCount(nextMask)
                                                val newTarget = if (popCount <= 1) {
                                                    StompTarget(kind = 1, slot = firstSlot)
                                                } else {
                                                    StompTarget(kind = 15, slot = firstSlot)
                                                }
                                                vm.saveStompSlot(
                                                    sIdx,
                                                    cur.copy(
                                                        enabled = true,
                                                        blockMask = nextMask,
                                                        targets = listOf(newTarget) + cur.targets.drop(1),
                                                    ),
                                                )
                                            },
                                        contentAlignment = Alignment.Center,
                                    ) {
                                        Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                            Box(
                                                Modifier.width(22.dp).height(3.dp).background(accent, RoundedCornerShape(2.dp)),
                                            )
                                            Spacer(Modifier.height(4.dp))
                                            Text(
                                                lbl,
                                                style = MaterialTheme.typography.labelSmall,
                                                fontWeight = FontWeight.Bold,
                                                color = if (selected) StudioColors.Text else StudioColors.Muted,
                                                maxLines = 1,
                                            )
                                        }
                                        if (selected) {
                                            Box(
                                                modifier = Modifier
                                                    .align(Alignment.TopEnd)
                                                    .padding(3.dp)
                                                    .size(14.dp)
                                                    .clip(CircleShape)
                                                    .background(StudioColors.Accent),
                                                contentAlignment = Alignment.Center,
                                            ) {
                                                Icon(
                                                    Icons.Default.Check,
                                                    contentDescription = "Selected",
                                                    tint = StudioColors.Canvas,
                                                    modifier = Modifier.size(10.dp),
                                                )
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    1 -> {
                        val slotA = if (t0.kind == 16) t0.slot.coerceIn(0, 11) else 4
                        val slotB = if (t0.kind == 16) t0.param.coerceIn(0, 11) else 3
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            OutlinedButton(
                                onClick = { swapPickSide = 0 },
                                border = BorderStroke(if (swapPickSide == 0) 2.dp else 1.dp, if (swapPickSide == 0) StudioColors.Accent else StudioColors.Border),
                                modifier = Modifier.weight(1f),
                            ) { Text("Source A: ${slotTileLabel(slotA)}", fontWeight = FontWeight.Bold) }
                            Text("↔", color = StudioColors.Accent, fontWeight = FontWeight.Bold)
                            OutlinedButton(
                                onClick = { swapPickSide = 1 },
                                border = BorderStroke(if (swapPickSide == 1) 2.dp else 1.dp, if (swapPickSide == 1) StudioColors.Accent else StudioColors.Border),
                                modifier = Modifier.weight(1f),
                            ) { Text("Source B: ${slotTileLabel(slotB)}", fontWeight = FontWeight.Bold) }
                        }
                        for (row in 0 until 2) {
                            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                for (col in 0 until 6) {
                                    val slot = row * 6 + col
                                    val isA = slot == slotA
                                    val isB = slot == slotB
                                    val accent = BlockCatalog.slotColor(slot)
                                    Box(
                                        modifier = Modifier
                                            .weight(1f)
                                            .height(46.dp)
                                            .clip(RoundedCornerShape(6.dp))
                                            .background(if (isA || isB) accent.copy(alpha = 0.24f) else StudioColors.SurfaceDark)
                                            .border(
                                                width = if (isA || isB) 1.5.dp else 1.dp,
                                                color = if (isA || isB) StudioColors.Accent else StudioColors.Border,
                                                shape = RoundedCornerShape(6.dp),
                                            )
                                            .clickable {
                                                val nextA = if (swapPickSide == 0) slot else slotA
                                                val nextB = if (swapPickSide == 1) slot else slotB
                                                vm.saveStompSlot(
                                                    sIdx,
                                                    cur.copy(
                                                        enabled = true,
                                                        blockMask = 0,
                                                        targets = listOf(StompTarget(kind = 16, slot = nextA, param = nextB)) + cur.targets.drop(1),
                                                    ),
                                                )
                                            },
                                        contentAlignment = Alignment.Center,
                                    ) {
                                        Text(
                                            when {
                                                isA -> "A:${slotTileLabel(slot)}"
                                                isB -> "B:${slotTileLabel(slot)}"
                                                else -> slotTileLabel(slot)
                                            },
                                            style = MaterialTheme.typography.labelSmall,
                                            fontWeight = FontWeight.Bold,
                                            color = if (isA || isB) StudioColors.Text else StudioColors.Muted,
                                        )
                                    }
                                }
                            }
                        }
                    }

                    2 -> {
                        data class SysTile(val label: String, val kind: Int, val param: Int = 0)
                        val tiles = listOf(
                            SysTile("Tuner", 5, 0),
                            SysTile("Tap Tempo", 4, 0),
                            SysTile("Scene S1", 10, 0),
                            SysTile("Scene S2", 10, 1),
                            SysTile("Scene S3", 10, 2),
                            SysTile("Scene S4", 10, 3),
                            SysTile("Scene Next", 11, 0),
                            SysTile("Preset -", 8, 0),
                            SysTile("Preset +", 7, 0),
                            SysTile("Loop Rec/Ply", 13, 0),
                            SysTile("Loop Stop", 14, 0),
                            SysTile("Loop Clear", 17, 0),
                        )
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            for (tile in tiles) {
                                val selected = t0.kind == tile.kind && (tile.kind != 10 || t0.param == tile.param)
                                OutlinedButton(
                                    onClick = {
                                        vm.saveStompSlot(
                                            sIdx,
                                            cur.copy(
                                                enabled = true,
                                                blockMask = 0,
                                                targets = listOf(StompTarget(kind = tile.kind, slot = 0, param = tile.param)) + cur.targets.drop(1),
                                            ),
                                        )
                                    },
                                    border = BorderStroke(
                                        if (selected) 1.5.dp else 1.dp,
                                        if (selected) StudioColors.Accent else StudioColors.Border,
                                    ),
                                    colors = ButtonDefaults.outlinedButtonColors(
                                        containerColor = if (selected) StudioColors.Accent.copy(alpha = 0.2f) else StudioColors.SurfaceDark,
                                    ),
                                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                                    modifier = Modifier.height(34.dp),
                                ) {
                                    Text(
                                        tile.label,
                                        style = MaterialTheme.typography.labelSmall,
                                        fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
                                        color = if (selected) StudioColors.Accent else StudioColors.Text,
                                    )
                                }
                            }
                        }
                    }

                    else -> {
                        val mIdx = sIdx.coerceIn(0, 11)
                        val m = vm.ccMaps.getOrElse(mIdx) { MidiCcParamMap() }
                        Text("CC Map #${mIdx + 1}: CC#${m.ccNum} -> ${slotTileLabel(m.blockSlot.coerceIn(0, 11))} P${m.paramIdx + 1}", fontWeight = FontWeight.SemiBold)
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            OutlinedButton(onClick = { vm.armLearnParam(m.blockSlot, m.paramIdx) }) { Text("Learn Param CC") }
                            OutlinedButton(onClick = { vm.saveCcMap(mIdx, m.copy(blockSlot = (m.blockSlot + 1) % 12, enabled = true)) }) {
                                Text("Slot: ${slotTileLabel(m.blockSlot.coerceIn(0, 11))}")
                            }
                            OutlinedButton(onClick = { vm.saveCcMap(mIdx, m.copy(paramIdx = (m.paramIdx + 1) % 15, enabled = true)) }) {
                                Text("Param P${m.paramIdx + 1}")
                            }
                            OutlinedButton(onClick = { vm.saveCcMap(mIdx, m.copy(ccNum = (m.ccNum + 1) and 0x7F, enabled = true)) }) {
                                Text("CC#${m.ccNum} +1")
                            }
                        }
                    }
                }
            }
        }
    }

    Column(modifier = Modifier.fillMaxSize().padding(12.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            StudioSegmentedControl(
                options = listOf("Visual", "List"),
                selectedIndex = if (visualMode) 0 else 1,
                onSelect = { visualMode = (it == 0) },
                accentColor = StudioColors.Accent,
                modifier = Modifier.width(136.dp),
            )
            OutlinedButton(
                onClick = { vm.applyFourSwitchTemplate() },
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                modifier = Modifier.height(32.dp).weight(1f),
            ) {
                Text("Quick Setup: 4-Switch MIDI (A-D)", style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Box(
                    Modifier
                        .size(10.dp)
                        .clip(CircleShape)
                        .background(if (rxTotal > 0) StudioColors.Accent else StudioColors.Border),
                )
                Text(
                    if (md.clockLocked) "${md.clockBpm} BPM" else "RX $rxTotal",
                    color = if (md.clockLocked || rxTotal > 0) StudioColors.Accent else StudioColors.Muted,
                    style = MaterialTheme.typography.labelSmall,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                )
            }
        }

        StudioSegmentedControl(
            options = listOf("Patch", "Stomp", "Scenes", "Hybrid", "Setlist"),
            selectedIndex = vm.global.footswitchMode.coerceIn(0, 4),
            onSelect = { vm.setFootswitchMode(it) },
            modifier = Modifier.fillMaxWidth(),
        )
        LearnBanner(vm)

        if (visualMode) {
            if (isWide) {
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    ControllerStripCard(modifier = Modifier.weight(1f))
                    VisualTargetPickerCard(modifier = Modifier.weight(1f))
                }
            } else {
                ControllerStripCard()
                VisualTargetPickerCard()
            }
        } else {
            for (idx in 0 until 12) {
                val st = stomps[idx]
                val title = when (idx) { 0 -> "FS A"; 1 -> "FS B"; 2 -> "SW A"; 3 -> "SW B"; 4 -> "SW C"; 5 -> "SW D"; else -> "M${idx + 1}" }
                Card(
                    colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                    border = BorderStroke(1.dp, if (vm.selectedStomp == idx) StudioColors.Accent else StudioColors.Border),
                    modifier = Modifier.fillMaxWidth().clickable { vm.selectedStomp = idx },
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 8.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                "$title  |  ${if (st.triggerKind == 0 && idx < 2) "HW FS" else "CC#${st.triggerNum}"} -> ${summaryPill(st)}",
                                fontWeight = FontWeight.SemiBold,
                                color = if (st.enabled) StudioColors.Text else StudioColors.Muted,
                            )
                            Text(
                                "Mode: ${when (st.behavior) { 0 -> "Toggle on Press"; 2 -> "Follow CC"; else -> "Momentary" }} | Ch: ${if (st.midiCh == 0) "Omni" else st.midiCh}",
                                style = MaterialTheme.typography.labelSmall,
                                color = StudioColors.Muted,
                            )
                        }
                        StudioCompactSwitch(
                            checked = st.enabled,
                            onCheckedChange = { vm.saveStompSlot(idx, st.copy(enabled = it)) },
                        )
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
            val slotChoices = (0..11).toList() + listOf(
                MidiCcParamMap.SLOT_SCENE_SELECT,
                MidiCcParamMap.SLOT_LOOPER_LEVEL,
                MidiCcParamMap.SLOT_GLOBAL_PARAM,
                MidiCcParamMap.SLOT_GLOBAL_VOL,
                MidiCcParamMap.SLOT_GLOBAL_INPUT,
            )
            val blkName = when (m.blockSlot) {
                MidiCcParamMap.SLOT_GLOBAL_PARAM -> "Global Prm"
                MidiCcParamMap.SLOT_LOOPER_LEVEL -> "Looper Lv"
                MidiCcParamMap.SLOT_SCENE_SELECT -> "Scene S1-S4"
                MidiCcParamMap.SLOT_GLOBAL_VOL -> "Global Vol"
                MidiCcParamMap.SLOT_GLOBAL_INPUT -> "Input Gain"
                else -> {
                    val slotIdx = m.blockSlot.coerceIn(0, 11)
                    val mod = vm.preset.modules.getOrNull(slotIdx)
                    val cat = if (mod != null && !BlockCatalog.isEmptyEffect(mod.effectId)) BlockCatalog.categoryFromId(slotIdx, mod.effectId) else slotIdx
                    val base = if (cat == BlockCatalog.CAT_AMP_MIX) "AMIX" else BlockCatalog.categoryShortName(cat)
                    var tot = 0; var ord = 0
                    for (i in 0 until 12) {
                        val mm = vm.preset.modules.getOrNull(i) ?: continue
                        if (!BlockCatalog.isEmptyEffect(mm.effectId) && BlockCatalog.categoryFromId(i, mm.effectId) == cat) {
                            tot++; if (i == slotIdx) ord = tot
                        }
                    }
                    if (tot > 1 && ord > 0) "$base $ord" else base
                }
            }
            val paramLbl = when (m.blockSlot) {
                MidiCcParamMap.SLOT_SCENE_SELECT -> "S1-S4"
                MidiCcParamMap.SLOT_LOOPER_LEVEL -> "Level"
                MidiCcParamMap.SLOT_GLOBAL_VOL -> "MasterVol"
                MidiCcParamMap.SLOT_GLOBAL_INPUT -> "InputGain"
                MidiCcParamMap.SLOT_GLOBAL_PARAM -> listOf(
                    "MasterVol", "InputGain", "BT Vol", "USB Play",
                    "USB Rec", "Drum BPM", "Loop Lvl", "Loop FB", "Scene"
                ).getOrElse(m.paramIdx) { "G#${m.paramIdx}" }
                else -> "P${m.paramIdx + 1}"
            }
            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                border = BorderStroke(1.dp, StudioColors.Border),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(10.dp).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                "#${idx + 1}  CC#${m.ccNum} -> $blkName $paramLbl",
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
                            StudioCompactSwitch(
                                checked = m.enabled,
                                onCheckedChange = { vm.saveCcMap(idx, m.copy(enabled = it)) },
                            )
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                        OutlinedButton(
                            onClick = {
                                val ci = slotChoices.indexOf(m.blockSlot).let { if (it < 0) 0 else it }
                                val nextSlot = slotChoices[(ci + 1) % slotChoices.size]
                                vm.saveCcMap(idx, m.copy(blockSlot = nextSlot))
                            },
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                            modifier = Modifier.height(28.dp),
                        ) { Text("Tgt: $blkName", style = MaterialTheme.typography.labelSmall) }
                        OutlinedButton(
                            onClick = {
                                val pMod = if (m.blockSlot == MidiCcParamMap.SLOT_GLOBAL_PARAM) 9 else 18
                                vm.saveCcMap(idx, m.copy(paramIdx = (m.paramIdx + 1) % pMod))
                            },
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                            modifier = Modifier.height(28.dp),
                        ) { Text("Prm: $paramLbl", style = MaterialTheme.typography.labelSmall) }
                        OutlinedButton(
                            onClick = { vm.saveCcMap(idx, m.copy(ccNum = (m.ccNum + 1) and 0x7F)) },
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                            modifier = Modifier.height(28.dp),
                        ) { Text("CC+", style = MaterialTheme.typography.labelSmall) }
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
            Text("CABINET IR / .NAM VAULT (10 SLOTS)", fontWeight = FontWeight.Bold, color = StudioColors.Green)
        }
        vm.pendingSequentialRig?.let { (seqName, seqRig) ->
            item {
                val saveAmpLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
                    if (uri != null && seqRig.stage0Json.isNotEmpty()) {
                        runCatching { context.contentResolver.openOutputStream(uri)?.use { it.write(seqRig.stage0Json.toByteArray(Charsets.UTF_8)) } }
                    }
                }
                val saveCabLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
                    if (uri != null && seqRig.stage1Json.isNotEmpty()) {
                        runCatching { context.contentResolver.openOutputStream(uri)?.use { it.write(seqRig.stage1Json.toByteArray(Charsets.UTF_8)) } }
                    }
                }
                Card(
                    colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                    border = BorderStroke(1.dp, StudioColors.Accent),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(
                            "$seqName · Sequential · ${seqRig.layerCount} Layers",
                            color = StudioColors.Accent,
                            fontWeight = FontWeight.Bold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                "Stage 0 -> NAM, Stage 1 -> CAB",
                                style = MaterialTheme.typography.bodySmall,
                                color = StudioColors.Muted,
                                modifier = Modifier.weight(1f),
                            )
                            OutlinedButton(
                                onClick = { saveAmpLauncher.launch("${seqName}_stage0_amp.nam") },
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                modifier = Modifier.height(26.dp),
                            ) { Text("Extract Amp", style = MaterialTheme.typography.labelSmall) }
                            OutlinedButton(
                                onClick = { saveCabLauncher.launch("${seqName}_stage1_cab.nam") },
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                modifier = Modifier.height(26.dp),
                            ) { Text("Extract Cab", style = MaterialTheme.typography.labelSmall) }
                        }
                    }
                }
            }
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
                            picker.launch(arrayOf("*/*"))
                        },
                    ) { Text("Load IR/.nam") }
                }
            }
        }
        item {
            Spacer(Modifier.height(6.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("CUSTOM C/C++ FX (.OGFX · 8 SLOTS)", fontWeight = FontWeight.Bold, color = StudioColors.Accent)
                TextButton(onClick = { vm.refreshUserFx() }) { Text("Refresh") }
            }
        }
        items(vm.userFxSlots) { fx ->
            var pendingFxSlot by remember { mutableIntStateOf(fx.slot) }
            var showCatMenu by remember { mutableStateOf(false) }
            var showAssignMenu by remember { mutableStateOf(false) }
            val fxPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
                if (uri != null) {
                    vm.importUserFxFile(context, uri, pendingFxSlot, null)
                }
            }
            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                border = BorderStroke(1.dp, if (fx.isFaulted) StudioColors.Red else StudioColors.Border),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        val title = if (fx.occupied) {
                            "FX #${fx.slot + 1}: ${fx.name} [${fx.categoryLabel}]${if (fx.isFaulted) " !" else ""}"
                        } else {
                            "FX #${fx.slot + 1}: (Empty)"
                        }
                        Text(title, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        OutlinedButton(
                            enabled = vm.uploadProgress == null,
                            onClick = {
                                pendingFxSlot = fx.slot
                                fxPicker.launch(arrayOf("*/*"))
                            },
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                        ) { Text("Load .ogfx", style = MaterialTheme.typography.labelSmall) }
                    }
                    if (fx.occupied) {
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Box {
                                OutlinedButton(
                                    onClick = { showCatMenu = true },
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                ) { Text("Class: ${fx.categoryLabel}", style = MaterialTheme.typography.labelSmall) }
                                DropdownMenu(expanded = showCatMenu, onDismissRequest = { showCatMenu = false }) {
                                    BlockCatalog.USER_FX_CATEGORIES.forEach { (code, label) ->
                                        DropdownMenuItem(
                                            text = { Text(label) },
                                            onClick = {
                                                showCatMenu = false
                                                vm.classifyUserFx(fx.slot, code)
                                            },
                                        )
                                    }
                                }
                            }
                            Box {
                                OutlinedButton(
                                    onClick = { showAssignMenu = true },
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                ) { Text("Assign", style = MaterialTheme.typography.labelSmall) }
                                DropdownMenu(expanded = showAssignMenu, onDismissRequest = { showAssignMenu = false }) {
                                    for (ch in 0 until 12) {
                                        DropdownMenuItem(
                                            text = { Text("Slot ${ch + 1} (${BlockCatalog.SLOT_NAMES[ch]})") },
                                            onClick = {
                                                showAssignMenu = false
                                                vm.assignUserFx(fx.slot, ch)
                                            },
                                        )
                                    }
                                }
                            }
                            OutlinedButton(
                                onClick = { vm.deleteUserFx(fx.slot) },
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                            ) { Text("Del", color = StudioColors.Red, style = MaterialTheme.typography.labelSmall) }
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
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
        OtaCard(vm)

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
                    Column(modifier = Modifier.weight(1f)) {
                        Text("TUNER", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold, color = StudioColors.Amber)
                        Text(
                            "$nLabel  (${tuner.cents} cents)",
                            fontWeight = FontWeight.Bold,
                            style = MaterialTheme.typography.titleMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    StudioCompactSwitch(
                        checked = tuner.enabled,
                        onCheckedChange = { vm.updateTuner(tuner.copy(enabled = it)) },
                        accentColor = StudioColors.Amber,
                    )
                }
                LinearProgressIndicator(
                    progress = { ((tuner.cents + 50).coerceIn(0, 100)) / 100f },
                    color = StudioColors.Amber,
                    trackColor = StudioColors.Canvas,
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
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
                StudioSegmentedControl(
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
                    modifier = Modifier.fillMaxWidth(),
                )

                Text("MIDI Input Source:", style = MaterialTheme.typography.labelMedium)
                StudioSegmentedControl(
                    options = listOf("TRS", "USB", "BLE", "All"),
                    selectedIndex = g.midiInSource.coerceIn(0, 3),
                    onSelect = { s -> vm.updateGlobal(g.copy(midiInSource = s)) },
                    modifier = Modifier.fillMaxWidth(),
                )

                Text("MIDI CC Profile:", style = MaterialTheme.typography.labelMedium)
                StudioSegmentedControl(
                    options = listOf("Factory CC Map", "Custom"),
                    selectedIndex = g.midiCcProfile.coerceIn(0, 1),
                    onSelect = { p -> vm.updateGlobal(g.copy(midiCcProfile = p)) },
                    modifier = Modifier.fillMaxWidth(),
                )

                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("MIDI TX Feedback")
                    StudioCompactSwitch(checked = g.midiTxFeedback, onCheckedChange = { vm.updateGlobal(g.copy(midiTxFeedback = it)) })
                }
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("MIDI Clock Delay Sync")
                    StudioCompactSwitch(checked = g.midiClockSync, onCheckedChange = { vm.updateGlobal(g.copy(midiClockSync = it)) })
                }
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("Auto-Save Preset on Switch")
                    StudioCompactSwitch(checked = g.autoSavePreset, onCheckedChange = { vm.updateGlobal(g.copy(autoSavePreset = it)) })
                }
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("Extra-Fine Knob Step (0.1)")
                    StudioCompactSwitch(checked = g.fineParamStep, onCheckedChange = { vm.updateGlobal(g.copy(fineParamStep = it)) })
                }
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("Re-Amp Dry Monitor")
                    StudioCompactSwitch(checked = g.reampDryMonitor, onCheckedChange = { vm.updateGlobal(g.copy(reampDryMonitor = it)) })
                }
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("Preset Spillover (Trails)")
                    StudioCompactSwitch(checked = g.presetSpillover, onCheckedChange = { vm.updateGlobal(g.copy(presetSpillover = it)) })
                }
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("Include Setlist in Hold FS B")
                    StudioCompactSwitch(checked = g.setlistInCycle, onCheckedChange = { vm.updateGlobal(g.copy(setlistInCycle = it)) })
                }

                Text("Input Gain: ${g.inputLevelDb} dB", style = MaterialTheme.typography.labelMedium)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Button(
                        onClick = { vm.startAutoInputTrimWizard() },
                        enabled = !vm.autoTrimActive,
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                    ) {
                        Text(if (vm.autoTrimActive) "Strum (${vm.autoTrimSecondsLeft}s)..." else "Start 5s Gain Calibration", style = MaterialTheme.typography.labelSmall)
                    }
                    if (vm.autoTrimActive) {
                        OutlinedButton(
                            onClick = { vm.cancelGainCalibration() },
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                        ) {
                            Text("Cancel", style = MaterialTheme.typography.labelSmall)
                        }
                    }
                    if (vm.autoTrimActive || vm.autoTrimMessage.isNotBlank()) {
                        Text(
                            vm.autoTrimMessage,
                            style = MaterialTheme.typography.labelSmall,
                            color = if (vm.autoTrimActive) StudioColors.Amber else StudioColors.Green,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
                if (vm.autoTrimActive) {
                    val liveDb = 20.0 * kotlin.math.log10(vm.autoTrimLiveLinear.coerceAtLeast(1e-5f).toDouble())
                    val barFrac = ((liveDb + 60.0) / 60.0).toFloat().coerceIn(0f, 1f)
                    LinearProgressIndicator(
                        progress = { barFrac },
                        color = if (vm.autoTrimPeakLinear > 0.84f) StudioColors.Red else StudioColors.Green,
                        trackColor = StudioColors.Canvas,
                        modifier = Modifier.fillMaxWidth().height(6.dp),
                    )
                }

                Text("Main Out Mode:", style = MaterialTheme.typography.labelMedium)
                StudioSegmentedControl(
                    options = listOf("Stereo", "Mono Sum", "Left Only"),
                    selectedIndex = g.mainOutMode.coerceIn(0, 2),
                    onSelect = { m -> vm.updateGlobal(g.copy(mainOutMode = m)) },
                )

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

                if (g.extJackMode == 1) {
                    Text("EXP Source:", style = MaterialTheme.typography.labelMedium)
                    StudioSegmentedControl(
                        options = listOf("Built-In", "Ext EXP", "Both"),
                        selectedIndex = g.expSource.coerceIn(0, 2),
                        onSelect = { src -> vm.updateGlobal(g.copy(expSource = src)) },
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Text("EXP2 (External) Target:", style = MaterialTheme.typography.labelMedium)
                    Row(
                        modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        BlockCatalog.EXP_TARGETS.forEachIndexed { idx, lbl ->
                            FilterChip(
                                selected = g.exp2Target == idx,
                                onClick = { vm.updateGlobal(g.copy(exp2Target = idx)) },
                                label = { Text(lbl) },
                            )
                        }
                    }
                }

                Text("EXP1 Auto-Engage: ${if (g.expAutoEngage <= 0) "Off" else "${g.expAutoEngage}%"}")
                Slider(
                    value = g.expAutoEngage.toFloat(),
                    onValueChange = { vm.updateGlobal(g.copy(expAutoEngage = it.roundToInt().coerceIn(0, 95))) },
                    valueRange = 0f..95f,
                )

                Text("EXP1 Toe-Switch Sensitivity (1-A ↔ 1-B): ${if (g.exp1ToeThresh <= 0) "Off" else "${g.exp1ToeThresh}%"}")
                Slider(
                    value = g.exp1ToeThresh.toFloat(),
                    onValueChange = { vm.updateGlobal(g.copy(exp1ToeThresh = it.roundToInt().coerceIn(0, 100))) },
                    valueRange = 0f..100f,
                )

                val cm = vm.ctrlMap
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        if (vm.exp1BActive) "EXP 1-A / 1-B (Active: 1-B)" else "EXP 1-A / 1-B (Active: 1-A)",
                        style = MaterialTheme.typography.labelMedium,
                        color = if (vm.exp1BActive) StudioColors.Amber else StudioColors.Accent,
                    )
                    OutlinedButton(
                        onClick = { vm.applyQuickVolWahExp() },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                        modifier = Modifier.height(26.dp),
                    ) { Text("Quick: VOL <-> WAH", style = MaterialTheme.typography.labelSmall) }
                }
                for ((ei, elbl) in listOf(0 to "EXP 1-A Slot", 1 to "EXP 1-B Slot")) {
                    val ea = cm.exp.getOrElse(ei) { org.opengp150.suite.protocol.ExpAssign() }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("$elbl: #${ea.slot + 1} ${BlockCatalog.SLOT_NAMES.getOrElse(ea.slot) { "BLK" }}", style = MaterialTheme.typography.bodySmall)
                        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            OutlinedButton(
                                onClick = {
                                    val nextExp = cm.exp.toMutableList()
                                    nextExp[ei] = ea.copy(slot = (ea.slot + 11) % 12)
                                    vm.updateCtrlMap(cm.copy(exp = nextExp))
                                },
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                modifier = Modifier.height(26.dp),
                            ) { Text("-", style = MaterialTheme.typography.labelSmall) }
                            OutlinedButton(
                                onClick = {
                                    val nextExp = cm.exp.toMutableList()
                                    nextExp[ei] = ea.copy(slot = (ea.slot + 1) % 12)
                                    vm.updateCtrlMap(cm.copy(exp = nextExp))
                                },
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                modifier = Modifier.height(26.dp),
                            ) { Text("+", style = MaterialTheme.typography.labelSmall) }
                        }
                    }
                }
                Text("EXP 1-B Auto-Action:", style = MaterialTheme.typography.labelMedium)
                StudioSegmentedControl(
                    options = listOf("Toggle 1-B Slot", "Custom Mask", "None"),
                    selectedIndex = cm.exp1BAutoAction.coerceIn(0, 2),
                    onSelect = { idx -> vm.updateCtrlMap(cm.copy(exp1BAutoAction = idx)) },
                    modifier = Modifier.fillMaxWidth(),
                )

                Text("EXP2 Auto-Engage: ${if (g.exp2AutoEngage <= 0) "Off" else "${g.exp2AutoEngage}%"}")
                Slider(
                    value = g.exp2AutoEngage.toFloat(),
                    onValueChange = { vm.updateGlobal(g.copy(exp2AutoEngage = it.roundToInt().coerceIn(0, 95))) },
                    valueRange = 0f..95f,
                )

                Text("EXP1 Position Auto-Engage:", style = MaterialTheme.typography.labelMedium)
                StudioSegmentedControl(
                    options = listOf("Off", "Heel-Off", "Toe-Off"),
                    selectedIndex = g.exp1AutoEngageMode.coerceIn(0, 2),
                    onSelect = { m -> vm.updateGlobal(g.copy(exp1AutoEngageMode = m)) },
                    modifier = Modifier.fillMaxWidth(),
                )
                Text("EXP2 Position Auto-Engage:", style = MaterialTheme.typography.labelMedium)
                StudioSegmentedControl(
                    options = listOf("Off", "Heel-Off", "Toe-Off"),
                    selectedIndex = g.exp2AutoEngageMode.coerceIn(0, 2),
                    onSelect = { m -> vm.updateGlobal(g.copy(exp2AutoEngageMode = m)) },
                    modifier = Modifier.fillMaxWidth(),
                )
                Text("Auto-Engage Deadzone: ${g.expAutoDeadzone}%  |  Disengage: ${g.expDisengageDelay10Ms * 10} ms", style = MaterialTheme.typography.labelSmall, color = StudioColors.Muted)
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

                Text("EXP 1-A / 1-B 4-Target Morph:", style = MaterialTheme.typography.labelMedium, color = StudioColors.Accent)
                for ((isB, label) in listOf(false to "1-A", true to "1-B")) {
                    val list = if (isB) cm.exp1BMorph else cm.exp1AMorph
                    for (ti in 0 until 4) {
                        val t = list.getOrElse(ti) { ExpMorphTarget() }
                        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                StudioCompactSwitch(
                                    checked = t.enabled,
                                    onCheckedChange = { en ->
                                        val nl = list.toMutableList()
                                        nl[ti] = t.copy(enabled = en)
                                        vm.updateCtrlMap(if (isB) cm.copy(exp1BMorph = nl) else cm.copy(exp1AMorph = nl))
                                    },
                                )
                                Text(
                                    "$label T${ti + 1}: #${t.slot + 1} P${t.param} ${t.minTenths / 10}-${t.maxTenths / 10}%",
                                    style = MaterialTheme.typography.labelSmall,
                                    modifier = Modifier.weight(1f),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                val cLbl = when (t.curve) { 1 -> "Log"; 2 -> "Exp"; else -> "Lin" }
                                OutlinedButton(
                                    onClick = {
                                        val nl = list.toMutableList()
                                        nl[ti] = t.copy(curve = (t.curve + 1) % 3)
                                        vm.updateCtrlMap(if (isB) cm.copy(exp1BMorph = nl) else cm.copy(exp1AMorph = nl))
                                    },
                                    contentPadding = PaddingValues(horizontal = 6.dp, vertical = 1.dp),
                                    modifier = Modifier.height(24.dp),
                                ) { Text(cLbl, style = MaterialTheme.typography.labelSmall) }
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
                                    OutlinedButton(onClick = { updateT(t.copy(slot = (t.slot + 11) % 12)) }, contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp), modifier = Modifier.height(22.dp)) { Text("S-", style = MaterialTheme.typography.labelSmall) }
                                    OutlinedButton(onClick = { updateT(t.copy(slot = (t.slot + 1) % 12)) }, contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp), modifier = Modifier.height(22.dp)) { Text("S+", style = MaterialTheme.typography.labelSmall) }
                                    OutlinedButton(onClick = { updateT(t.copy(param = (t.param + 17) % 18)) }, contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp), modifier = Modifier.height(22.dp)) { Text("P-", style = MaterialTheme.typography.labelSmall) }
                                    OutlinedButton(onClick = { updateT(t.copy(param = (t.param + 1) % 18)) }, contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp), modifier = Modifier.height(22.dp)) { Text("P+", style = MaterialTheme.typography.labelSmall) }
                                    OutlinedButton(onClick = { updateT(t.copy(minTenths = (t.minTenths - 50).coerceIn(0, 1000))) }, contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp), modifier = Modifier.height(22.dp)) { Text("Lo-", style = MaterialTheme.typography.labelSmall) }
                                    OutlinedButton(onClick = { updateT(t.copy(minTenths = (t.minTenths + 50).coerceIn(0, 1000))) }, contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp), modifier = Modifier.height(22.dp)) { Text("Lo+", style = MaterialTheme.typography.labelSmall) }
                                    OutlinedButton(onClick = { updateT(t.copy(maxTenths = (t.maxTenths - 50).coerceIn(0, 1000))) }, contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp), modifier = Modifier.height(22.dp)) { Text("Hi-", style = MaterialTheme.typography.labelSmall) }
                                    OutlinedButton(onClick = { updateT(t.copy(maxTenths = (t.maxTenths + 50).coerceIn(0, 1000))) }, contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp), modifier = Modifier.height(22.dp)) { Text("Hi+", style = MaterialTheme.typography.labelSmall) }
                                }
                            }
                        }
                    }
                }

                Text("CPU Power Mode:", style = MaterialTheme.typography.labelMedium)
                Row(
                    modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    listOf("Auto", "Eco 528", "Stock 600", "Boost 720", "Turbo 792", "Extreme 864").forEachIndexed { idx, lbl ->
                        FilterChip(
                            selected = g.cpuMode == idx,
                            onClick = { vm.updateGlobal(g.copy(cpuMode = idx)) },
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
            val dr = vm.drum
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("RHYTHM / DRUM MACHINE (16 GROOVES)", fontWeight = FontWeight.Bold, color = StudioColors.Green)
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("Drum Play")
                    StudioCompactSwitch(checked = dr.enabled, onCheckedChange = { vm.updateDrum(dr.copy(enabled = it)) }, accentColor = StudioColors.Green)
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("Tempo Sync")
                    StudioCompactSwitch(checked = dr.sync, onCheckedChange = { vm.updateDrum(dr.copy(sync = it)) })
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    DrumState.STYLE_NAMES.forEachIndexed { idx, nm ->
                        FilterChip(
                            selected = dr.style == idx,
                            onClick = { vm.updateDrum(dr.copy(style = idx)) },
                            label = { Text(nm, style = MaterialTheme.typography.labelSmall) },
                        )
                    }
                }
                Text("BPM: ${dr.bpm}  |  Volume: ${dr.volume}%  |  Tone: ${g.drumTone}%", style = MaterialTheme.typography.labelSmall, color = StudioColors.Muted)
                Slider(value = dr.bpm.toFloat(), onValueChange = { vm.updateDrum(dr.copy(bpm = it.roundToInt().coerceIn(40, 250))) }, valueRange = 40f..250f)
                Slider(value = dr.volume.toFloat(), onValueChange = { vm.updateDrum(dr.copy(volume = it.roundToInt().coerceIn(0, 100))) }, valueRange = 0f..100f)
                Slider(value = g.drumTone.toFloat(), onValueChange = { vm.updateGlobal(g.copy(drumTone = it.roundToInt().coerceIn(0, 100))) }, valueRange = 0f..100f)
                Text("Drum Output Route:", style = MaterialTheme.typography.labelMedium)
                StudioSegmentedControl(
                    options = listOf("Main + Phones", "Phones Only"),
                    selectedIndex = if (g.drumPhonesOnly) 1 else 0,
                    onSelect = { idx -> vm.updateGlobal(g.copy(drumPhonesOnly = idx == 1)) },
                    modifier = Modifier.fillMaxWidth(),
                )
                Text("Looper Sync:", style = MaterialTheme.typography.labelMedium)
                StudioSegmentedControl(
                    options = listOf("Free", "Bar-Quantized"),
                    selectedIndex = if (g.looperBarSync) 1 else 0,
                    onSelect = { idx -> vm.updateGlobal(g.copy(looperBarSync = idx == 1)) },
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }

        Spacer(Modifier.height(10.dp))
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            val sl = vm.activeSetlist
            var newSongName by remember { mutableStateOf("") }
            var newSongPreset by remember { mutableIntStateOf(1) }
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("SETLIST & SONG MODE", fontWeight = FontWeight.Bold, color = StudioColors.Accent)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    for (i in 0 until 8) {
                        FilterChip(
                            selected = vm.activeSetlistIdx == i,
                            onClick = { vm.loadSetlist(i) },
                            label = { Text("S${i + 1}", style = MaterialTheme.typography.labelSmall) },
                        )
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(onClick = { vm.loadSetlist(vm.activeSetlistIdx) }) { Text("Load") }
                    Button(onClick = { vm.saveActiveSetlist() }) { Text("Save to Pedal") }
                }
                if (vm.setlistStatus.isNotBlank()) {
                    Text(vm.setlistStatus, style = MaterialTheme.typography.labelSmall, color = StudioColors.Muted)
                }
                for (si in 0 until sl.songCount.coerceIn(0, 32)) {
                    val song = sl.songs[si]
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("${si + 1}. ${song.name.ifBlank { "Song ${si + 1}" }} (P%03d S${song.defaultScene + 1})".format(song.presetIdx), style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        OutlinedButton(onClick = { vm.jumpSetlistSong(si) }, contentPadding = PaddingValues(horizontal = 6.dp, vertical = 1.dp), modifier = Modifier.height(24.dp)) { Text("Jump", style = MaterialTheme.typography.labelSmall) }
                        OutlinedButton(onClick = {
                            val nextSongs = sl.songs.toMutableList()
                            for (k in si until sl.songCount - 1) nextSongs[k] = nextSongs[k + 1]
                            vm.activeSetlist = sl.copy(songCount = (sl.songCount - 1).coerceAtLeast(0), songs = nextSongs)
                        }, contentPadding = PaddingValues(horizontal = 6.dp, vertical = 1.dp), modifier = Modifier.height(24.dp)) { Text("Del", style = MaterialTheme.typography.labelSmall) }
                    }
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(value = newSongName, onValueChange = { newSongName = it.take(16) }, label = { Text("Song") }, singleLine = true, modifier = Modifier.weight(1f))
                    OutlinedButton(onClick = { newSongPreset = ((newSongPreset - 2 + 99) % 99) + 1 }, contentPadding = PaddingValues(horizontal = 4.dp), modifier = Modifier.height(28.dp)) { Text("P-", style = MaterialTheme.typography.labelSmall) }
                    Text("P%02d".format(newSongPreset), style = MaterialTheme.typography.labelSmall)
                    OutlinedButton(onClick = { newSongPreset = (newSongPreset % 99) + 1 }, contentPadding = PaddingValues(horizontal = 4.dp), modifier = Modifier.height(28.dp)) { Text("P+", style = MaterialTheme.typography.labelSmall) }
                    Button(onClick = {
                        if (sl.songCount < 32) {
                            val nextSongs = sl.songs.toMutableList()
                            nextSongs[sl.songCount] = org.opengp150.suite.protocol.SongEntry(
                                name = newSongName.trim().ifEmpty { "Song ${sl.songCount + 1}" },
                                presetIdx = newSongPreset,
                                defaultScene = 0,
                                bpmTenths = 0,
                            )
                            vm.activeSetlist = sl.copy(songCount = sl.songCount + 1, songs = nextSongs)
                            newSongName = ""
                        }
                    }, contentPadding = PaddingValues(horizontal = 8.dp), modifier = Modifier.height(28.dp)) { Text("+Add", style = MaterialTheme.typography.labelSmall) }
                }
            }
        }

        Spacer(Modifier.height(10.dp))
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            var pendingResetScope by remember { mutableStateOf<Int?>(null) }
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("FACTORY RESET", fontWeight = FontWeight.Bold, color = StudioColors.Red)
                Text(
                    "Reset globals, presets/scenes/MIDI/setlists, or perform a complete wipe of OpenGP150 data.",
                    style = MaterialTheme.typography.labelSmall,
                    color = StudioColors.Muted,
                )
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedButton(onClick = { pendingResetScope = 0 }) { Text("Reset Global") }
                    OutlinedButton(onClick = { pendingResetScope = 1 }) { Text("Reset Patches") }
                    Button(
                        onClick = { pendingResetScope = 2 },
                        colors = ButtonDefaults.buttonColors(containerColor = StudioColors.Red),
                    ) { Text("Full Factory Reset", color = StudioColors.Text) }
                }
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
                    title = { Text(title) },
                    text = { Text(body) },
                    confirmButton = {
                        Button(
                            onClick = {
                                pendingResetScope = null
                                vm.factoryReset(scope)
                            },
                            colors = if (scope == 2) ButtonDefaults.buttonColors(containerColor = StudioColors.Red) else ButtonDefaults.buttonColors(),
                        ) { Text("Confirm Reset") }
                    },
                    dismissButton = {
                        OutlinedButton(onClick = { pendingResetScope = null }) { Text("Cancel") }
                    },
                )
            }
        }

        Spacer(Modifier.height(10.dp))
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            val clipboard = LocalClipboardManager.current
            var shareText by remember { mutableStateOf("") }
            var shareStatus by remember { mutableStateOf("") }
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("PRESET SHARE (OGP1:)", fontWeight = FontWeight.Bold, color = StudioColors.Accent)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(onClick = {
                        val code = vm.exportOgpShareCode()
                        clipboard.setText(AnnotatedString(code))
                        shareText = code
                        shareStatus = "Copied OGP1 code (${code.length} chars) to clipboard."
                    }) { Text("Copy OGP1") }
                    Button(onClick = {
                        val (_, msg) = vm.importOgpShareCode(shareText)
                        shareStatus = msg
                    }) { Text("Import OGP1") }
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
                        color = if (shareStatus.contains("Missing") || shareStatus.contains("Invalid")) StudioColors.Amber else StudioColors.Green,
                    )
                }
            }
        }

        Spacer(Modifier.height(10.dp))
        Card(
            colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
            border = BorderStroke(1.dp, StudioColors.Border),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("SUITE THEME", fontWeight = FontWeight.Bold, color = StudioColors.Accent)
                StudioSegmentedControl(
                    options = listOf("Graphite", "Amber", "OLED", "Slate"),
                    selectedIndex = SuiteTheme.entries.indexOf(vm.selectedTheme).coerceAtLeast(0),
                    onSelect = { idx -> vm.setSuiteTheme(SuiteTheme.entries[idx]) },
                    modifier = Modifier.fillMaxWidth(),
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
                Text("ENGINE TELEMETRY & IR SETTINGS", fontWeight = FontWeight.Bold, color = StudioColors.Teal)
                Text("IR Length (persists across presets):", style = MaterialTheme.typography.labelMedium)
                val irIdx = when (vm.irTaps) {
                    512 -> 0
                    2048 -> 2
                    else -> 1
                }
                StudioSegmentedControl(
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
                    accentColor = StudioColors.Teal,
                    modifier = Modifier.fillMaxWidth(),
                )
                val is44k = vm.irSampleRate < 46_000
                Text("IR Precision:", style = MaterialTheme.typography.labelMedium)
                StudioSegmentedControl(
                    options = listOf("48.0 kHz", "44.1 kHz"),
                    selectedIndex = if (is44k) 1 else 0,
                    onSelect = { idx -> vm.setCabIrPrecision44k(idx == 1) },
                    accentColor = StudioColors.Teal,
                    modifier = Modifier.fillMaxWidth(),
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
                Text("BT MIDI CONTROLLER BRIDGE", fontWeight = FontWeight.Bold, color = StudioColors.Accent)
                Text(
                    vm.btBridgeConnectedName?.let { "Bridged: $it (${vm.btBridgeRxCount} fwd)" }
                        ?: "Pair wireless BLE MIDI foot controller -> GP-150",
                    style = MaterialTheme.typography.bodySmall,
                    color = if (vm.btBridgeConnectedName != null) StudioColors.Green else StudioColors.Muted,
                )
                if (vm.btBridgeConnectedName != null) {
                    OutlinedButton(onClick = { vm.disconnectBtMidiController() }) { Text("Disconnect") }
                } else {
                    OutlinedButton(
                        onClick = { vm.scanBtMidiControllers(context) },
                        enabled = !vm.btBridgeScanning,
                    ) { Text(if (vm.btBridgeScanning) "Scanning..." else "Scan BT Pedal") }
                }
                if (vm.btBridgeDevices.isNotEmpty() && vm.btBridgeConnectedName == null) {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        for (dev in vm.btBridgeDevices.take(4)) {
                            OutlinedButton(onClick = { vm.connectBtMidiController(context, dev) }) {
                                Text("${dev.name} (${dev.rssi}dBm)", style = MaterialTheme.typography.labelSmall)
                            }
                        }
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

@Composable
private fun GlobalEqSubmenu(vm: MainViewModel, onBack: () -> Unit) {
    val g = vm.global
    val bands = g.eqBands.ifEmpty { GlobalEqBand.defaults() }
    var eqTab by remember { mutableIntStateOf(0) }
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
            OutlinedButton(
                onClick = onBack,
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                modifier = Modifier.height(32.dp),
            ) { Text("< Back", style = MaterialTheme.typography.labelSmall, maxLines = 1, softWrap = false) }
            Text(
                "GLOBAL EQ",
                fontWeight = FontWeight.Bold,
                color = StudioColors.Teal,
                maxLines = 1,
            )
            StudioCompactSwitch(
                checked = g.eqEnabled,
                onCheckedChange = { vm.updateGlobal(g.copy(eqEnabled = it)) },
                accentColor = StudioColors.Teal,
            )
        }
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            StudioSegmentedControl(
                options = listOf("Pre", "Post"),
                selectedIndex = if (g.eqPost) 1 else 0,
                onSelect = { idx -> vm.updateGlobal(g.copy(eqPost = idx == 1)) },
                accentColor = StudioColors.Teal,
                modifier = Modifier.weight(1f),
            )
            OutlinedButton(
                onClick = {
                    vm.updateGlobal(g.copy(eqLowCutHz = 0, eqHighCutHz = 0, eqBandTypes = 0, eqBands = GlobalEqBand.defaults()))
                },
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                modifier = Modifier.height(32.dp),
            ) { Text("Flat", style = MaterialTheme.typography.labelSmall, maxLines = 1, softWrap = false) }
        }
        StudioEqVisualizer(
            eqSettings = g,
            enabled = g.eqEnabled,
            accentColor = StudioColors.Teal,
            bandLabels = listOf("B1", "B2", "B3", "B4"),
            onBandDrag = { bi, hz, db, _ ->
                val b = bands.getOrNull(bi) ?: return@StudioEqVisualizer
                val next = bands.toMutableList()
                next[bi] = b.copy(
                    freqHz = hz.roundToInt().coerceIn(20, 20000),
                    gainDb10 = (db * 10f).roundToInt().coerceIn(-120, 120),
                )
                eqTab = bi
                vm.updateGlobal(g.copy(eqBands = next))
            },
        )
        StudioSegmentedControl(
            options = listOf("B1", "B2", "B3", "B4", "Cuts"),
            selectedIndex = eqTab,
            onSelect = { eqTab = it },
            accentColor = StudioColors.Amber,
            modifier = Modifier.fillMaxWidth(),
        )
        if (eqTab == 4) {
            Card(
                colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                border = BorderStroke(1.dp, StudioColors.Border),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(12.dp)) {
                    Text("Low Cut: ${if (g.eqLowCutHz == 0) "Off" else "${g.eqLowCutHz} Hz"}", fontWeight = FontWeight.SemiBold)
                    Slider(
                        value = g.eqLowCutHz.toFloat(),
                        onValueChange = { v ->
                            val hz = if (v < 20f) 0 else v.roundToInt().coerceIn(20, 500)
                            vm.updateGlobal(g.copy(eqLowCutHz = hz))
                        },
                        valueRange = 0f..500f,
                    )
                    Text("High Cut: ${if (g.eqHighCutHz == 0) "Off" else "${g.eqHighCutHz} Hz"}", fontWeight = FontWeight.SemiBold)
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
        } else {
            val idx = eqTab.coerceIn(0, bands.lastIndex)
            val b = bands[idx]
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
                        Text(
                            "Band ${idx + 1}: ${b.freqHz} Hz · ${"%.1f".format(b.gainDb10 * 0.1f)} dB · Q ${"%.1f".format(b.qX10 * 0.1f)}",
                            fontWeight = FontWeight.Bold,
                            modifier = Modifier.weight(1f),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (idx == 0 || idx == 3) {
                            val bit = if (idx == 0) 1 else 2
                            val isPk = (g.eqBandTypes and bit) != 0
                            StudioSegmentedControl(
                                options = listOf(if (idx == 0) "LowShelf" else "HiShelf", "Peak"),
                                selectedIndex = if (isPk) 1 else 0,
                                onSelect = { sel ->
                                    val wantPk = sel == 1
                                    val nextTypes = if (wantPk) (g.eqBandTypes or bit) else (g.eqBandTypes and bit.inv())
                                    vm.updateGlobal(g.copy(eqBandTypes = nextTypes))
                                },
                                accentColor = StudioColors.Teal,
                                modifier = Modifier.width(142.dp),
                            )
                        }
                    }
                    Text("Freq: ${b.freqHz} Hz", style = MaterialTheme.typography.labelMedium, color = StudioColors.Muted)
                    Slider(
                        value = b.freqHz.toFloat(),
                        onValueChange = { nv ->
                            val next = bands.toMutableList()
                            next[idx] = b.copy(freqHz = nv.roundToInt().coerceIn(20, 20000))
                            vm.updateGlobal(g.copy(eqBands = next))
                        },
                        valueRange = 20f..20000f,
                    )
                    Text("Gain: ${"%.1f".format(b.gainDb10 * 0.1f)} dB", style = MaterialTheme.typography.labelMedium, color = StudioColors.Muted)
                    Slider(
                        value = b.gainDb10 * 0.1f,
                        onValueChange = { nv ->
                            val next = bands.toMutableList()
                            next[idx] = b.copy(gainDb10 = (nv * 10f).roundToInt().coerceIn(-120, 120))
                            vm.updateGlobal(g.copy(eqBands = next))
                        },
                        valueRange = -12f..12f,
                    )
                    Text("Q: ${"%.1f".format(b.qX10 * 0.1f)}", style = MaterialTheme.typography.labelMedium, color = StudioColors.Muted)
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
