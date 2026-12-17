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
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LinearProgressIndicator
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
import org.opengp150.suite.MainViewModel
import org.opengp150.suite.protocol.OtaCheckState
import org.opengp150.suite.protocol.OtaUpdater
import org.opengp150.suite.transport.TransportKind

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun OtaCard(vm: MainViewModel) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var downloadProgress by remember { mutableStateOf<Float?>(null) }
    var downloadMessage by remember { mutableStateOf("") }
    var showAdvancedLocal by remember { mutableStateOf(false) }

    val localBinPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            scope.launch {
                val bytes = withContext(Dispatchers.IO) {
                    context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                }
                if (bytes != null) {
                    vm.startOtaFlash(context, bytes)
                } else {
                    downloadMessage = "Could not read selected .bin file."
                }
            }
        }
    }

    val connectedFw = if (vm.connectionKind == TransportKind.DEMO) null else vm.installedFwVersion
    val latestRel = vm.latestOtaRelease
    val checkErr = vm.otaCheckError
    val otaState: OtaCheckState = when {
        connectedFw == null -> OtaCheckState.Disconnected
        vm.otaChecking -> OtaCheckState.Checking(connectedFw)
        checkErr != null -> OtaCheckState.CheckError(connectedFw, checkErr)
        latestRel != null -> OtaUpdater.evaluateOtaCheckResult(connectedFw, Result.success(latestRel))
        else -> OtaCheckState.Idle(connectedFw)
    }

    val busy = vm.otaChecking || downloadProgress != null || vm.otaFlashing
    val suiteVersion = BuildConfig.VERSION_NAME
    val suiteUpdateRel = latestRel?.takeIf { OtaUpdater.isNewerVersion(suiteVersion, it.version) }

    Card(
        colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
        border = BorderStroke(1.dp, StudioColors.Border),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("OTA UPDATE (GitHub Releases)", fontWeight = FontWeight.Bold, color = StudioColors.Accent)
            Text("Suite App: v$suiteVersion", color = StudioColors.Muted)

            when (val st = otaState) {
                is OtaCheckState.Disconnected -> {
                    if (latestRel != null) {
                        if (suiteUpdateRel != null) {
                            Text(
                                "Suite update available: v$suiteVersion -> v${suiteUpdateRel.version}",
                                fontWeight = FontWeight.Bold,
                                color = StudioColors.Amber,
                            )
                            FlowRow(
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                if (suiteUpdateRel.apk != null) {
                                    OutlinedButton(onClick = {
                                        context.startActivity(
                                            Intent(Intent.ACTION_VIEW, Uri.parse(suiteUpdateRel.apk.url))
                                                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                                        )
                                    }) {
                                        Text("Download Android APK")
                                    }
                                }
                                if (suiteUpdateRel.pageUrl.isNotBlank()) {
                                    OutlinedButton(onClick = {
                                        context.startActivity(
                                            Intent(Intent.ACTION_VIEW, Uri.parse(suiteUpdateRel.pageUrl))
                                                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                                        )
                                    }) {
                                        Text("Release notes")
                                    }
                                }
                            }
                        } else {
                            Text(
                                "Suite is up to date (v$suiteVersion | Latest: v${latestRel.version})",
                                color = StudioColors.Green,
                            )
                        }
                    }
                    if (vm.otaChecking) {
                        Button(enabled = false, onClick = {}) {
                            Text("Checking for updates...")
                        }
                        LinearProgressIndicator(modifier = Modifier.fillMaxWidth(), color = StudioColors.Accent)
                    } else {
                        Button(
                            enabled = !busy,
                            onClick = { vm.checkForUpdates(silent = false) },
                        ) {
                            Text("Check for Updates")
                        }
                    }
                    if (checkErr != null) {
                        Text("Could not check updates: $checkErr", color = StudioColors.Amber)
                    }
                    Text(
                        "Connect GP-150 (USB or BLE) to check or flash device firmware.",
                        color = StudioColors.Muted,
                    )
                }

                is OtaCheckState.Idle -> {
                    Text("Installed Firmware: v${st.installedVersion}", color = StudioColors.Text)
                    Button(
                        enabled = !busy,
                        onClick = { vm.checkForUpdates(silent = false) },
                    ) {
                        Text("Check for Updates")
                    }
                }

                is OtaCheckState.Checking -> {
                    Text("Installed Firmware: v${st.installedVersion}", color = StudioColors.Text)
                    Button(enabled = false, onClick = {}) {
                        Text("Checking for updates...")
                    }
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth(), color = StudioColors.Accent)
                }

                is OtaCheckState.UpToDate -> {
                    Text(
                        "Already on latest firmware",
                        fontWeight = FontWeight.Bold,
                        color = StudioColors.Green,
                    )
                    Text(
                        "Installed: v${st.installedVersion} | Latest: v${st.latestVersion}",
                        color = StudioColors.Muted,
                    )
                    if (suiteUpdateRel != null) {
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
                            }) {
                                Text("Download Android APK")
                            }
                        }
                    }
                    TextButton(
                        enabled = !busy,
                        onClick = { vm.checkForUpdates(silent = false) },
                    ) {
                        Text("Check Again")
                    }
                }

                is OtaCheckState.UpdateAvailable -> {
                    val rel = st.release
                    Text(
                        "Update available: v${st.installedVersion} -> v${rel.version}",
                        fontWeight = FontWeight.Bold,
                        color = StudioColors.Amber,
                    )
                    if (rel.body.isNotBlank()) {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(max = 120.dp)
                                .verticalScroll(rememberScrollState()),
                        ) {
                            Text(rel.body.trim(), color = StudioColors.Muted)
                        }
                    }
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        if (OtaUpdater.shouldShowOtaUpdateButton(st)) {
                            Button(
                                enabled = !busy && rel.firmware != null,
                                onClick = {
                                    val fw = rel.firmware ?: return@Button
                                    val isUsb = vm.connectionKind == TransportKind.USB_OTG
                                    if (!isUsb && !vm.batteryCharging && vm.batteryPct < 25) {
                                        downloadMessage =
                                            "Battery too low (${vm.batteryPct}%). Connect USB power or charge GP-150 to >=25% before updating."
                                        return@Button
                                    }
                                    downloadProgress = 0f
                                    downloadMessage = "Starting download..."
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
                                            vm.startOtaFlash(context, bytes, expectedVersion = rel.version)
                                        }.onFailure { err ->
                                            downloadMessage = "OTA download failed: ${err.message}"
                                        }
                                    }
                                },
                            ) {
                                Text("Update Firmware (v${rel.version})")
                            }
                        }
                        if (rel.pageUrl.isNotBlank()) {
                            OutlinedButton(onClick = {
                                context.startActivity(
                                    Intent(Intent.ACTION_VIEW, Uri.parse(rel.pageUrl))
                                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                                )
                            }) {
                                Text("Release notes")
                            }
                        }
                    }
                    if (rel.apk != null) {
                        OutlinedButton(onClick = {
                            context.startActivity(
                                Intent(Intent.ACTION_VIEW, Uri.parse(rel.apk.url))
                                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                            )
                        }) {
                            Text("Download Android APK")
                        }
                    }
                }

                is OtaCheckState.CheckError -> {
                    Text("Installed Firmware: v${st.installedVersion}", color = StudioColors.Text)
                    Text("Could not check updates: ${st.reason}", color = StudioColors.Amber)
                    OutlinedButton(
                        enabled = !busy,
                        onClick = { vm.checkForUpdates(silent = false) },
                    ) {
                        Text("Retry Check")
                    }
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
                Text(vm.otaFlashMessage, color = col)
            } else if (vm.otaFlashError != null) {
                Text(vm.otaFlashError!!, color = StudioColors.Red)
            }
            if (downloadMessage.isNotEmpty()) {
                Text(downloadMessage, color = StudioColors.Amber)
            }

            TextButton(onClick = { showAdvancedLocal = !showAdvancedLocal }) {
                Text(
                    if (showAdvancedLocal) "▼ Advanced: Flash Local .bin File"
                    else "▶ Advanced: Flash Local .bin File",
                    color = StudioColors.Muted,
                )
            }
            if (showAdvancedLocal) {
                OutlinedButton(
                    enabled = !busy && vm.connectionKind != TransportKind.DEMO,
                    onClick = { localBinPicker.launch(arrayOf("*/*")) },
                ) {
                    Text("Select & Flash Local .bin...")
                }
            }
        }
    }
}
