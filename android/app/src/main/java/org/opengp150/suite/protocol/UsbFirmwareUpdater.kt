// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import kotlinx.coroutines.delay
import org.opengp150.suite.transport.UsbMidiTransport

/**
 * USB-C OTG Firmware Updater for OpenGP150 on Android.
 *
 * Mirrors the desktop CLI flasher (`opengp150/src/link.rs` & `opengp150/src/protocol.rs`) across both
 * GP-150 USB modes:
 * - **App Mode (`0x84EF:0x0186`):** Fast `CMD_CUSTOM_BULK_XFER` (`0x330E6`) windowed stream with
 *   stage-by-stage CRC-32 verification and automatic `OP_REBOOT`.
 * - **Bootloader Mode (`0x84EF:0x0187`):** Exact Mode 2 bootloader sequence (`CMD_MODE2_FW_HEAD`,
 *   `SPEC`, 4 KiB `BLOCK`, `VERIFY`, `FINISH`, plus `CLOSE` abort only on failure).
 *
 * Enforces `verifyFirmwarePackage` before erasing or writing a single byte of SPI NOR flash.
 */
object UsbFirmwareUpdater {
    const val MODE2_FW_BLOCK_SIZE = 0x1000
    private const val REBOOT_MAGIC_0 = 0x47
    private const val REBOOT_MAGIC_1 = 0x50
    private const val REBOOT_MAGIC_2 = 0x52
    private const val REBOOT_MAGIC_3 = 0x42

    /** Pre-flash safety validator mirroring `opengp150 --verify-fw`. */
    fun verifyFirmwarePackage(binBytes: ByteArray): Result<VerifiedHtfwPackage> =
        HtfwValidator.verifyAndParsePackage(binBytes)

    /** Builds the 68-byte Mode 2 `0x00070` (`sub=0`) firmware header payload from an HTFW `.bin`. */
    fun buildMode2FwHead(binBytes: ByteArray): Result<ByteArray> = runCatching {
        require(binBytes.size >= 56) {
            "HTFW package shorter than 56-byte header (${binBytes.size} bytes)"
        }
        val out = ByteArray(68)
        out[0] = 0x70; out[1] = 0x00; out[2] = 0x02; out[3] = 0x00
        System.arraycopy(binBytes, 0, out, 4, 4) // "HTFW"
        val f4 = (binBytes[4].toInt() and 0xFF) or ((binBytes[5].toInt() and 0xFF) shl 8)
        val f6 = (binBytes[6].toInt() and 0xFF) or ((binBytes[7].toInt() and 0xFF) shl 8)
        putLeU32(out, 8, f4.toLong())
        putLeU32(out, 12, f6.toLong())
        System.arraycopy(binBytes, 8, out, 16, 4)
        System.arraycopy(binBytes, 12, out, 20, 16) // 16-byte device name
        System.arraycopy(binBytes, 28, out, 36, 4)
        var pos = 40
        for (i in 32 until 36) {
            val v = binBytes[i].toInt() and 0xFF
            out[pos++] = (v and 0xFF).toByte()
            out[pos++] = 0
        }
        System.arraycopy(binBytes, 36, out, 48, 4) // decompressed_size
        System.arraycopy(binBytes, 40, out, 52, 16)
        out
    }

    /** Builds the 28-byte Mode 2 `0x00020` (`sub=1`) region-spec payload. */
    fun buildMode2RegionSpec(
        kind: Int,
        crc16Expected: Int,
        pad: Int,
        loadAddr: Long,
        dataLen: Int,
    ): ByteArray {
        val blockSize = MODE2_FW_BLOCK_SIZE
        val blocks = (dataLen + blockSize - 1) / blockSize
        val out = ByteArray(28)
        out[0] = 0x20; out[1] = 0x00; out[2] = 0x02; out[3] = 0x00
        out[4] = (kind and 0xFF).toByte()
        out[5] = ((kind ushr 8) and 0xFF).toByte()
        // Big-endian raw field matching `src/protocol.rs::build_mode2_region_spec`
        out[6] = ((crc16Expected ushr 8) and 0xFF).toByte()
        out[7] = (crc16Expected and 0xFF).toByte()
        out[8] = (pad and 0xFF).toByte()
        out[9] = ((pad ushr 8) and 0xFF).toByte()
        out[10] = 0
        out[11] = 0
        putLeU32(out, 12, loadAddr)
        putLeU32(out, 16, dataLen.toLong())
        putLeU32(out, 20, blockSize.toLong())
        putLeU32(out, 24, blocks.toLong())
        return out
    }

