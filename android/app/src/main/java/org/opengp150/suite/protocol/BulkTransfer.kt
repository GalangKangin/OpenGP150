// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import java.io.ByteArrayOutputStream
import kotlinx.coroutines.delay

object BulkConst {
    const val OP_START: Byte = 0x01
    const val OP_CHUNK: Byte = 0x02
    const val OP_COMMIT: Byte = 0x03
    const val OP_STATUS: Byte = 0x04
    const val OP_ABORT: Byte = 0x05
    const val OP_REBOOT: Byte = 0x06

    const val CHUNK_SIZE = 96
    const val BLE_CHUNK_SIZE = 80
    const val BLE_RETRY_CHUNK_SIZE = 64
    const val WINDOW_CHUNKS = 4
    const val BLE_WINDOW_CHUNKS = 2
    const val MAX_WINDOW_RETRIES = 5
    const val BLE_MAX_WINDOW_RETRIES = 12
    const val BLE_RETRY_BACKOFF_BASE_MS = 80L
    const val BLE_RETRY_BACKOFF_MAX_MS = 320L
    const val COMMIT_WATCHDOG_MS = 30_000L
    const val STATUS_POLL_INTERVAL_MS = 1_500L
}

enum class BulkTarget(val wire: Int) {
    CAB_IR(0),
    NAM(1),
    OTA_APP(2),
    USER_FX(3);

    companion object {
        fun fromWire(v: Int): BulkTarget = entries.firstOrNull { it.wire == v } ?: CAB_IR
    }
}

enum class BulkState(val wire: Int) {
    IDLE(0),
    RECEIVING(1),
    VERIFYING(2),
    FLASHING(3),
    READY_TO_REBOOT(4),
    DONE(5),
    ERROR(6);

    companion object {
        fun fromWire(v: Int): BulkState = entries.firstOrNull { it.wire == v } ?: IDLE
    }
}

enum class BulkError(val wire: Int, val message: String) {
    NONE(0, "OK"),
    INVALID_ARGS(1, "Invalid transfer parameters or slot out of range"),
    LOW_BATTERY(2, "Low battery (< 25%) while unplugged — connect USB power or charge GP-150"),
    CRC_MISMATCH(3, "CRC-32 integrity check failed — transfer corrupted"),
    INVALID_IMAGE(4, "Unsafe or malformed firmware image rejected"),
    INCOMPLETE(5, "Incomplete transfer — missing chunks before commit"),
    FLASH_WRITE_FAILED(6, "SPI NOR flash erase/program failed"),
    FLASH_VERIFY_FAILED(7, "SPI NOR flash readback verification error"),
    BUSY(8, "Another bulk transfer or flash commit is already active");

    companion object {
        fun fromWire(v: Int): BulkError = entries.firstOrNull { it.wire == v } ?: INVALID_ARGS
    }
}

data class BulkStatus(
    val state: BulkState,
    val error: BulkError,
    val progressPct: Int,
    val target: BulkTarget,
    val confirmedOffset: Long,
    val totalLen: Long,
) {
    fun encode(): ByteArray {
        val out = ByteArray(WIRE_LEN)
        out[0] = state.wire.toByte()
        out[1] = error.wire.toByte()
        out[2] = progressPct.coerceIn(0, 100).toByte()
        out[3] = target.wire.toByte()
        putLeU32(out, 4, confirmedOffset)
        putLeU32(out, 8, totalLen)
        return out
    }

    companion object {
        const val WIRE_LEN = 12

        fun decode(bytes: ByteArray): BulkStatus? {
            if (bytes.size < WIRE_LEN) return null
            return BulkStatus(
                state = BulkState.fromWire(bytes[0].toInt() and 0xFF),
                error = BulkError.fromWire(bytes[1].toInt() and 0xFF),
                progressPct = (bytes[2].toInt() and 0xFF).coerceIn(0, 100),
                target = BulkTarget.fromWire(bytes[3].toInt() and 0xFF),
                confirmedOffset = leU32(bytes, 4),
                totalLen = leU32(bytes, 8),
            )
        }
    }
}

