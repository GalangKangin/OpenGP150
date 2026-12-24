// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import java.io.ByteArrayOutputStream
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

object OtaConst {
    const val RELEASES_LIST_URL =
        "https://api.github.com/repos/GalangKangin/OpenGP150/releases?per_page=15"
    const val CHECK_TIMEOUT_MS = 8_000
    const val DOWNLOAD_READ_TIMEOUT_MS = 30_000
}

data class OtaAsset(
    val name: String,
    val url: String,
    val size: Long,
)

data class OtaRelease(
    val tag: String,
    val version: String,
    val name: String,
    val pageUrl: String,
    val body: String,
    val firmware: OtaAsset?,
    val sha256: OtaAsset?,
    val apk: OtaAsset?,
    val buildId: Long? = null,
    val gitHash: String? = null,
)

sealed interface OtaCheckState {
    data object Disconnected : OtaCheckState
    data class Idle(val installedVersion: String) : OtaCheckState
    data class Checking(val installedVersion: String) : OtaCheckState
    data class UpToDate(
        val installedVersion: String,
        val latestVersion: String,
        val installedBuildId: Long = 0L,
    ) : OtaCheckState
    data class UpdateAvailable(val installedVersion: String, val release: OtaRelease) : OtaCheckState
    data class CheckError(val installedVersion: String, val reason: String) : OtaCheckState
}

/**
 * Pure-Kotlin SemVer 2.0 comparator (`vMAJOR.MINOR.PATCH[-PRERELEASE][-hotfix[.N]][+BUILD]`)
 * matching `src/ota.rs::compare_semver` identically, where `-hotfix.N` sorts strictly AFTER
 * its corresponding base release.
 */
object OtaUpdater {
    fun shouldShowOtaUpdateButton(state: OtaCheckState): Boolean =
        state is OtaCheckState.UpdateAvailable

    /** Parses `build_id: <u32>` and `commit: <hex>` markers from a GitHub Release body. */
    fun parseReleaseIdentity(body: String): Pair<Long?, String?> {
        var buildId: Long? = null
        var gitHash: String? = null
        for (line in body.lines()) {
            val lower = line.trim().lowercase()
            if (buildId == null) {
                val idx = lower.indexOf("build_id:")
                if (idx >= 0) {
                    val digits = lower.substring(idx + 9).trim().takeWhile { it in '0'..'9' }
                    val v = digits.toLongOrNull()
                    if (v != null && v > 0L) buildId = v
                }
            }
            if (gitHash == null) {
                val idx = lower.indexOf("commit:")
                if (idx >= 0) {
                    val hex = lower.substring(idx + 7).trim().takeWhile { it in '0'..'9' || it in 'a'..'f' }
                    if (hex.length >= 7) gitHash = hex
                }
            }
        }
        return buildId to gitHash
    }

    /** Evaluates update availability prioritizing monotonic `buildId`, then `gitHash`, then SemVer+hotfix. */
    fun evaluateOtaCheckWithIdentity(
        installedVersion: String,
        installedBuildId: Long,
        installedGitHash: String?,
        result: Result<OtaRelease>,
    ): OtaCheckState {
        val installed = installedVersion.trim().trimStart('v', 'V')
        return result.fold(
            onSuccess = { release ->
                val relBid = release.buildId
                val devHash = installedGitHash?.trim()?.lowercase()?.takeIf { it.length >= 7 }
                val relHash = release.gitHash?.trim()?.lowercase()?.takeIf { it.length >= 7 }
                val updateNeeded = when {
                    installedBuildId > 0L && relBid != null -> relBid > installedBuildId
                    devHash != null && relHash != null &&
                        (devHash.startsWith(relHash.substring(0, 7)) || relHash.startsWith(devHash.substring(0, 7))) -> false
                    else -> isNewerVersion(installed, release.version)
                }
                if (updateNeeded) {
                    OtaCheckState.UpdateAvailable(installed, release)
                } else {
                    OtaCheckState.UpToDate(installed, release.version, installedBuildId)
                }
            },
            onFailure = { err ->
                OtaCheckState.CheckError(installed, err.message ?: "Unknown error")
            },
        )
    }

    fun evaluateOtaCheckResult(installedVersion: String, result: Result<OtaRelease>): OtaCheckState =
        evaluateOtaCheckWithIdentity(installedVersion, 0L, null, result)

    private data class SemVerParts(
        val major: Long,
        val minor: Long,
        val patch: Long,
        val preIds: List<String>?,
        val hotfixIds: List<String>?,
    )

    private fun isHotfixPrefix(s: String): String? {
        if (s.length >= 6 && s.substring(0, 6).equals("hotfix", ignoreCase = true)) {
            val rest = s.substring(6)
            val first = rest.firstOrNull()
            if (first == null || first == '.' || first == '-' || first in '0'..'9') {
                return rest
            }
        }
        return null
    }

