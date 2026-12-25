// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class OtaUpdaterTest {
    @Test
    fun semverComparisonMatrix() {
        assertTrue(OtaUpdater.isNewerVersion("0.1.0-alpha", "0.2.0-alpha"))
        assertFalse(OtaUpdater.isNewerVersion("0.2.0-alpha", "0.2.0-alpha"))
        assertFalse(OtaUpdater.isNewerVersion("0.2.0", "0.2.0-alpha"))
        assertTrue(OtaUpdater.isNewerVersion("0.2.0-alpha", "0.2.0"))
        assertTrue(OtaUpdater.isNewerVersion("0.2.0", "0.2.1-alpha"))

        assertEquals(0, OtaUpdater.compareSemver("v0.2.0-alpha", "0.2.0-alpha+build12"))
        assertTrue(OtaUpdater.compareSemver("0.2.0-alpha", "0.2.0-beta") < 0)
        assertTrue(OtaUpdater.compareSemver("0.2.0-beta", "0.2.0-rc.1") < 0)
        assertTrue(OtaUpdater.compareSemver("0.2.0-rc.1", "0.2.0-rc.2") < 0)
        assertTrue(OtaUpdater.compareSemver("0.2.0-rc.2", "0.2.0") < 0)
        assertTrue(OtaUpdater.compareSemver("0.2.0-alpha", "0.2.0-alpha.1") < 0)

        assertTrue(OtaUpdater.isNewerVersion("0.5.1", "0.5.1-hotfix.1"))
        assertFalse(OtaUpdater.isNewerVersion("0.5.1-hotfix.1", "0.5.1"))
        assertTrue(OtaUpdater.isNewerVersion("0.5.1-hotfix.3", "0.5.1-hotfix.4"))
        assertTrue(OtaUpdater.isNewerVersion("0.5.1-hotfix.9", "0.5.1-hotfix.10"))
        assertFalse(OtaUpdater.isNewerVersion("0.5.1-hotfix.4", "0.5.1-hotfix.4"))
        assertTrue(OtaUpdater.isNewerVersion("0.5.1-hotfix.4", "0.5.2-alpha"))
        assertTrue(OtaUpdater.isNewerVersion("0.4.1-alpha", "0.4.1-alpha-hotfix.1"))
        assertTrue(OtaUpdater.isNewerVersion("0.4.1-alpha-hotfix.3", "0.4.1-beta"))
        assertTrue(OtaUpdater.isNewerVersion("0.4.1-alpha-hotfix.3", "0.4.1"))
        assertEquals(0, OtaUpdater.compareSemver("v0.5.1-hotfix.4", "0.5.1-hotfix.4+build9"))
    }

    @Test
    fun otaStateMachineUpdateButtonVisibility() {
        val sampleRelease = OtaRelease(
            tag = "v0.4.0-alpha",
            version = "0.4.0-alpha",
            name = "OpenGP150 v0.4.0-alpha",
            pageUrl = "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.4.0-alpha",
            body = "Changelog",
            firmware = OtaAsset("OpenGP150-FW-0.4.0-alpha.bin", "https://example.invalid/fw.bin", 1234L),
            sha256 = null,
            apk = null,
        )

        assertFalse(OtaUpdater.shouldShowOtaUpdateButton(OtaCheckState.Disconnected))
        assertFalse(OtaUpdater.shouldShowOtaUpdateButton(OtaCheckState.Idle("0.4.0-alpha")))
        assertFalse(OtaUpdater.shouldShowOtaUpdateButton(OtaCheckState.Checking("0.4.0-alpha")))

        val upToDate = OtaUpdater.evaluateOtaCheckResult("0.4.0-alpha", Result.success(sampleRelease))
        assertTrue(upToDate is OtaCheckState.UpToDate)
        assertFalse(OtaUpdater.shouldShowOtaUpdateButton(upToDate))

        val newerInstalled = OtaUpdater.evaluateOtaCheckResult("0.4.0", Result.success(sampleRelease))
        assertTrue(newerInstalled is OtaCheckState.UpToDate)
        assertFalse(OtaUpdater.shouldShowOtaUpdateButton(newerInstalled))

        val outdated = OtaUpdater.evaluateOtaCheckResult("0.3.0-alpha", Result.success(sampleRelease))
        assertTrue(outdated is OtaCheckState.UpdateAvailable)
        assertTrue(OtaUpdater.shouldShowOtaUpdateButton(outdated))

        val err = OtaUpdater.evaluateOtaCheckResult("0.3.0-alpha", Result.failure(RuntimeException("offline")))
        assertTrue(err is OtaCheckState.CheckError)
        assertFalse(OtaUpdater.shouldShowOtaUpdateButton(err))
    }

    @Test
    fun githubReleasesJsonPicksHighestSemverAndSkipsDrafts() {
        val json = """
            [
              {
                "tag_name": "v9.9.9",
                "name": "Draft",
                "draft": true,
                "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v9.9.9",
                "body": "draft",
                "assets": [
                  { "name": "OpenGP150-FW-9.9.9.bin", "browser_download_url": "https://example.invalid/9.9.9.bin", "size": 100 }
                ]
              },
              {
                "tag_name": "v0.5.0",
                "name": "No Firmware Asset",
                "draft": false,
                "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.5.0",
                "body": "docs",
                "assets": [
                  { "name": "README.txt", "browser_download_url": "https://example.invalid/readme.txt", "size": 10 }
                ]
              },
              {
                "tag_name": "v0.1.0-alpha",
                "name": "Alpha 1",
                "draft": false,
                "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.1.0-alpha",
                "body": "alpha 1",
                "assets": [
                  { "name": "OpenGP150-FW-0.1.0-alpha.bin", "browser_download_url": "https://example.invalid/0.1.0-alpha.bin", "size": 200 }
                ]
              },
              {
                "tag_name": "v0.2.0-beta",
                "name": "Beta 2",
                "draft": false,
                "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.2.0-beta",
                "body": "beta 2",
                "assets": [
                  { "name": "OpenGP150-FW-0.2.0-beta.bin", "browser_download_url": "https://example.invalid/0.2.0-beta.bin", "size": 300 },
                  { "name": "SHA256SUMS.txt", "browser_download_url": "https://example.invalid/SHA256SUMS.txt", "size": 64 }
                ]
              },
              {
                "tag_name": "v0.2.0-alpha",
                "name": "Alpha 2",
                "draft": false,
                "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.2.0-alpha",
                "body": "alpha 2",
                "assets": [
                  { "name": "OpenGP150-FW-0.2.0-alpha.bin", "browser_download_url": "https://example.invalid/0.2.0-alpha.bin", "size": 250 }
                ]
              }
            ]
        """.trimIndent()

        val best = OtaUpdater.parseGithubReleasesJson(json)
        assertEquals("v0.2.0-beta", best.tag)
        assertEquals("0.2.0-beta", best.version)
        assertEquals("OpenGP150-FW-0.2.0-beta.bin", best.firmware?.name)
        assertEquals("SHA256SUMS.txt", best.sha256?.name)
    }

    @Test
    fun githubReleasesJsonPicksHotfixOverBaseAndEvaluatesState() {
        val json = """
            [
              {
                "tag_name": "v0.5.1",
                "name": "OpenGP150 v0.5.1",
                "draft": false,
                "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.5.1",
                "body": "base release",
                "assets": [
                  { "name": "OpenGP150-FW-0.5.1.bin", "browser_download_url": "https://example.invalid/0.5.1.bin", "size": 100 }
                ]
              },
              {
                "tag_name": "v0.5.1-hotfix.2",
                "name": "OpenGP150 v0.5.1-hotfix.2",
                "draft": false,
                "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.5.1-hotfix.2",
                "body": "hotfix 2",
                "assets": [
                  { "name": "OpenGP150-FW-0.5.1-hotfix.2.bin", "browser_download_url": "https://example.invalid/0.5.1-hotfix.2.bin", "size": 110 }
                ]
              },
              {
                "tag_name": "v0.5.1-hotfix.4",
                "name": "OpenGP150 v0.5.1-hotfix.4",
                "draft": false,
                "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.5.1-hotfix.4",
                "body": "hotfix 4",
                "assets": [
                  { "name": "OpenGP150-FW-0.5.1-hotfix.4.bin", "browser_download_url": "https://example.invalid/0.5.1-hotfix.4.bin", "size": 120 }
                ]
              },
              {
                "tag_name": "v0.5.1-hotfix.3",
                "name": "OpenGP150 v0.5.1-hotfix.3",
                "draft": false,
                "html_url": "https://github.com/GalangKangin/OpenGP150/releases/tag/v0.5.1-hotfix.3",
                "body": "hotfix 3",
                "assets": [
                  { "name": "OpenGP150-FW-0.5.1-hotfix.3.bin", "browser_download_url": "https://example.invalid/0.5.1-hotfix.3.bin", "size": 115 }
                ]
              }
            ]
        """.trimIndent()

        val best = OtaUpdater.parseGithubReleasesJson(json)
        assertEquals("v0.5.1-hotfix.4", best.tag)
        assertEquals("0.5.1-hotfix.4", best.version)

        val fromBase = OtaUpdater.evaluateOtaCheckResult("0.5.1", Result.success(best))
        assertTrue(fromBase is OtaCheckState.UpdateAvailable)
        assertTrue(OtaUpdater.shouldShowOtaUpdateButton(fromBase))

        val fromHf3 = OtaUpdater.evaluateOtaCheckResult("0.5.1-hotfix.3", Result.success(best))
        assertTrue(fromHf3 is OtaCheckState.UpdateAvailable)
        assertTrue(OtaUpdater.shouldShowOtaUpdateButton(fromHf3))

        val same = OtaUpdater.evaluateOtaCheckResult("0.5.1-hotfix.4", Result.success(best))
        assertTrue(same is OtaCheckState.UpToDate)
        assertFalse(OtaUpdater.shouldShowOtaUpdateButton(same))
    }

    @Test
    fun customFwInfoDecodeExtendedAndLegacy() {
        val wire64 = ByteArray(64)
        "OGPF".toByteArray().copyInto(wire64, 0)
        wire64[4] = 0; wire64[5] = 4; wire64[6] = 0
        wire64[7] = 0x01 // custom firmware without the USB FX Loop bit
        wire64[8] = 0x80.toByte(); wire64[9] = 0xBB.toByte() // 48000 LE
        wire64[12] = 64
        "OpenGP150-FW".toByteArray().copyInto(wire64, 14)
        "0.4.0-alpha".toByteArray().copyInto(wire64, 44)

        val dec64 = CustomFwInfoSnapshot.decode(wire64)
        assertNotNull(dec64)
        assertEquals("0.4.0-alpha", dec64!!.displayVersion)
        assertEquals(48000, dec64.sampleRate)
        assertEquals(64, dec64.blockSamples)
        assertFalse(dec64.supportsUsbFxLoop)

        val wire44 = wire64.copyOfRange(0, 44)
        val dec44 = CustomFwInfoSnapshot.decode(wire44)
        assertNotNull(dec44)
        assertNull(dec44!!.versionStr)
        assertEquals(0L, dec44.buildId)
        assertEquals("0.4.0", dec44.displayVersion)
        assertFalse(dec44.supportsUsbFxLoop)
        wire64[7] = 0x03
        assertTrue(CustomFwInfoSnapshot.decode(wire64)!!.supportsUsbFxLoop)
        wire64[7] = 0x05 // unrelated capability bit
        assertFalse(CustomFwInfoSnapshot.decode(wire64)!!.supportsUsbFxLoop)

        val wire76 = ByteArray(76)
        wire64.copyInto(wire76, 0)
        // buildId = 2026121902 LE = 0x78C868AE? encode dynamically
        val bid = 2026121902L
        wire76[64] = (bid and 0xFF).toByte()
        wire76[65] = ((bid ushr 8) and 0xFF).toByte()
        wire76[66] = ((bid ushr 16) and 0xFF).toByte()
        wire76[67] = ((bid ushr 24) and 0xFF).toByte()
        "abcdef12".toByteArray().copyInto(wire76, 68)
        val dec76 = CustomFwInfoSnapshot.decode(wire76)
        assertNotNull(dec76)
        assertEquals(bid, dec76!!.buildId)
        assertEquals("abcdef12", dec76.gitHash)
    }

    @Test
    fun buildIdAndGitHashTakePriorityOverTagName() {
        val rel = OtaRelease(
            tag = "v0.5.2-hotfix.1",
            version = "0.5.2-hotfix.1",
            name = "OpenGP150 v0.5.2-hotfix.1",
            pageUrl = "",
            body = "Changes\nbuild_id: 2026121902\ncommit: deadbeef1234",
            firmware = OtaAsset("OpenGP150-FW-0.5.2-hotfix.1.bin", "https://example.invalid/fw.bin", 100),
            sha256 = null,
            apk = null,
            buildId = OtaUpdater.parseReleaseIdentity("build_id: 2026121902\ncommit: deadbeef1234").first,
            gitHash = OtaUpdater.parseReleaseIdentity("build_id: 2026121902\ncommit: deadbeef1234").second,
        )
        assertEquals(2026121902L, rel.buildId)
        assertEquals("deadbeef1234", rel.gitHash)

        // Same build_id reports UpToDate even when version tag has -hotfix.1
        val sameBid = OtaUpdater.evaluateOtaCheckWithIdentity("0.5.2", 2026121902L, null, Result.success(rel))
        assertTrue(sameBid is OtaCheckState.UpToDate)
        assertFalse(OtaUpdater.shouldShowOtaUpdateButton(sameBid))

        // Older build_id reports UpdateAvailable
        val oldBid = OtaUpdater.evaluateOtaCheckWithIdentity("0.5.2-hotfix.1", 2026121901L, null, Result.success(rel))
        assertTrue(oldBid is OtaCheckState.UpdateAvailable)

        // Matching git_hash (no build_id) reports UpToDate
        val sameHash = OtaUpdater.evaluateOtaCheckWithIdentity("0.5.2", 0L, "deadbeef", Result.success(rel.copy(buildId = null)))
        assertTrue(sameHash is OtaCheckState.UpToDate)

        // Suite app identity comparison prevents false hotfix prompt when build_id or git_hash already matches
        assertFalse(OtaUpdater.isSuiteUpdateAvailable("0.5.2", 2026121902L, "deadbeef", rel))
        assertFalse(OtaUpdater.isSuiteUpdateAvailable("0.5.2", 0L, "deadbeef", rel.copy(buildId = null)))
        assertTrue(OtaUpdater.isSuiteUpdateAvailable("0.5.2", 2026121901L, "aaaa1111", rel))
    }
}