fun putLeU32(buf: ByteArray, off: Int, value: Long) {
    buf[off] = (value and 0xFF).toByte()
    buf[off + 1] = ((value ushr 8) and 0xFF).toByte()
    buf[off + 2] = ((value ushr 16) and 0xFF).toByte()
    buf[off + 3] = ((value ushr 24) and 0xFF).toByte()
}

fun crc32Ieee(data: ByteArray): Long {
    var crc = 0xFFFF_FFFFL
    for (b in data) {
        crc = crc xor (b.toLong() and 0xFFL)
        for (bit in 0 until 8) {
            val mask = if ((crc and 1L) != 0L) 0xEDB8_8320L else 0L
            crc = (crc ushr 1) xor mask
        }
    }
    return crc xor 0xFFFF_FFFFL
}

interface BulkLinkAdapter {
    val transportLabel: String
    suspend fun sendCommandAndWaitStatus(payload: ByteArray, timeoutMs: Long): BulkStatus?
    suspend fun sendChunkFireAndForget(payload: ByteArray): Boolean
    suspend fun waitStatusUpdate(timeoutMs: Long): BulkStatus?
}

object BulkTransferRunner {
    suspend fun run(
        adapter: BulkLinkAdapter,
        target: BulkTarget,
        slot: Int,
        data: ByteArray,
        windowChunks: Int = BulkConst.WINDOW_CHUNKS,
        interChunkDelayMs: Long = 4L,
        isBle: Boolean = false,
        onProgress: (Float, String) -> Unit,
    ): Result<BulkStatus> {
        val maxRetries = if (isBle) BulkConst.BLE_MAX_WINDOW_RETRIES else BulkConst.MAX_WINDOW_RETRIES
        var activeChunkSize = if (isBle) BulkConst.BLE_CHUNK_SIZE else BulkConst.CHUNK_SIZE
        var activeWindowChunks = if (isBle) windowChunks.coerceIn(1, BulkConst.BLE_WINDOW_CHUNKS) else windowChunks.coerceAtLeast(1)
        val crc32 = crc32Ieee(data)
        val startReq = ByteArray(12)
        startReq[0] = BulkConst.OP_START
        startReq[1] = target.wire.toByte()
        startReq[2] = (slot and 0xFF).toByte()
        startReq[3] = ((slot ushr 8) and 0xFF).toByte()
        putLeU32(startReq, 4, data.size.toLong())
        putLeU32(startReq, 8, crc32)

        var st = adapter.sendCommandAndWaitStatus(startReq, 3000L)
            ?: return Result.failure(IllegalStateException("GP-150 did not respond to bulk START (0x330E6)"))
        if (st.state == BulkState.ERROR) {
            return Result.failure(IllegalStateException(st.error.message))
        }

        var offset = st.confirmedOffset.toInt().coerceIn(0, data.size)
        if (offset > 0) {
            onProgress(
                0.05f + 0.85f * (offset.toFloat() / data.size.coerceAtLeast(1)),
                "Resuming ${adapter.transportLabel} transfer at $offset/${data.size} B...",
            )
        }

        var windowRetries = 0
        val streamStartMs = System.currentTimeMillis()
        while (offset < data.size) {
            val winStart = offset
            var cursor = winStart
            var sentInWin = 0
            var winStatus: BulkStatus? = null
            var txBroken = false

            while (cursor < data.size && sentInWin < activeWindowChunks) {
                val end = (cursor + activeChunkSize).coerceAtMost(data.size)
                val isWinEnd = end == data.size || sentInWin + 1 == activeWindowChunks
                val chunkPayload = ByteArray(6 + (end - cursor))
                chunkPayload[0] = BulkConst.OP_CHUNK
                chunkPayload[1] = if (isWinEnd) 1 else 0
                putLeU32(chunkPayload, 2, cursor.toLong())
                System.arraycopy(data, cursor, chunkPayload, 6, end - cursor)

                if (isWinEnd) {
                    winStatus = adapter.sendCommandAndWaitStatus(chunkPayload, 2500L)
                        ?: adapter.sendCommandAndWaitStatus(byteArrayOf(BulkConst.OP_STATUS), 1500L)
                } else {
                    if (!adapter.sendChunkFireAndForget(chunkPayload)) {
                        txBroken = true
                        break
                    }
                    if (interChunkDelayMs > 0L) delay(interChunkDelayMs)
                }
                cursor = end
                sentInWin++
            }

            if (txBroken && winStatus == null) {
                winStatus = adapter.sendCommandAndWaitStatus(byteArrayOf(BulkConst.OP_STATUS), 1500L)
            }

            if (winStatus == null) {
                windowRetries++
                if (isBle) {
                    activeChunkSize = BulkConst.BLE_RETRY_CHUNK_SIZE
                    activeWindowChunks = 1
                }
                if (windowRetries > maxRetries) {
                    adapter.sendCommandAndWaitStatus(byteArrayOf(BulkConst.OP_ABORT), 800L)
                    return Result.failure(
                        IllegalStateException(
                            "${adapter.transportLabel} link dropped at $offset/${data.size} B — tap Retry to resume",
                        ),
                    )
                }
                if (isBle) {
                    val backoffMs = minOf(
                        BulkConst.BLE_RETRY_BACKOFF_MAX_MS,
                        BulkConst.BLE_RETRY_BACKOFF_BASE_MS shl minOf(windowRetries - 1, 2),
                    )
                    delay(backoffMs)
                }
                continue
            }
            st = winStatus
            if (st.state == BulkState.ERROR) {
                adapter.sendCommandAndWaitStatus(byteArrayOf(BulkConst.OP_ABORT), 800L)
                return Result.failure(IllegalStateException(st.error.message))
            }

            val confirmed = st.confirmedOffset.toInt().coerceIn(0, data.size)
            if (confirmed > winStart) {
                offset = confirmed
                windowRetries = 0
                val frac = offset.toFloat() / data.size.coerceAtLeast(1)
                val elapsedSec = ((System.currentTimeMillis() - streamStartMs).coerceAtLeast(1L)) / 1000f
                val kbPerSec = (offset / 1024f) / elapsedSec
                onProgress(
                    0.05f + 0.85f * frac,
                    "Writing ${offset / 1024} / ${data.size / 1024} KiB via ${adapter.transportLabel} (%.0f KB/s)...".format(kbPerSec),
                )
            } else {
                offset = confirmed
                windowRetries++
                if (isBle) {
                    activeChunkSize = BulkConst.BLE_RETRY_CHUNK_SIZE
                    activeWindowChunks = 1
                }
                if (windowRetries > maxRetries) {
                    adapter.sendCommandAndWaitStatus(byteArrayOf(BulkConst.OP_ABORT), 800L)
                    return Result.failure(
                        IllegalStateException(
                            "${adapter.transportLabel} chunk loss at $offset/${data.size} B after $maxRetries retries",
                        ),
                    )
                }
                if (isBle) {
                    val backoffMs = minOf(
                        BulkConst.BLE_RETRY_BACKOFF_MAX_MS,
                        BulkConst.BLE_RETRY_BACKOFF_BASE_MS shl minOf(windowRetries - 1, 2),
                    )
                    delay(backoffMs)
                }
            }
        }

        onProgress(0.91f, "Verifying staged CRC-32 & committing to flash...")
        st = adapter.sendCommandAndWaitStatus(byteArrayOf(BulkConst.OP_COMMIT), 4000L)
            ?: return Result.failure(IllegalStateException("Timed out waiting for COMMIT response"))
        if (st.state == BulkState.ERROR) {
            return Result.failure(IllegalStateException(st.error.message))
        }
        if (st.state == BulkState.DONE || st.state == BulkState.READY_TO_REBOOT) {
            onProgress(1.0f, "Committed & verified in flash.")
            return Result.success(st)
        }

        var lastProgressAt = System.currentTimeMillis()
        var lastPollAt = System.currentTimeMillis()
        while (System.currentTimeMillis() - lastProgressAt < BulkConst.COMMIT_WATCHDOG_MS) {
            val pct = (st.progressPct / 100f).coerceIn(0.92f, 0.99f)
            onProgress(pct, "Committing to flash (${st.progressPct}%)...")

            val upd = adapter.waitStatusUpdate(500L)
            val now = System.currentTimeMillis()
            if (upd != null) {
                st = upd
                lastProgressAt = now
            } else if (now - lastPollAt >= BulkConst.STATUS_POLL_INTERVAL_MS) {
                lastPollAt = now
                val polled = adapter.sendCommandAndWaitStatus(byteArrayOf(BulkConst.OP_STATUS), 1500L)
                if (polled != null) {
                    st = polled
                    lastProgressAt = System.currentTimeMillis()
                }
            }

            if (st.state == BulkState.ERROR) {
                return Result.failure(IllegalStateException(st.error.message))
            }
            if (st.state == BulkState.DONE || st.state == BulkState.READY_TO_REBOOT) {
                onProgress(1.0f, "Committed & verified in flash.")
                return Result.success(st)
            }
        }
        return Result.failure(IllegalStateException(BulkError.FLASH_WRITE_FAILED.message))
    }
}