    private fun parseHotfixIds(rest: String): List<String> {
        val trimmed = rest.trimStart('.', '-')
        if (trimmed.isEmpty()) return emptyList()
        return trimmed.split('.', '-').filter { it.isNotEmpty() }
    }

    private fun splitHotfixSuffix(suffix: String): Pair<List<String>?, List<String>?> {
        isHotfixPrefix(suffix)?.let { rest ->
            return null to parseHotfixIds(rest)
        }
        for (idx in suffix.indices) {
            if (suffix[idx] == '-') {
                val rest = isHotfixPrefix(suffix.substring(idx + 1))
                if (rest != null) {
                    val prePart = suffix.substring(0, idx)
                    val preIds = if (prePart.isEmpty()) null else prePart.split('.')
                    return preIds to parseHotfixIds(rest)
                }
            }
        }
        return suffix.split('.') to null
    }

    private fun parseSemverParts(ver: String): SemVerParts {
        val noV = ver.trim().trimStart('v', 'V')
        val plusIdx = noV.indexOf('+')
        val noBuild = if (plusIdx >= 0) noV.substring(0, plusIdx) else noV
        val dashIdx = noBuild.indexOf('-')
        val core: String
        val suffixOpt: String?
        if (dashIdx >= 0) {
            core = noBuild.substring(0, dashIdx)
            val p = noBuild.substring(dashIdx + 1)
            suffixOpt = p.ifEmpty { null }
        } else {
            core = noBuild
            suffixOpt = null
        }
        val nums = core.split('.')
        val maj = nums.getOrNull(0)?.toLongOrNull() ?: 0L
        val min = nums.getOrNull(1)?.toLongOrNull() ?: 0L
        val pat = nums.getOrNull(2)?.toLongOrNull() ?: 0L
        val (preIds, hotfixIds) = if (suffixOpt != null) {
            splitHotfixSuffix(suffixOpt)
        } else {
            null to null
        }
        return SemVerParts(maj, min, pat, preIds, hotfixIds)
    }

    private fun cmpPrereleaseId(a: String, b: String): Int {
        val aNum = a.isNotEmpty() && a.all { it in '0'..'9' }
        val bNum = b.isNotEmpty() && b.all { it in '0'..'9' }
        return when {
            aNum && bNum -> {
                val av = a.toBigIntegerOrNull() ?: java.math.BigInteger.ZERO
                val bv = b.toBigIntegerOrNull() ?: java.math.BigInteger.ZERO
                av.compareTo(bv)
            }
            aNum && !bNum -> -1
            !aNum && bNum -> 1
            else -> a.lowercase().compareTo(b.lowercase())
        }
    }

    fun compareSemver(a: String, b: String): Int {
        val pa = parseSemverParts(a)
        val pb = parseSemverParts(b)
        if (pa.major != pb.major) return pa.major.compareTo(pb.major)
        if (pa.minor != pb.minor) return pa.minor.compareTo(pb.minor)
        if (pa.patch != pb.patch) return pa.patch.compareTo(pb.patch)

        val ap = pa.preIds
        val bp = pb.preIds
        val preCmp = when {
            ap == null && bp == null -> 0
            ap == null -> 1 // stable > pre-release
            bp == null -> -1
            else -> {
                var ord = 0
                val n = minOf(ap.size, bp.size)
                for (i in 0 until n) {
                    val c = cmpPrereleaseId(ap[i], bp[i])
                    if (c != 0) {
                        ord = c
                        break
                    }
                }
                if (ord == 0) ap.size.compareTo(bp.size) else ord
            }
        }
        if (preCmp != 0) return preCmp

        val ahf = pa.hotfixIds
        val bhf = pb.hotfixIds
        if (ahf == null && bhf == null) return 0
        if (ahf == null) return -1 // hotfix > base release
        if (bhf == null) return 1

        val n = minOf(ahf.size, bhf.size)
        for (i in 0 until n) {
            val c = cmpPrereleaseId(ahf[i], bhf[i])
            if (c != 0) return c
        }
        return ahf.size.compareTo(bhf.size)
    }

    fun isNewerVersion(installed: String, candidate: String): Boolean =
        compareSemver(candidate, installed) > 0

    /** Checks whether a Suite app update is needed, prioritizing monotonic `buildId`, then `gitHash`, then SemVer+hotfix. */
    fun isSuiteUpdateAvailable(
        installedVersion: String,
        installedBuildId: Long,
        installedGitHash: String?,
        release: OtaRelease,
    ): Boolean =
        evaluateOtaCheckWithIdentity(
            installedVersion,
            installedBuildId,
            installedGitHash,
            Result.success(release),
        ) is OtaCheckState.UpdateAvailable