    /** Builds a Mode 2 `0x00030` (`sub=1`) 4 KiB flash-block payload. */
    fun buildMode2FwBlock(blockIdx1Based: Int, chunk: ByteArray): ByteArray {
        val out = ByteArray(8 + chunk.size)
        out[0] = 0x30; out[1] = 0x00
        out[2] = 0x02; out[3] = 0x00
        out[4] = (blockIdx1Based and 0xFF).toByte()
        out[5] = ((blockIdx1Based ushr 8) and 0xFF).toByte()
        out[6] = (chunk.size and 0xFF).toByte()
        out[7] = ((chunk.size ushr 8) and 0xFF).toByte()
        System.arraycopy(chunk, 0, out, 8, chunk.size)
        return out
    }

    /** Validates a Mode 2 bootloader reply (`0x09`/`0x08`/`0x03`, `0x0C`/`0x0D` NAK, `body[4] == 0`). */
    fun validateMode2StepReply(
        step: String,
        expectedCmd: Int,
        reply: RxEvent.Packet?,
        requirePacket: Boolean,
    ): Result<Unit> = runCatching {
        if (reply == null) {
            if (requirePacket) error("Bootloader rejected $step (0x%05x): no reply".format(expectedCmd))
            return@runCatching
        }
        if (reply.cmd != expectedCmd) {
            error("Bootloader rejected $step (0x%05x): unexpected cmd 0x%05x".format(expectedCmd, reply.cmd))
        }
        if ((reply.sub and 0x0C) == 0x0C) {
            error("Bootloader rejected $step (0x%05x): status 0x%02X (NAK)".format(expectedCmd, reply.sub))
        }
        when (reply.sub) {
            ProtocolConst.MODE2_REPLY_SUB_ACK_OK,
            ProtocolConst.MODE2_REPLY_SUB_ACK_OK_SUB0 -> {
                if (reply.body.size >= 5 && reply.body[4].toInt() != 0) {
                    error("Bootloader rejected $step (0x%05x): status ${reply.body[4].toInt() and 0xFF}".format(expectedCmd))
                }
            }
            ProtocolConst.MODE2_REPLY_SUB_DATA_OK -> {
                if (reply.body.size >= 5) {
                    val status = reply.body[4].toInt() and 0xFF
                    if (status != 0) {
                        error("Bootloader rejected $step (0x%05x): status $status".format(expectedCmd))
                    }
                } else if (reply.body.isNotEmpty()) {
                    error("Bootloader rejected $step (0x%05x): short reply (${reply.body.size}B)".format(expectedCmd))
                }
            }
            else -> error("Bootloader rejected $step (0x%05x): status ${reply.sub}".format(expectedCmd))
        }
    }

    suspend fun flashOverUsbOtg(
        transport: UsbMidiTransport,
        binBytes: ByteArray,
        onProgress: (Float, String) -> Unit,
    ): Result<String> {
        onProgress(0.01f, "Verifying firmware safety & CRC-16...")
        val pkg = verifyFirmwarePackage(binBytes).getOrElse { return Result.failure(it) }
        return if (transport.isBootloaderMode) {
            flashBootloaderMode2(transport, pkg, onProgress)
        } else {
            flashAppModeBulk(transport, pkg, onProgress)
        }
    }

