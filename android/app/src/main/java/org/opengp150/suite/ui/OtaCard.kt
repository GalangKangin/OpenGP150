// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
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
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

private const val RELEASES_LATEST = "https://api.github.com/repos/GalangKangin/OpenGP150/releases/latest"
private const val RELEASES_LIST = "https://api.github.com/repos/GalangKangin/OpenGP150/releases?per_page=1"

private data class OtaAsset(val name: String, val url: String, val size: Long)

private data class OtaRelease(
    val tag: String,
    val name: String,
    val pageUrl: String,
    val firmware: OtaAsset?,
    val sha256: OtaAsset?,
    val apk: OtaAsset?,
)

private fun open(url: String): HttpURLConnection =
    (URL(url).openConnection() as HttpURLConnection).apply {
        connectTimeout = 10_000
        readTimeout = 30_000
        setRequestProperty("User-Agent", "OpenGP150-Suite")
        setRequestProperty("Accept", "application/vnd.github+json")
    }

private fun fetchLatest(): OtaRelease {
    var conn = open(RELEASES_LATEST)
    if (conn.responseCode == 404) conn = open(RELEASES_LIST)
    check(conn.responseCode in 200..299) { "GitHub returned HTTP ${conn.responseCode}" }
    val text = conn.inputStream.bufferedReader().use { it.readText() }
    val obj: JSONObject = if (text.trimStart().startsWith("[")) {
        JSONArray(text).optJSONObject(0) ?: error("No GitHub releases published yet")
    } else JSONObject(text)
    val assets = obj.optJSONArray("assets") ?: JSONArray()
    val list = (0 until assets.length()).map {
        val a = assets.getJSONObject(it)
        OtaAsset(a.getString("name"), a.getString("browser_download_url"), a.optLong("size"))
    }
    return OtaRelease(
        tag = obj.getString("tag_name"),
        name = obj.optString("name", ""),
        pageUrl = obj.optString("html_url", ""),
        firmware = list.firstOrNull { it.name.startsWith("OpenGP150-FW-") && it.name.endsWith(".bin") },
        sha256 = list.firstOrNull { it.name.contains("SHA256", ignoreCase = true) },
        apk = list.firstOrNull { it.name.endsWith(".apk") },
    )
}

private fun downloadVerified(
    dir: File,
    fw: OtaAsset,
    sums: OtaAsset?,
    onProgress: (Float, String) -> Unit,
): File {
    onProgress(0.02f, "Downloading ${fw.name}...")
    val conn = open(fw.url)
    check(conn.responseCode in 200..299) { "Download failed: HTTP ${conn.responseCode}" }
    val total = conn.contentLengthLong.takeIf { it > 0 } ?: fw.size
    val out = java.io.ByteArrayOutputStream()
    conn.inputStream.use { input ->
        val buf = ByteArray(8192)
        var done = 0L
        while (true) {
            val n = input.read(buf)
            if (n < 0) break
            out.write(buf, 0, n)
            done += n
            if (total > 0) {
                onProgress(0.05f + 0.85f * (done.toFloat() / total).coerceIn(0f, 1f), "Downloading ${fw.name} (${done / 1024} / ${total / 1024} KB)...")
            }
        }
    }
    val bytes = out.toByteArray()
    if (sums != null) {
        onProgress(0.93f, "Verifying SHA-256 checksum...")
        val expected = runCatching {
            open(sums.url).inputStream.bufferedReader().use { it.readText() }
                .lines().map { it.trim().split(Regex("\\s+")) }
                .firstOrNull { it.size >= 2 && it.last().trimStart('*') == fw.name }?.first()?.lowercase()
        }.getOrNull()
        if (expected != null) {
            val actual = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
            check(actual == expected) { "SHA-256 mismatch: expected $expected, got $actual" }
        }
    }
    dir.mkdirs()
    val safe = fw.name.filter { it.isLetterOrDigit() || it in ".-_" }
    val file = File(dir, safe)
    file.writeBytes(bytes)
    onProgress(1f, "Verified ${fw.name} (${bytes.size / 1024} KB).")
    return file
}

@Composable
fun OtaCard() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var release by remember { mutableStateOf<OtaRelease?>(null) }
    var busy by remember { mutableStateOf(false) }
    var progress by remember { mutableStateOf<Float?>(null) }
    var message by remember { mutableStateOf("") }
    val appVersion = remember {
        runCatching { context.packageManager.getPackageInfo(context.packageName, 0).versionName }.getOrNull() ?: "?"
    }

    Card(
        colors = CardDefaults.cardColors(containerColor = StudioColors.CardDark),
        border = BorderStroke(1.dp, StudioColors.Border),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("OTA UPDATE (GitHub Releases)", fontWeight = FontWeight.Bold, color = StudioColors.Accent)
            Text("App version: $appVersion", color = StudioColors.Muted)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(enabled = !busy, onClick = {
                    busy = true; progress = null; message = "Checking GitHub for the latest release..."
                    scope.launch {
                        runCatching { withContext(Dispatchers.IO) { fetchLatest() } }
                            .onSuccess { release = it; message = "Latest release: ${it.tag} ${it.name}" }
                            .onFailure { release = null; message = "Check failed: ${it.message}" }
                        busy = false
                    }
                }) { Text("Check") }
                OutlinedButton(enabled = !busy && release?.apk != null, onClick = {
                    release?.apk?.let {
                        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(it.url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                    }
                }) { Text("Update app") }
            }
            release?.let { r ->
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(enabled = !busy && r.firmware != null, onClick = {
                        val fw = r.firmware ?: return@OutlinedButton
                        busy = true; progress = 0f
                        scope.launch {
                            runCatching {
                                withContext(Dispatchers.IO) {
                                    downloadVerified(File(context.getExternalFilesDir(null) ?: context.filesDir, "ota"), fw, r.sha256) { p, m ->
                                        progress = p; message = m
                                    }
                                }
                            }.onSuccess { message = "Firmware saved to ${it.absolutePath}. Flash it from the desktop Suite." }
                                .onFailure { message = "OTA failed: ${it.message}" }
                            progress = null
                            busy = false
                        }
                    }) { Text("Download firmware") }
                    if (r.pageUrl.isNotBlank()) {
                        OutlinedButton(onClick = {
                            context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(r.pageUrl)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                        }) { Text("Release notes") }
                    }
                }
            }
            progress?.let { LinearProgressIndicator(progress = { it }, modifier = Modifier.fillMaxWidth(), color = StudioColors.Accent) }
            if (message.isNotEmpty()) Text(message, color = StudioColors.Muted)
        }
    }
}