    fun parseGithubReleasesJson(jsonText: String): OtaRelease {
        val parsed = MiniJsonParser(jsonText).parseValue()
        val list: List<Any?> = when (parsed) {
            is List<*> -> parsed
            is Map<*, *> -> listOf(parsed)
            else -> error("Invalid GitHub JSON payload")
        }
        var best: OtaRelease? = null
        for (item in list) {
            val obj = item as? Map<*, *> ?: continue
            val draft = obj["draft"] as? Boolean ?: false
            if (draft) continue
            val tag = (obj["tag_name"] as? String)?.trim().orEmpty()
            if (tag.isEmpty()) continue
            val version = tag.trimStart('v', 'V')
            val name = (obj["name"] as? String)?.ifBlank { tag } ?: tag
            val pageUrl = (obj["html_url"] as? String)
                ?.ifBlank { "https://github.com/GalangKangin/OpenGP150/releases" }
                ?: "https://github.com/GalangKangin/OpenGP150/releases"
            val body = (obj["body"] as? String).orEmpty()

            val assetsRaw = obj["assets"] as? List<*> ?: emptyList<Any?>()
            val assets = assetsRaw.mapNotNull { raw ->
                val a = raw as? Map<*, *> ?: return@mapNotNull null
                val aname = a["name"] as? String ?: return@mapNotNull null
                val aurl = a["browser_download_url"] as? String ?: return@mapNotNull null
                val asize = (a["size"] as? Number)?.toLong() ?: 0L
                OtaAsset(aname, aurl, asize)
            }
            val fw = assets.firstOrNull { it.name.startsWith("OpenGP150-FW-") && it.name.endsWith(".bin") }
                ?: continue
            val sha = assets.firstOrNull { it.name.equals("SHA256SUMS.txt", ignoreCase = true) }
            val apk = assets.firstOrNull { it.name.endsWith(".apk") }

            val (bid, gh) = parseReleaseIdentity(body)
            val candidate = OtaRelease(
                tag = tag,
                version = version,
                name = name,
                pageUrl = pageUrl,
                body = body,
                firmware = fw,
                sha256 = sha,
                apk = apk,
                buildId = bid,
                gitHash = gh,
            )
            if (best == null || compareSemver(candidate.version, best.version) > 0) {
                best = candidate
            }
        }
        return best ?: error("No published OpenGP150 firmware releases found")
    }

    private fun openConnection(url: String, readTimeoutMs: Int): HttpURLConnection =
        (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = OtaConst.CHECK_TIMEOUT_MS
            readTimeout = readTimeoutMs
            setRequestProperty("User-Agent", "OpenGP150-Suite")
            setRequestProperty("Accept", "application/vnd.github+json")
        }

    fun fetchLatestGithubRelease(): OtaRelease {
        val conn = openConnection(OtaConst.RELEASES_LIST_URL, OtaConst.CHECK_TIMEOUT_MS)
        val code = conn.responseCode
        check(code in 200..299) { "GitHub returned HTTP $code" }
        val text = conn.inputStream.bufferedReader().use { it.readText() }
        return parseGithubReleasesJson(text)
    }

    fun downloadVerifiedFirmware(
        dir: File,
        fw: OtaAsset,
        sums: OtaAsset?,
        onProgress: (Float, String) -> Unit,
    ): File {
        onProgress(0.02f, "Downloading ${fw.name}...")
        val conn = openConnection(fw.url, OtaConst.DOWNLOAD_READ_TIMEOUT_MS)
        check(conn.responseCode in 200..299) { "Download failed: HTTP ${conn.responseCode}" }
        val total = conn.contentLengthLong.takeIf { it > 0 } ?: fw.size
        val out = ByteArrayOutputStream()
        conn.inputStream.use { input ->
            val buf = ByteArray(8192)
            var done = 0L
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                out.write(buf, 0, n)
                done += n
                if (total > 0) {
                    onProgress(
                        0.05f + 0.85f * (done.toFloat() / total).coerceIn(0f, 1f),
                        "Downloading ${fw.name} (${done / 1024} / ${total / 1024} KB)...",
                    )
                }
            }
        }
        val bytes = out.toByteArray()
        if (sums != null) {
            onProgress(0.93f, "Verifying SHA-256 checksum...")
            val expected = runCatching {
                openConnection(sums.url, OtaConst.CHECK_TIMEOUT_MS).inputStream.bufferedReader()
                    .use { it.readText() }
                    .lines()
                    .map { it.trim().split(Regex("\\s+")) }
                    .firstOrNull { it.size >= 2 && it.last().trimStart('*') == fw.name }
                    ?.first()
                    ?.lowercase()
            }.getOrNull()
            if (expected != null) {
                val actual = MessageDigest.getInstance("SHA-256")
                    .digest(bytes)
                    .joinToString("") { "%02x".format(it) }
                check(actual == expected) { "SHA-256 mismatch: expected $expected, got $actual" }
            }
        }
        check(
            bytes.size >= 64 &&
                bytes[0] == 'H'.code.toByte() &&
                bytes[1] == 'T'.code.toByte() &&
                bytes[2] == 'F'.code.toByte() &&
                bytes[3] == 'W'.code.toByte(),
        ) { "Downloaded file is not a valid HTFW GP-150 firmware image" }