    private suspend fun flashAppModeBulk(
        transport: UsbMidiTransport,
        pkg: VerifiedHtfwPackage,
        onProgress: (Float, String) -> Unit,
    ): Result<String> {
        val totalKiB = (pkg.appRegion.size + 1023) / 1024
        onProgress(0.04f, "Erasing & staging ${totalKiB} KiB over USB-C OTG...")
        val bulkRes = transport.fastBulkTransfer(BulkTarget.OTA_APP, 0, pkg.appRegion) { pct, msg ->
            onProgress(pct.coerceIn(0.04f, 0.98f), msg)
        }
        bulkRes.getOrElse { err ->
            // Attempt reboot into USB Bootloader Mode 2 (0x0187) for stock or unresponsive App Mode units.
            runCatching {
                val headPayload = buildMode2FwHead(pkg.rawBin).getOrNull()
                if (headPayload != null) {
                    transport.exchangeRawPacket(0, ProtocolConst.CMD_MODE2_FW_HEAD, headPayload, expectReply = false, timeoutMs = 400)
                }
            }
            return Result.failure(
                IllegalStateException("App-mode OTA failed (${err.message}). Reboot command sent — if GP-150 enters USB Bootloader Mode, tap USB-C OTG and flash again."),
            )
        }
        onProgress(0.99f, "Verifying CRC & rebooting GP-150...")
        val rebootReq = byteArrayOf(
            BulkConst.OP_REBOOT,
            REBOOT_MAGIC_0.toByte(),
            REBOOT_MAGIC_1.toByte(),
            REBOOT_MAGIC_2.toByte(),
            REBOOT_MAGIC_3.toByte(),
        )
        runCatching {
            transport.exchangeRawPacket(3, ProtocolConst.CMD_CUSTOM_BULK_XFER, rebootReq, expectReply = false, timeoutMs = 400)
        }
        return Result.success(pkg.version)
    }