/**
 * Pure-Kotlin HTFW `.bin` preflight safety validator matching `--verify-fw` rules in `src/firmware.rs`:
 * verifies HTFW header CRC-16, LZO1X decompression, per-region CRC-16, device_name == "GP-150",
 * Region 0x62 @ 0x0003_8000, `0xFF*8` CRT0 prefix, ITCM <= 224 KiB, and Cortex-M7 vectors.
 */
data class HtfwRegion(
    val index: Int,
    val crc16Expected: Int,
    val pad: Int,
    val kind: Int,
    val loadAddr: Long,
    val data: ByteArray,
)

data class FwBuildIdentity(
    val buildId: Long,
    val gitHash: String?,
    val versionStr: String?,
)

data class VerifiedHtfwPackage(
    val deviceName: String,
    val version: String,
    val regions: List<HtfwRegion>,
    val appRegion: ByteArray,
    val rawBin: ByteArray,
    val buildIdentity: FwBuildIdentity? = null,
)

object HtfwValidator {
    fun crc16Modbus(data: ByteArray, off: Int = 0, len: Int = data.size - off): Int {
        var crc = 0xFFFF
        for (i in off until (off + len)) {
            crc = crc xor (data[i].toInt() and 0xFF)
            for (b in 0 until 8) {
                crc = if ((crc and 1) != 0) (crc ushr 1) xor 0xA001 else crc ushr 1
            }
        }
        return crc and 0xFFFF
    }

