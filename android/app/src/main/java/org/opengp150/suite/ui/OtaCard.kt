// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.opengp150.suite.BuildConfig
import org.opengp150.suite.FlashTransportMode
import org.opengp150.suite.MainViewModel
import org.opengp150.suite.protocol.OtaCheckState
import org.opengp150.suite.protocol.OtaUpdater
import org.opengp150.suite.protocol.UsbFirmwareUpdater
import org.opengp150.suite.transport.TransportKind

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun OtaCard(vm: MainViewModel) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var downloadProgress by remember { mutableStateOf<Float?>(null) }
    var downloadMessage by remember { mutableStateOf("") }
    var verifyErrorDialog by remember { mutableStateOf<String?>(null) }
    var pendingFlashConfirm by remember { mutableStateOf<Triple<ByteArray, String?, String>?>(null) }

    fun stageAndConfirmFlash(binBytes: ByteArray, expectedVersion: String?, sourceLabel: String) {
        val verified = UsbFirmwareUpdater.verifyFirmwarePackage(binBytes)
        verified.onSuccess { pkg ->
            val transportLabel = if (vm.flashTransportMode == FlashTransportMode.USB_OTG) {
                if (vm.isBootloaderConnected) "USB-C OTG Bootloader" else "USB-C OTG (Fast)"
            } else {
                "BLE OTA"
            }
            val summary = "$sourceLabel\nTarget: ${pkg.deviceName} ${pkg.version} (${pkg.appRegion.size / 1024} KiB app, ${pkg.regions.size} region(s))\nMethod: $transportLabel"
            pendingFlashConfirm = Triple(binBytes, expectedVersion, summary)
        }.onFailure { err ->
            verifyErrorDialog = err.message ?: "Firmware safety verification failed."
        }
    }

    val localBinPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            scope.launch {
                val bytes = withContext(Dispatchers.IO) {
                    context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                }
                if (bytes != null) {
                    stageAndConfirmFlash(bytes, expectedVersion = null, sourceLabel = "Local .bin (${bytes.size / 1024} KiB)")
                } else {
                    verifyErrorDialog = "Could not read selected .bin file."
                }
            }
        }
    }

    verifyErrorDialog?.let { errMsg ->
        AlertDialog(
            onDismissRequest = { verifyErrorDialog = null },
            title = { Text("Firmware Verification Failed", color = StudioColors.Red, fontWeight = FontWeight.Bold) },
            text = { Text(errMsg, color = StudioColors.Text) },
            confirmButton = {
                TextButton(onClick = { verifyErrorDialog = null }) { Text("Dismiss") }
            },
        )
    }

    pendingFlashConfirm?.let { (binBytes, expVer, summary) ->
        AlertDialog(
            onDismissRequest = { pendingFlashConfirm = null },
            title = { Text("Confirm Firmware Flash", color = StudioColors.Amber, fontWeight = FontWeight.Bold) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(summary, color = StudioColors.Text)
                    Text(
                        "Do NOT unplug USB-C or power off GP-150 while erasing or writing flash. Screen stays awake automatically.",
                        style = MaterialTheme.typography.bodySmall,
                        color = StudioColors.Amber,
                    )
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        pendingFlashConfirm = null
                        vm.startOtaFlash(context, binBytes, expectedVersion = expVer)
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = StudioColors.Accent, contentColor = StudioColors.Canvas),
                ) { Text("Flash Now", fontWeight = FontWeight.Bold) }
            },
            dismissButton = {
                OutlinedButton(onClick = { pendingFlashConfirm = null }) { Text("Cancel") }
            },
        )
    }

    val connectedFw = when {
        vm.connectionKind == TransportKind.DEMO -> null
        vm.isBootloaderConnected -> "Bootloader"
        else -> vm.installedFwVersion
    }
    val latestRel = vm.latestOtaRelease
    val checkErr = vm.otaCheckError
    val otaState: OtaCheckState = when {
        connectedFw == null -> OtaCheckState.Disconnected
        vm.otaChecking -> OtaCheckState.Checking(connectedFw)
        checkErr != null -> OtaCheckState.CheckError(connectedFw, checkErr)
        vm.isBootloaderConnected && latestRel != null -> OtaCheckState.UpdateAvailable(connectedFw, latestRel)
        latestRel != null -> OtaUpdater.evaluateOtaCheckWithIdentity(
            connectedFw,
            vm.installedFwBuildId,
            vm.installedFwGitHash,
            Result.success(latestRel),
        )
        else -> OtaCheckState.Idle(connectedFw)
    }

    val busy = vm.otaChecking || downloadProgress != null || vm.otaFlashing
    val suiteVersion = BuildConfig.VERSION_NAME
    val suiteBuildId = BuildConfig.SUITE_BUILD_ID
    val suiteUpdateRel = latestRel?.takeIf {
        OtaUpdater.isSuiteUpdateAvailable(suiteVersion, suiteBuildId, BuildConfig.SUITE_GIT_HASH, it)
    }
    val usbConnected = vm.connectionKind == TransportKind.USB_OTG

    Card(
        colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
        border = BorderStroke(1.dp, StudioColors.Border),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("FIRMWARE UPDATE (USB-C OTG & BLE OTA)", fontWeight = FontWeight.Bold, color = StudioColors.Accent)
            val suiteBidSuffix = if (suiteBuildId > 0L) " · Build #$suiteBuildId" else ""
            Text("Suite App: v$suiteVersion$suiteBidSuffix", color = StudioColors.Muted, style = MaterialTheme.typography.bodySmall)

            // Transport Selector
            StudioSegmentedControl(
                options = listOf(
                    if (usbConnected) "USB-C OTG (Fast) ✓" else "USB-C OTG (Fast)",
                    "BLE OTA",
                ),
                selectedIndex = if (vm.flashTransportMode == FlashTransportMode.USB_OTG) 0 else 1,
                onSelect = { idx ->
                    vm.flashTransportMode = if (idx == 0) FlashTransportMode.USB_OTG else FlashTransportMode.BLE_OTA
                },
                accentColor = if (usbConnected) StudioColors.Green else StudioColors.Accent,
                modifier = Modifier.fillMaxWidth(),
            )
            if (vm.flashTransportMode == FlashTransportMode.USB_OTG && !usbConnected) {
                Text(
                    "Connect GP-150 via USB-C OTG cable to use high-speed wired flashing, or switch to BLE OTA.",
                    color = StudioColors.Amber,
                    style = MaterialTheme.typography.labelSmall,
                )
            } else if (vm.isBootloaderConnected) {
                Text(
                    "GP-150 USB Bootloader detected — select GitHub Release or local .bin to flash directly.",
                    color = StudioColors.Green,
                    style = MaterialTheme.typography.labelSmall,
                )
            }

            when (val st = otaState) {
                is OtaCheckState.Disconnected -> {
                    if (latestRel != null && suiteUpdateRel != null) {
                        Text(
                            "Suite update available: v$suiteVersion -> v${suiteUpdateRel.version}",
                            fontWeight = FontWeight.Bold,
                            color = StudioColors.Amber,
                        )
                        if (suiteUpdateRel.apk != null) {
                            OutlinedButton(onClick = {
                                context.startActivity(
                                    Intent(Intent.ACTION_VIEW, Uri.parse(suiteUpdateRel.apk.url))
                                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                                )
                            }) { Text("Download Android APK") }
                        }
                    } else if (latestRel != null) {
                        Text(
                            "Suite is up to date (v$suiteVersion | Latest: v${latestRel.version})",
                            color = StudioColors.Green,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    Button(
                        enabled = !busy,
                        onClick = { vm.checkForUpdates(silent = false) },
                    ) { Text(if (vm.otaChecking) "Checking..." else "Check GitHub Releases") }
                    if (vm.otaChecking) {
                        LinearProgressIndicator(modifier = Modifier.fillMaxWidth(), color = StudioColors.Accent)
                    }
                    if (checkErr != null) {
                        Text("Could not check updates: $checkErr", color = StudioColors.Amber)
                    }
                    Text(
                        "Connect GP-150 via USB-C OTG or BLE to flash firmware.",
                        color = StudioColors.Muted,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }

                is OtaCheckState.Idle -> {
                    Text("Installed Firmware: v${st.installedVersion}", color = StudioColors.Text)
                    Button(
                        enabled = !busy,
                        onClick = { vm.checkForUpdates(silent = false) },
                    ) { Text("Check GitHub Releases") }
                }

                is OtaCheckState.Checking -> {
                    Text("Installed Firmware: v${st.installedVersion}", color = StudioColors.Text)
                    Button(enabled = false, onClick = {}) { Text("Checking for updates...") }
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth(), color = StudioColors.Accent)
                }

                is OtaCheckState.UpToDate -> {
                    val bidSuffix = if (st.installedBuildId > 0L) " · Build #${st.installedBuildId}" else ""
                    Text("Up to date (v${st.installedVersion}$bidSuffix)", fontWeight = FontWeight.Bold, color = StudioColors.Green)
                    TextButton(enabled = !busy, onClick = { vm.checkForUpdates(silent = false) }) { Text("Check Again") }
                }

                is OtaCheckState.UpdateAvailable -> {
                    val rel = st.release
                    Text(
                        if (vm.isBootloaderConnected) "Latest Release: v${rel.version}" else "Update available: v${st.installedVersion} -> v${rel.version}",
                        fontWeight = FontWeight.Bold,
                        color = StudioColors.Amber,
                    )
                    if (rel.body.isNotBlank()) {
                        Column(
                            modifier = Modifier.fillMaxWidth().heightIn(max = 100.dp).verticalScroll(rememberScrollState()),
                        ) {
                            Text(rel.body.trim(), color = StudioColors.Muted, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        if (rel.firmware != null && (vm.isBootloaderConnected || OtaUpdater.shouldShowOtaUpdateButton(st))) {
                            Button(
                                enabled = !busy,
                                onClick = {
                                    val fw = rel.firmware
                                    val isUsb = vm.flashTransportMode == FlashTransportMode.USB_OTG && usbConnected
                                    if (!isUsb && !vm.batteryCharging && vm.batteryPct in 0..24) {
                                        downloadMessage =
                                            "Battery too low (${vm.batteryPct}%). Connect USB power or charge GP-150 to >=25%."
                                        return@Button
                                    }
                                    downloadProgress = 0f
                                    downloadMessage = "Downloading v${rel.version}..."
                                    scope.launch {
                                        val dlRes = runCatching {
                                            withContext(Dispatchers.IO) {
                                                OtaUpdater.downloadVerifiedFirmware(
                                                    File(context.getExternalFilesDir(null) ?: context.filesDir, "ota"),
                                                    fw,
                                                    rel.sha256,
                                                ) { p, m ->
                                                    downloadProgress = p
                                                    downloadMessage = m
                                                }
                                            }
                                        }
                                        downloadProgress = null
                                        dlRes.onSuccess { savedFile ->
                                            val bytes = withContext(Dispatchers.IO) { savedFile.readBytes() }
                                            downloadMessage = ""
                                            stageAndConfirmFlash(bytes, expectedVersion = rel.version, sourceLabel = "GitHub Release v${rel.version}")
                                        }.onFailure { err ->
                                            downloadMessage = "Download failed: ${err.message}"
                                        }
                                    }
                                },
                            ) {
                                Text("Download & Flash v${rel.version}")
                            }
                        }
                        if (rel.pageUrl.isNotBlank()) {
                            OutlinedButton(onClick = {
                                context.startActivity(
                                    Intent(Intent.ACTION_VIEW, Uri.parse(rel.pageUrl))
                                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                                )
                            }) { Text("Release Notes") }
                        }
                    }
                }

                is OtaCheckState.CheckError -> {
                    Text("Installed Firmware: v${st.installedVersion}", color = StudioColors.Text)
                    Text("Could not check updates: ${st.reason}", color = StudioColors.Amber)
                    OutlinedButton(enabled = !busy, onClick = { vm.checkForUpdates(silent = false) }) { Text("Retry Check") }
                }
            }

            // Dual Source Option 2: Flash Local .bin File (always accessible directly when connected)
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                OutlinedButton(
                    enabled = !busy && vm.connectionKind != TransportKind.DEMO,
                    onClick = {
                        val isUsb = vm.flashTransportMode == FlashTransportMode.USB_OTG && usbConnected
                        if (!isUsb && !vm.batteryCharging && vm.batteryPct in 0..24) {
                            downloadMessage =
                                "Battery too low (${vm.batteryPct}%). Connect USB power or charge GP-150 to >=25%."
                            return@OutlinedButton
                        }
                        localBinPicker.launch(arrayOf("*/*"))
                    },
                ) {
                    Text("Flash Local .bin File...")
                }
                if (latestRel != null && latestRel.firmware != null && vm.connectionKind != TransportKind.DEMO &&
                    otaState is OtaCheckState.UpToDate
                ) {
                    OutlinedButton(
                        enabled = !busy,
                        onClick = {
                            val fw = latestRel.firmware
                            downloadProgress = 0f
                            downloadMessage = "Downloading v${latestRel.version}..."
                            scope.launch {
                                val dlRes = runCatching {
                                    withContext(Dispatchers.IO) {
                                        OtaUpdater.downloadVerifiedFirmware(
                                            File(context.getExternalFilesDir(null) ?: context.filesDir, "ota"),
                                            fw,
                                            latestRel.sha256,
                                        ) { p, m ->
                                            downloadProgress = p
                                            downloadMessage = m
                                        }
                                    }
                                }
                                downloadProgress = null
                                dlRes.onSuccess { f ->
                                    val bytes = withContext(Dispatchers.IO) { f.readBytes() }
                                    downloadMessage = ""
                                    stageAndConfirmFlash(bytes, expectedVersion = latestRel.version, sourceLabel = "GitHub Release v${latestRel.version}")
                                }.onFailure { e -> downloadMessage = "Download failed: ${e.message}" }
                            }
                        },
                    ) { Text("Re-flash Release v${latestRel.version}") }
                }
            }

            downloadProgress?.let {
                LinearProgressIndicator(progress = { it }, modifier = Modifier.fillMaxWidth(), color = StudioColors.Accent)
            }
            vm.otaFlashProgress?.let {
                LinearProgressIndicator(progress = { it }, modifier = Modifier.fillMaxWidth(), color = StudioColors.Accent)
            }
            if (vm.otaFlashMessage.isNotEmpty()) {
                val col = when {
                    vm.otaFlashError != null -> StudioColors.Red
                    vm.otaCompleteVersion != null -> StudioColors.Green
                    else -> StudioColors.Text
                }
                Text(vm.otaFlashMessage, color = col, style = MaterialTheme.typography.bodySmall)
            } else {
                vm.otaFlashError?.let { err ->
                    Text(err, color = StudioColors.Red, style = MaterialTheme.typography.bodySmall)
                }
            }
            if (downloadMessage.isNotEmpty()) {
                Text(downloadMessage, color = StudioColors.Amber, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}
