// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Bluetooth
import androidx.compose.material.icons.filled.BluetoothConnected
import androidx.compose.material.icons.filled.Build
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.GraphicEq
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import org.opengp150.suite.transport.TransportKind
import org.opengp150.suite.ui.MidiMapperScreen
import org.opengp150.suite.ui.OpenGp150Theme
import org.opengp150.suite.ui.RigScreen
import org.opengp150.suite.ui.SettingsTunerScreen
import org.opengp150.suite.ui.StompDeckScreen
import org.opengp150.suite.ui.StudioColors
import org.opengp150.suite.ui.VaultScreen

class MainActivity : ComponentActivity() {
    private val vm: MainViewModel by viewModels()

    private fun requiredBlePermissions(): Array<String> =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            arrayOf(
                Manifest.permission.BLUETOOTH_SCAN,
                Manifest.permission.BLUETOOTH_CONNECT,
            )
        } else {
            arrayOf(Manifest.permission.ACCESS_FINE_LOCATION)
        }

    private fun hasBlePermissions(): Boolean =
        requiredBlePermissions().all {
            ContextCompat.checkSelfPermission(this, it) == PackageManager.PERMISSION_GRANTED
        }

    @OptIn(ExperimentalMaterial3Api::class)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        vm.tryConnectUsb(this)
        setContent {
            val baseDensity = LocalDensity.current
            val boundedDensity = Density(
                density = baseDensity.density,
                fontScale = baseDensity.fontScale.coerceIn(0.85f, 1.25f),
            )
            CompositionLocalProvider(LocalDensity provides boundedDensity) {
            OpenGp150Theme {
                var tab by rememberSaveable { mutableIntStateOf(0) }
                val blePermLauncher = rememberLauncherForActivityResult(
                    ActivityResultContracts.RequestMultiplePermissions(),
                ) { grants ->
                    if (grants.values.all { it }) {
                        vm.openBleScanner(this)
                    } else {
                        vm.showBleDialog = true
                    }
                }
                val requestBleConnect: () -> Unit = {
                    if (hasBlePermissions()) {
                        vm.openBleScanner(this)
                    } else {
                        blePermLauncher.launch(requiredBlePermissions())
                    }
                }

                val tabs = listOf(
                    "Rig" to Icons.Default.GraphicEq,
                    "Stomps" to Icons.Default.Build,
                    "MIDI" to Icons.Default.Tune,
                    "Vault" to Icons.Default.FolderOpen,
                    "Setup" to Icons.Default.Settings,
                )
                Scaffold(
                    topBar = {
                        TopAppBar(
                            modifier = Modifier.statusBarsPadding().displayCutoutPadding(),
                            colors = TopAppBarDefaults.topAppBarColors(
                                containerColor = StudioColors.SurfaceDark,
                            ),
                            title = {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Canvas(modifier = Modifier.size(width = 22.dp, height = 16.dp)) {
                                        val pts = listOf(
                                            230f to 512f, 352f to 512f, 424f to 316f,
                                            516f to 708f, 606f to 432f, 664f to 512f, 794f to 512f,
                                        )
                                        val path = Path().apply {
                                            pts.forEachIndexed { idx, (nx, ny) ->
                                                val x = size.width * ((nx - 210f) / 604f)
                                                val y = size.height * ((ny - 260f) / 504f)
                                                if (idx == 0) moveTo(x, y) else lineTo(x, y)
                                            }
                                        }
                                        drawPath(
                                            path = path,
                                            color = Color(0xFFF2541B),
                                            style = Stroke(
                                                width = 2.2.dp.toPx(),
                                                cap = StrokeCap.Round,
                                                join = StrokeJoin.Round,
                                            ),
                                        )
                                    }
                                    Column {
                                        Text(
                                            "OpenGP150 Suite",
                                            style = MaterialTheme.typography.titleMedium,
                                            fontWeight = FontWeight.Bold,
                                            color = StudioColors.Text,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        Text(
                                            vm.connectionKind.label,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = when (vm.connectionKind) {
                                                TransportKind.BLE_MIDI -> StudioColors.Accent
                                                TransportKind.USB_OTG -> StudioColors.Green
                                                TransportKind.DEMO -> StudioColors.Muted
                                            },
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                }
                            },
                            actions = {
                                val isBle = vm.connectionKind == TransportKind.BLE_MIDI
                                OutlinedButton(
                                    onClick = requestBleConnect,
                                    border = BorderStroke(
                                        1.dp,
                                        if (isBle) StudioColors.Green else StudioColors.Accent,
                                    ),
                                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                                    modifier = Modifier.padding(end = 8.dp),
                                ) {
                                    Icon(
                                        if (isBle) Icons.Default.BluetoothConnected else Icons.Default.Bluetooth,
                                        contentDescription = "Connect Bluetooth LE",
                                        tint = if (isBle) StudioColors.Green else StudioColors.Accent,
                                        modifier = Modifier.size(16.dp),
                                    )
                                    Spacer(Modifier.width(4.dp))
                                    Text(
                                        "BLE",
                                        color = if (isBle) StudioColors.Green else StudioColors.Accent,
                                        fontWeight = FontWeight.Bold,
                                        style = MaterialTheme.typography.labelMedium,
                                    )
                                    if (isBle) {
                                        Spacer(Modifier.width(5.dp))
                                        Box(
                                            Modifier
                                                .size(7.dp)
                                                .clip(CircleShape)
                                                .background(StudioColors.Green)
                                        )
                                    }
                                }
                            },
                        )
                    },
                    bottomBar = {
                        NavigationBar(modifier = Modifier.navigationBarsPadding().displayCutoutPadding()) {
                            tabs.forEachIndexed { idx, (label, icon) ->
                                NavigationBarItem(
                                    selected = tab == idx,
                                    onClick = {
                                        tab = idx
                                        vm.activeTab = idx
                                    },
                                    icon = { Icon(icon, contentDescription = label) },
                                    label = { Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                )
                            }
                        }
                    },
                ) { padding ->
                    Box(
                        modifier = Modifier
                            .fillMaxSize()
                            .padding(padding)
                            .displayCutoutPadding()
                            .imePadding(),
                    ) {
                        Column(Modifier.fillMaxSize()) {
                            when (tab) {
                                0 -> RigScreen(vm)
                                1 -> StompDeckScreen(vm)
                                2 -> MidiMapperScreen(vm)
                                3 -> VaultScreen(vm)
                                else -> SettingsTunerScreen(vm, onConnectBle = requestBleConnect)
                            }
                        }
                    }

                    if (vm.showBleDialog) {
                        BleConnectDialog(
                            vm = vm,
                            hasPerm = hasBlePermissions(),
                            onRequestPerm = { blePermLauncher.launch(requiredBlePermissions()) },
                            onRescan = { vm.startBleScan(this) },
                            onSelectDevice = { dev ->
                                vm.connectBleDevice(this, dev.device, dev.name)
                            },
                            onDismiss = { vm.showBleDialog = false },
                        )
                    }
                }
            }
            }
        }
    }
}

@Composable
private fun BleConnectDialog(
    vm: MainViewModel,
    hasPerm: Boolean,
    onRequestPerm: () -> Unit,
    onRescan: () -> Unit,
    onSelectDevice: (org.opengp150.suite.transport.DiscoveredBleDevice) -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = StudioColors.SurfaceDark,
        title = {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Icon(Icons.Default.Bluetooth, contentDescription = null, tint = StudioColors.Accent)
                Text("Connect GP-150 via BLE", fontWeight = FontWeight.Bold)
            }
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Enable Bluetooth on the GP-150 pedal (Setup -> Bluetooth ON), then select 'GP-150 BLE'.",
                    style = MaterialTheme.typography.bodySmall,
                    color = StudioColors.Muted,
                )
                if (!hasPerm) {
                    Button(
                        onClick = onRequestPerm,
                        colors = ButtonDefaults.buttonColors(containerColor = StudioColors.Accent),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text("Grant Bluetooth Permission")
                    }
                } else {
                    if (vm.isBleScanning || vm.isBleConnecting) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                            Text(
                                if (vm.isBleConnecting) "Connecting GATT & opening SysEx session..."
                                else "Scanning Bluetooth LE MIDI peripherals...",
                                style = MaterialTheme.typography.bodySmall,
                                color = StudioColors.Accent,
                            )
                        }
                    }
                    vm.bleError?.let { err ->
                        Text(err, style = MaterialTheme.typography.bodySmall, color = StudioColors.Red)
                    }
                    if (vm.discoveredBleDevices.isEmpty() && !vm.isBleScanning) {
                        Text(
                            "No BLE MIDI devices found yet. Tap Rescan with pedal Bluetooth ON.",
                            style = MaterialTheme.typography.bodySmall,
                            color = StudioColors.Amber,
                        )
                    } else {
                        LazyColumn(
                            modifier = Modifier.fillMaxWidth().height(200.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            items(vm.discoveredBleDevices, key = { it.address }) { dev ->
                                Card(
                                    colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
                                    border = BorderStroke(
                                        1.dp,
                                        if (dev.isGp150) StudioColors.Accent else StudioColors.Border,
                                    ),
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clickable(enabled = !vm.isBleConnecting) { onSelectDevice(dev) },
                                ) {
                                    Row(
                                        modifier = Modifier.padding(10.dp).fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Column(Modifier.weight(1f)) {
                                            Text(
                                                dev.name,
                                                fontWeight = FontWeight.SemiBold,
                                                color = if (dev.isGp150) StudioColors.Accent else StudioColors.Text,
                                            )
                                            Text(
                                                "${dev.address}  ${if (dev.rssi != 0) "(${dev.rssi} dBm)" else "(Paired)"}",
                                                style = MaterialTheme.typography.labelSmall,
                                                color = StudioColors.Muted,
                                            )
                                        }
                                        if (dev.isGp150) {
                                            Surface(
                                                color = StudioColors.Green.copy(alpha = 0.2f),
                                                shape = MaterialTheme.shapes.small,
                                            ) {
                                                Text(
                                                    "GP-150",
                                                    color = StudioColors.Green,
                                                    style = MaterialTheme.typography.labelSmall,
                                                    fontWeight = FontWeight.Bold,
                                                    modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp),
                                                )
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            if (hasPerm) {
                OutlinedButton(
                    onClick = onRescan,
                    enabled = !vm.isBleScanning && !vm.isBleConnecting,
                ) {
                    Text(if (vm.isBleScanning) "Scanning..." else "Rescan")
                }
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Close")
            }
        },
    )
}