    fun lzo1xDecompress(src: ByteArray, expectedLen: Int): ByteArray {
        val out = ByteArrayOutputStream(expectedLen.coerceAtLeast(1024))
        val buf = ArrayList<Byte>(expectedLen.coerceAtLeast(1024))
        var ip = 0
        fun u8(idx: Int): Int = src[idx].toInt() and 0xFF
        fun copyLit(count: Int) {
            for (k in 0 until count) {
                buf.add(src[ip++])
            }
        }
        fun copyMatch(mOff: Int, mLen: Int) {
            var pos = buf.size - mOff
            require(pos >= 0) { "LZO1X match underflow" }
            for (k in 0 until mLen) {
                buf.add(buf[pos++])
            }
        }
        fun readLen(base: Int): Int {
            var v = base
            while (ip < src.size && src[ip].toInt() == 0) {
                v += 255
                ip++
            }
            require(ip < src.size) { "LZO1X truncated length" }
            return v + u8(ip++)
        }

        require(src.isNotEmpty()) { "Empty LZO1X stream" }
        var t = u8(ip)
        var matchNext = false
        if (t > 17) {
            ip++
            t -= 17
            if (t < 4) {
                copyLit(t)
                matchNext = true
            } else {
                copyLit(t)
                val first = u8(ip++)
                if (first < 16) {
                    val mOff = 1 + 0x0800 + (first ushr 2) + (u8(ip++) shl 2)
                    copyMatch(mOff, 3)
                    val tail = first and 3
                    if (tail != 0) {
                        copyLit(tail)
                        matchNext = true
                    }
                } else {
                    t = first
                    // Fall into main loop with t = first
                    var skipRead = true
                    while (true) {
                        if (!skipRead) {
                            t = u8(ip++)
                        }
                        skipRead = false
                        if (t >= 64) {
                            val mOff = 1 + ((t ushr 2) and 7) + (u8(ip++) shl 3)
                            val mLen = (t ushr 5) - 1 + 2
                            copyMatch(mOff, mLen)
                        } else if (t >= 32) {
                            val mLen = (if ((t and 31) != 0) (t and 31) else readLen(31)) + 2
                            val lo = u8(ip++)
                            val hi = u8(ip++)
                            val mOff = 1 + (lo ushr 2) + (hi shl 6)
                            copyMatch(mOff, mLen)
                            val tail = lo and 3
                            if (tail != 0) {
                                copyLit(tail)
                                matchNext = true
                                break
                            }
                            continue
                        } else if (t >= 16) {
                            var mOff = (t and 8) shl 11
                            val mLen = (if ((t and 7) != 0) (t and 7) else readLen(7)) + 2
                            val lo = u8(ip++)
                            val hi = u8(ip++)
                            mOff += (lo ushr 2) + (hi shl 6)
                            if (mOff == 0) {
                                return buf.toByteArray()
                            }
                            copyMatch(mOff + 0x4000, mLen)
                            val tail = lo and 3
                            if (tail != 0) {
                                copyLit(tail)
                                matchNext = true
                                break
                            }
                            continue
                        } else {
                            val mOff = 1 + (t ushr 2) + (u8(ip++) shl 2)
                            copyMatch(mOff, 2)
                        }
                        val prevT = t
                        val tail = prevT and 3
                        if (tail != 0) {
                            copyLit(tail)
                            matchNext = true
                        }
                        break
                    }
                }
            }
        }

        while (ip < src.size) {
            if (!matchNext) {
                t = u8(ip++)
                if (t < 16) {
                    val lit = (if (t != 0) t else readLen(15)) + 3
                    copyLit(lit)
                    continue
                }
            } else {
                matchNext = false
                t = u8(ip++)
            }

            while (true) {
                var tailSource = t
                if (t >= 64) {
                    val mOff = 1 + ((t ushr 2) and 7) + (u8(ip++) shl 3)
                    val mLen = (t ushr 5) - 1 + 2
                    copyMatch(mOff, mLen)
                } else if (t >= 32) {
                    val mLen = (if ((t and 31) != 0) (t and 31) else readLen(31)) + 2
                    val lo = u8(ip++)
                    val hi = u8(ip++)
                    val mOff = 1 + (lo ushr 2) + (hi shl 6)
                    copyMatch(mOff, mLen)
                    tailSource = lo
                } else if (t >= 16) {
                    var mOff = (t and 8) shl 11
                    val mLen = (if ((t and 7) != 0) (t and 7) else readLen(7)) + 2
                    val lo = u8(ip++)
                    val hi = u8(ip++)
                    mOff += (lo ushr 2) + (hi shl 6)
                    if (mOff == 0) {
                        buf.forEach { out.write(it.toInt()) }
                        return out.toByteArray()
                    }
                    copyMatch(mOff + 0x4000, mLen)
                    tailSource = lo
                } else {
                    val mOff = 1 + (t ushr 2) + (u8(ip++) shl 2)
                    copyMatch(mOff, 2)
                }
                val tail = tailSource and 3
                if (tail == 0) {
                    break
                }
                copyLit(tail)
                t = u8(ip++)
                if (t < 16) {
                    val mOff = 1 + (t ushr 2) + (u8(ip++) shl 2)
                    copyMatch(mOff, 3)
                    val nTail = t and 3
                    if (nTail == 0) break
                    copyLit(nTail)
                    t = u8(ip++)
                }
            }
        }
        buf.forEach { out.write(it.toInt()) }
        return out.toByteArray()
    }