    private suspend fun flashBootloaderMode2(
        transport: UsbMidiTransport,
        pkg: VerifiedHtfwPackage,
        onProgress: (Float, String) -> Unit,
    ): Result<String> {
        val headPayload = buildMode2FwHead(pkg.rawBin).getOrElse { return Result.failure(it) }
        onProgress(0.02f, "Mode 2 bootloader handshake (SYN/SYN-ACK)...")
        val hsDiag = transport.mode2Handshake(1200)

        onProgress(0.03f, "Sending HTFW header (0x00070)...")
        suspend fun sendHeadOnce(): Result<Unit> {
            val res = transport.exchangeMode2Step(0, ProtocolConst.CMD_MODE2_FW_HEAD, headPayload, expectReply = false, timeoutMs = 5000)
            if (res.rejectedNack) {
                return Result.failure(IllegalStateException("Bootloader NACKed header (0x00070): ${res.diagHex}"))
            }
            if (!res.acked && res.packet == null) {
                return Result.failure(IllegalStateException("Bootloader rejected header (0x00070): no reply ($hsDiag | ${res.diagHex})"))
            }
            return validateMode2StepReply("header", ProtocolConst.CMD_MODE2_FW_HEAD, res.packet, requirePacket = false)
        }
        val firstHead = sendHeadOnce()
        if (firstHead.isFailure) {
            // Clear any stale aborted bootloader update state and retry header once cleanly.
            runCatching {
                transport.exchangeMode2Step(0, ProtocolConst.CMD_MODE2_FW_CLOSE, byteArrayOf(0x40, 0x00, 0x02, 0x00), expectReply = false, timeoutMs = 400)
            }
            delay(150L)
            transport.mode2Handshake(800)
            onProgress(0.035f, "Retrying HTFW header (0x00070)...")
            sendHeadOnce().getOrElse { return Result.failure(firstHead.exceptionOrNull() ?: it) }
        }

        val regions = pkg.regions.ifEmpty {
            listOf(HtfwRegion(0, HtfwValidator.crc16Modbus(pkg.appRegion), 0xFF, 0x62, 0x0003_8000L, pkg.appRegion))
        }
        val totalBytes = regions.sumOf { it.data.size }.coerceAtLeast(1)
        val totalKiB = (totalBytes + 1023) / 1024
        var sentBytes = 0
        val startMs = System.currentTimeMillis()

        for ((ri, r) in regions.withIndex()) {
            val stepRes = runCatching {
                onProgress(
                    0.05f + 0.90f * (sentBytes.toFloat() / totalBytes),
                    "Erasing region ${ri + 1}/${regions.size} (kind 0x%02X @ 0x%08X)...".format(r.kind, r.loadAddr),
                )
                val spec = buildMode2RegionSpec(r.kind, r.crc16Expected, r.pad, r.loadAddr, r.data.size)
                val specRes = transport.exchangeMode2Step(1, ProtocolConst.CMD_MODE2_FW_SPEC, spec, expectReply = true, timeoutMs = 15_000)
                if (specRes.rejectedNack) error("Bootloader NACKed region ${ri + 1} spec: ${specRes.diagHex}")
                validateMode2StepReply("region ${ri + 1} erase/spec", ProtocolConst.CMD_MODE2_FW_SPEC, specRes.packet, requirePacket = true)
                    .getOrElse { err -> error("${err.message} (${specRes.diagHex})") }

                val regBlocks = (r.data.size + MODE2_FW_BLOCK_SIZE - 1) / MODE2_FW_BLOCK_SIZE
                var offset = 0
                var bi = 0
                val blockWriteStartMs = System.currentTimeMillis()
                while (offset < r.data.size) {
                    val end = minOf(offset + MODE2_FW_BLOCK_SIZE, r.data.size)
                    val chunk = r.data.copyOfRange(offset, end)
                    val blockPayload = buildMode2FwBlock(bi + 1, chunk)
                    var blockReply: RxEvent.Packet? = null
                    var lastErr: Throwable? = null
                    for (attempt in 0 until 3) {
                        if (attempt > 0) delay(50L)
                        val rRes = transport.exchangeMode2Step(1, ProtocolConst.CMD_MODE2_FW_BLOCK, blockPayload, expectReply = true, timeoutMs = 8000)
                        val vRes = if (rRes.rejectedNack) {
                            Result.failure(IllegalStateException("Bootloader NACKed block ${bi + 1}/$regBlocks (${rRes.diagHex})"))
                        } else {
                            validateMode2StepReply(
                                "region ${ri + 1} block ${bi + 1}/$regBlocks",
                                ProtocolConst.CMD_MODE2_FW_BLOCK,
                                rRes.packet,
                                requirePacket = true,
                            ).recoverCatching { err -> throw IllegalStateException("${err.message} (${rRes.diagHex})") }
                        }
                        if (vRes.isSuccess) {
                            blockReply = rRes.packet
                            lastErr = null
                            break
                        } else {
                            lastErr = vRes.exceptionOrNull()
                        }
                    }
                    if (lastErr != null && blockReply == null) throw lastErr

                    sentBytes += chunk.size
                    offset = end
                    bi++
                    val elapsedSec = ((System.currentTimeMillis() - startMs).coerceAtLeast(1L)) / 1000f
                    val kbPerSec = (sentBytes / 1024f) / elapsedSec
                    val writtenKiB = sentBytes / 1024
                    onProgress(
                        0.05f + 0.90f * (sentBytes.toFloat() / totalBytes),
                        "Writing $writtenKiB / $totalKiB KiB (%.0f KB/s)...".format(kbPerSec),
                    )
                }

                val totalRegWriteMs = System.currentTimeMillis() - blockWriteStartMs
                if (regBlocks >= 4 && totalRegWriteMs < 18L) {
                    error("SPI NOR write-protect suspected: $regBlocks x 4 KiB blocks acknowledged in ${totalRegWriteMs}ms (<18ms minimum erase/program time).")
                }
                onProgress(0.96f, "Verifying CRC on region ${ri + 1}/${regions.size}...")
                val verifyRes = transport.exchangeMode2Step(
                    1,
                    ProtocolConst.CMD_MODE2_FW_VERIFY,
                    byteArrayOf(0x50, 0x00, 0x02, 0x00),
                    expectReply = true,
                    timeoutMs = 10_000,
                )
                validateMode2StepReply("region ${ri + 1} verify", ProtocolConst.CMD_MODE2_FW_VERIFY, verifyRes.packet, requirePacket = true)
                    .getOrElse { err -> error("${err.message} (${verifyRes.diagHex})") }
            }

            if (stepRes.isFailure) {
                runCatching {
                    transport.exchangeMode2Step(0, ProtocolConst.CMD_MODE2_FW_CLOSE, byteArrayOf(0x40, 0x00, 0x02, 0x00), expectReply = false, timeoutMs = 500)
                }
                return Result.failure(stepRes.exceptionOrNull() ?: IllegalStateException("Mode 2 flash failed"))
            }
        }

        onProgress(0.99f, "Rebooting GP-150...")
        runCatching {
            transport.exchangeMode2Step(0, ProtocolConst.CMD_MODE2_FW_FINISH, byteArrayOf(0x60, 0x00, 0x02, 0x00), expectReply = false, timeoutMs = 1500)
        }
        return Result.success(pkg.version)
    }
}