        dir.mkdirs()
        val safe = fw.name.filter { it.isLetterOrDigit() || it in ".-_" }
        val file = File(dir, safe)
        file.writeBytes(bytes)
        onProgress(1f, "Verified ${fw.name} (${bytes.size / 1024} KB).")
        return file
    }
}

/**
 * Self-contained pure-Kotlin JSON parser so OTA release parsing works identically
 * on Android devices AND in JVM `./gradlew test` without Android's mocked `org.json`.
 */
private class MiniJsonParser(private val s: String) {
    private var i = 0

    private fun skipWs() {
        while (i < s.length && s[i].isWhitespace()) i++
    }

    fun parseValue(): Any? {
        skipWs()
        if (i >= s.length) error("Unexpected end of JSON")
        return when (val ch = s[i]) {
            '{' -> parseObject()
            '[' -> parseArray()
            '"' -> parseString()
            't', 'f' -> parseBoolean()
            'n' -> parseNull()
            '-', in '0'..'9' -> parseNumber()
            else -> error("Unexpected JSON char '$ch' at $i")
        }
    }

    private fun parseObject(): Map<String, Any?> {
        i++ // '{'
        val map = LinkedHashMap<String, Any?>()
        skipWs()
        if (i < s.length && s[i] == '}') {
            i++
            return map
        }
        while (true) {
            skipWs()
            if (i >= s.length || s[i] != '"') error("Expected string key at $i")
            val key = parseString()
            skipWs()
            if (i >= s.length || s[i] != ':') error("Expected ':' at $i")
            i++
            map[key] = parseValue()
            skipWs()
            if (i >= s.length) error("Unterminated object")
            when (s[i]) {
                ',' -> i++
                '}' -> {
                    i++
                    return map
                }
                else -> error("Expected ',' or '}' at $i")
            }
        }
    }

    private fun parseArray(): List<Any?> {
        i++ // '['
        val list = ArrayList<Any?>()
        skipWs()
        if (i < s.length && s[i] == ']') {
            i++
            return list
        }
        while (true) {
            list.add(parseValue())
            skipWs()
            if (i >= s.length) error("Unterminated array")
            when (s[i]) {
                ',' -> i++
                ']' -> {
                    i++
                    return list
                }
                else -> error("Expected ',' or ']' at $i")
            }
        }
    }

    private fun parseString(): String {
        i++ // '"'
        val sb = StringBuilder()
        while (i < s.length) {
            val c = s[i++]
            when (c) {
                '"' -> return sb.toString()
                '\\' -> {
                    if (i >= s.length) error("Unterminated escape")
                    when (val esc = s[i++]) {
                        '"', '\\', '/' -> sb.append(esc)
                        'b' -> sb.append('\b')
                        'f' -> sb.append('\u000C')
                        'n' -> sb.append('\n')
                        'r' -> sb.append('\r')
                        't' -> sb.append('\t')
                        'u' -> {
                            if (i + 4 > s.length) error("Bad \\u escape")
                            val code = s.substring(i, i + 4).toInt(16)
                            sb.append(code.toChar())
                            i += 4
                        }
                        else -> sb.append(esc)
                    }
                }
                else -> sb.append(c)
            }
        }
        error("Unterminated string")
    }

    private fun parseBoolean(): Boolean {
        return if (s.startsWith("true", i)) {
            i += 4
            true
        } else if (s.startsWith("false", i)) {
            i += 5
            false
        } else {
            error("Invalid boolean at $i")
        }
    }

    private fun parseNull(): Any? {
        if (s.startsWith("null", i)) {
            i += 4
            return null
        }
        error("Invalid null at $i")
    }

    private fun parseNumber(): Number {
        val start = i
        if (s[i] == '-') i++
        while (i < s.length && (s[i] in '0'..'9' || s[i] in ".eE+-")) i++
        val token = s.substring(start, i)
        return if (token.contains('.') || token.contains('e') || token.contains('E')) {
            token.toDouble()
        } else {
            token.toLong()
        }
    }
}