    fun verifyAndParsePackage(data: ByteArray): Result<VerifiedHtfwPackage> = runCatching {
        require(data.size >= 0x38) { "Unsafe firmware image: smaller than 56-byte HTFW header" }
        require(
            data[0] == 'H'.code.toByte() &&
                data[1] == 'T'.code.toByte() &&
                data[2] == 'F'.code.toByte() &&
                data[3] == 'W'.code.toByte(),
        ) { "Unsafe firmware image: missing HTFW magic" }

        val hdrCrcExp = ((data[4].toInt() and 0xFF) shl 8) or (data[5].toInt() and 0xFF)
        val hdrCrcAct = crc16Modbus(data, 6, data.size - 6)
        require(hdrCrcExp == hdrCrcAct) {
            "Unsafe firmware image: HTFW header CRC-16 mismatch (0x%04x != 0x%04x)".format(hdrCrcExp, hdrCrcAct)
        }

        val nameBytes = data.copyOfRange(12, 28)
        val nul = nameBytes.indexOf(0).let { if (it < 0) 16 else it }
        val devName = String(nameBytes, 0, nul, Charsets.UTF_8)
        require(devName == "GP-150") { "Unsafe firmware image: device '$devName' != 'GP-150'" }

        val version = if (data[28] == 'V'.code.toByte()) {
            "V${data[29].toInt() and 0xFF}.${data[30].toInt() and 0xFF}.${data[31].toInt() and 0xFF}"
        } else {
            "${data[28].toInt() and 0xFF}.${data[29].toInt() and 0xFF}.${data[30].toInt() and 0xFF}"
        }

        val compFlag = data[0x21].toInt() and 0xFF
        val regionCount = data[0x22].toInt() and 0xFF
        val extraHdr = data[0x23].toInt() and 0xFF
        val decompSize = leU32(data, 0x24).toInt()
        require(regionCount in 1..8) { "Unsafe firmware image: invalid region count $regionCount" }

        val dirBase = 0x38 + extraHdr
        val dirEnd = dirBase + regionCount * 16
        val raw: ByteArray = when (compFlag) {
            1 -> {
                require(data.size >= dirEnd + 4) { "Truncated HTFW region directory" }
                val streamLen = leU32(data, dirEnd).toInt()
                lzo1xDecompress(data.copyOfRange(dirEnd + 4, data.size), maxOf(streamLen, decompSize))
            }
            0 -> {
                require(data.size >= dirEnd) { "Truncated HTFW region directory" }
                data.copyOfRange(dirEnd, data.size)
            }
            else -> error("Unsupported HTFW compression flag: 0x%02x".format(compFlag))
        }

        val parsedRegions = mutableListOf<HtfwRegion>()
        var appRegion: ByteArray? = null
        for (i in 0 until regionCount) {
            val off = dirBase + i * 16
            val rCrcExp = ((data[off].toInt() and 0xFF) shl 8) or (data[off + 1].toInt() and 0xFF)
            val pad = data[off + 2].toInt() and 0xFF
            val kind = data[off + 3].toInt() and 0xFF
            val loadAddr = leU32(data, off + 4)
            val streamOff = leU32(data, off + 8).toInt()
            val payloadLen = leU32(data, off + 12).toInt()
            require(streamOff >= 0 && payloadLen > 0 && streamOff + payloadLen <= raw.size) {
                "Region #$i out of bounds"
            }
            val slice = raw.copyOfRange(streamOff, streamOff + payloadLen)
            val rCrcAct = crc16Modbus(slice)
            require(rCrcExp == rCrcAct) { "Unsafe firmware image: region #$i CRC-16 mismatch" }
            if (kind == 0x64 && (slice.firstOrNull() == '{'.code.toByte() || slice.size < 4096)) {
                error("Unsafe firmware image: region 0x64 collides with stock FX partition")
            }
            if (kind == 0x62) {
                require(loadAddr == 0x0003_8000L) {
                    "Unsafe firmware image: region 0x62 load_addr 0x%08x != 0x00038000".format(loadAddr)
                }
                appRegion = slice
            }
            parsedRegions.add(
                HtfwRegion(
                    index = i,
                    crc16Expected = rCrcExp,
                    pad = pad,
                    kind = kind,
                    loadAddr = loadAddr,
                    data = slice,
                ),
            )
        }

        val app = appRegion ?: error("Unsafe firmware image: missing Region 0x62 @ 0x00038000")
        require(app.size >= 0x28 + 1024) { "Unsafe firmware image: Region 0x62 too small" }
        for (i in 0 until 8) {
            require((app[i].toInt() and 0xFF) == 0xFF) {
                "Unsafe firmware image: missing stock 0xFF*8 CRT0 header prefix"
            }
        }
        val s1Off = leU32(app, 0x10).toInt()
        val s1Len = leU32(app, 0x14).toInt()
        val s1Dst = leU32(app, 0x18)
        val s2Off = leU32(app, 0x1C).toInt()
        val s2Len = leU32(app, 0x20).toInt()
        val s2Dst = leU32(app, 0x24)
        require(
            s1Dst == 0x0000_0000L &&
                s2Dst == 0x8000_0000L &&
                s1Off == 0x0003_8028 &&
                s1Len in 1024..(224 * 1024) &&
                s2Len >= 256 &&
                s2Off == s1Off + s1Len &&
                0x28 + s1Len + s2Len <= app.size,
        ) { "Unsafe firmware image: invalid 0x62 ITCM/SDRAM segment headers" }

        val sp = leU32(app, 0x28)
        val reset = leU32(app, 0x2C)
        require(sp in 0x2000_1000L..0x2000_8000L && (sp and 7L) == 0L) {
            "Unsafe firmware image: invalid Cortex-M7 initial SP 0x%08x".format(sp)
        }
        require((reset and 1L) == 1L && reset in 0x40L until s1Len.toLong()) {
            "Unsafe firmware image: invalid Cortex-M7 reset vector 0x%08x".format(reset)
        }
        var irqs = 0
        val vecLimit = minOf(s1Len, 192 * 4)
        var vecOff = 16 * 4
        while (vecOff + 4 <= vecLimit) {
            val v = leU32(app, 0x28 + vecOff)
            if ((v and 1L) == 1L && v < s1Len.toLong()) irqs++
            vecOff += 4
        }
        require(irqs >= 5) { "Unsafe firmware image: incomplete NVIC vector table ($irqs handlers)" }
        VerifiedHtfwPackage(
            deviceName = devName,
            version = version,
            regions = parsedRegions,
            appRegion = app,
            rawBin = data,
            buildIdentity = scanBuildIdentity(app),
        )
    }

