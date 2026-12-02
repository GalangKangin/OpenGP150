// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import org.opengp150.suite.MainViewModel
import org.opengp150.suite.protocol.BlockCatalog
import org.opengp150.suite.protocol.MidiCcParamMap
import org.opengp150.suite.protocol.MidiLearnState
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
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "MIDI LEARN ARMED: Stomp #${lrn.slot + 1} — Press CC/Note switch",
                        color = StudioColors.Amber,
                        fontWeight = FontWeight.Bold,
                    )
                    OutlinedButton(onClick = { vm.cancelLearn() }) { Text("Cancel") }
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
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "MIDI LEARN ARMED: Map #${lrn.mapIdx + 1} — Move MIDI knob!",
                        color = StudioColors.Amber,
                        fontWeight = FontWeight.Bold,
                    )
                    OutlinedButton(onClick = { vm.cancelLearn() }) { Text("Cancel") }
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
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val tag = if (lrn.isNote) "Note" else "CC"
                    Text(
                        "Captured Ch ${lrn.ch} $tag #${lrn.num}",
                        color = StudioColors.Green,
                        fontWeight = FontWeight.Bold,
                    )
                    OutlinedButton(onClick = { vm.cancelLearn() }) { Text("OK") }
                }
            }
        }
    }
}

@Composable
fun RigScreen(vm: MainViewModel) {
    val preset = vm.preset
    val mod = preset.modules.getOrNull(vm.selectedBlock)
    Column(
        modifier = Modifier.fillMaxSize().padding(12.dp).verticalScroll(rememberScrollState()),
    ) {
        LearnBanner(vm)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "P%03d  %s".format(preset.slot, preset.name),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.Bold,
                color = StudioColors.Amber,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                OutlinedButton(onClick = { vm.switchPresetSlot((preset.slot - 1).coerceAtLeast(1)) }) {
                    Text("Prev")
                }
                OutlinedButton(onClick = { vm.switchPresetSlot((preset.slot + 1).coerceAtMost(99)) }) {
                    Text("Next")
                }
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
                    val isEmpty = m == null || m.effectId == 0xFFFFFFFFL
                    val on = !isEmpty && m!!.enabled
                    val colTint = BlockCatalog.slotColor(slot)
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
                        )
                    }
                }
            }
            Spacer(Modifier.height(6.dp))
        }

        Spacer(Modifier.height(8.dp))
        if (mod != null) {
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
                        Column {
                            Text(
                                BlockCatalog.SLOT_NAMES[mod.slot],
                                style = MaterialTheme.typography.labelSmall,
                                color = BlockCatalog.slotColor(mod.slot),
                            )
                            Text(
                                BlockCatalog.effectTitle(mod.slot, mod.effectId),
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.Bold,
                            )
                        }
                        Switch(
                            checked = mod.enabled,
                            onCheckedChange = { vm.toggleBlockPower(mod.slot) },
                        )
                    }
                    Spacer(Modifier.height(8.dp))
                    if (mod.effectId != 0xFFFFFFFFL) {
                        val paramOrder = when (mod.slot) {
                            6 -> listOf(3, 6, 7, 8, 9, 10, 11, 12, 0, 1, 2, 4, 5)
                            else -> (0 until 6).toList()
                        }
                        for (pIdx in paramOrder) {
                            val valNow = mod.params.getOrElse(pIdx) { 0f }.coerceIn(0f, 20000f)
                            val maxRange = when {
                                mod.slot == 6 && pIdx == 1 -> 2000f
                                mod.slot == 6 && pIdx == 2 -> 20000f
                                mod.slot == 6 && pIdx == 3 -> 10f
                                mod.slot == 6 && pIdx == 4 -> 1f
                                mod.slot == 6 && pIdx == 5 -> 20f
                                mod.slot == 6 && pIdx == 6 -> 7f
                                mod.slot == 6 && pIdx == 7 -> 5f
                                mod.slot == 6 && pIdx == 12 -> 2f
                                else -> 100f
                            }
                            val bound = vm.ccMaps.firstOrNull { it.enabled && it.blockSlot == mod.slot && it.paramIdx == pIdx }
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    BlockCatalog.paramLabel(mod.slot, pIdx),
                                    modifier = Modifier.width(84.dp),
                                    style = MaterialTheme.typography.bodySmall,
                                )
                                Slider(
                                    value = if (maxRange == 100f && valNow <= 1.5f) valNow * 100f else valNow.coerceIn(0f, maxRange),
                                    onValueChange = { nv ->
                                        val norm = if (maxRange == 100f && valNow <= 1.5f) nv / 100f else nv
                                        vm.updateBlockParam(mod.slot, pIdx, norm)
                                    },
                                    valueRange = 0f..maxRange,
                                    modifier = Modifier.weight(1f),
                                )
                                Spacer(Modifier.width(6.dp))
                                OutlinedButton(onClick = { vm.armLearnParam(mod.slot, pIdx) }) {
                                    Text(if (bound != null) "CC#${bound.ccNum}" else "Learn")
                                }
                            }
                        }
                    } else {
                        Text("Slot is empty in this preset.", color = StudioColors.Muted)
                    }
                }
            }
        }
    }
}

@Composable
fun StompDeckScreen(vm: MainViewModel) {
    val stomps = vm.stomps
    val activeMask = vm.midiDiag.stompActiveMask
    Column(modifier = Modifier.fillMaxSize().padding(12.dp).verticalScroll(rememberScrollState())) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(
                    selected = vm.global.footswitchMode == 0,
                    onClick = { vm.setFootswitchMode(0) },
                    label = { Text("Patch Mode") },
                )
                FilterChip(
                    selected = vm.global.footswitchMode == 1,
                    onClick = { vm.setFootswitchMode(1) },
                    label = { Text("Stomp Mode") },
                )
            }
            Text(
                if (vm.midiDiag.clockLocked) "CLK ${vm.midiDiag.clockBpm} BPM" else "CLK Idle",
                color = if (vm.midiDiag.clockLocked) StudioColors.Green else StudioColors.Muted,
                style = MaterialTheme.typography.labelMedium,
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
                    Text("NAM #${slot + 1}: $name")
                    OutlinedButton(onClick = {
                        pendingIsNam = 1; pendingSlot = slot
                        picker.launch(arrayOf("*/*"))
                    }) { Text("Load .nam") }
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
                    Text("CAB #${slot + 1}: $name")
                    OutlinedButton(onClick = {
                        pendingIsNam = 0; pendingSlot = slot
                        picker.launch(arrayOf("audio/*", "*/*"))
                    }) { Text("Load .wav") }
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
                        Text("Connect BLE", maxLines = 1, fontWeight = FontWeight.Bold)
                    }
                    OutlinedButton(
                        onClick = { vm.tryConnectUsb(context) },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                        modifier = Modifier.weight(1f),
                    ) {
                        Text("USB-C OTG", maxLines = 1)
                    }
                    OutlinedButton(
                        onClick = { vm.switchToDemo() },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                        modifier = Modifier.weight(0.75f),
                    ) {
                        Text("Demo", maxLines = 1)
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

                Text("Master Output: ${g.outputVol}%")
                Slider(
                    value = g.outputVol.toFloat(),
                    onValueChange = { vm.updateGlobal(g.copy(outputVol = it.toInt())) },
                    valueRange = 0f..100f,
                )
            }
        }
    }
}