    fun scanBuildIdentity(data: ByteArray): FwBuildIdentity? {
        if (data.size < 48) return null
        val crc32 = java.util.zip.CRC32()
        for (i in 0..data.size - 48) {
            if (data[i] == 'O'.code.toByte() &&
                data[i + 1] == 'G'.code.toByte() &&
                data[i + 2] == 'P'.code.toByte() &&
                data[i + 3] == 'B'.code.toByte() &&
                leU16(data, i + 4) == 1
            ) {
                crc32.reset()
                crc32.update(data, i, 44)
                val expected = leU32(data, i + 44)
                if (crc32.value == expected) {
                    val bid = leU32(data, i + 8)
                    val ghRaw = data.copyOfRange(i + 12, i + 20)
                    val ghNul = ghRaw.indexOf(0).let { if (it < 0) ghRaw.size else it }
                    val gh = String(ghRaw, 0, ghNul, Charsets.UTF_8).trim().ifEmpty { null }
                    val vsRaw = data.copyOfRange(i + 20, i + 44)
                    val vsNul = vsRaw.indexOf(0).let { if (it < 0) vsRaw.size else it }
                    val vs = String(vsRaw, 0, vsNul, Charsets.UTF_8).trim().ifEmpty { null }
                    return FwBuildIdentity(bid, gh, vs)
                }
            }
        }
        return null
    }

    fun validateAndExtractApp0x62(data: ByteArray): Result<ByteArray> =
        verifyAndParsePackage(data).map { it.appRegion }
}
