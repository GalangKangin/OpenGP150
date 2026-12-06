// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BulkTransferTest {
    private class SimulatedBulkDevice(
        private val dataLen: Int,
        private val dropFirstFinalNotify: Boolean = false,
    ) : BulkLinkAdapter {
        override val transportLabel: String = "BLE"
        private val stage = ByteArray(dataLen)
        private var confirmed = 0
        private var state = BulkState.IDLE
        private var error = BulkError.NONE
        private var pct = 0
        private var target = BulkTarget.CAB_IR
        private var expectedCrc = 0L
        private var dropChunkOnce = true
        private var notifyCount = 0

        override suspend fun sendCommandAndWaitStatus(payload: ByteArray, timeoutMs: Long): BulkStatus? {
            return when (payload[0]) {
                BulkConst.OP_START -> {
                    target = BulkTarget.fromWire(payload[1].toInt() and 0xFF)
                    expectedCrc = leU32(payload, 8)
                    state = BulkState.RECEIVING
                    error = BulkError.NONE
                    BulkStatus(state, error, 0, target, confirmed.toLong(), dataLen.toLong())
                }
                BulkConst.OP_CHUNK -> handleChunk(payload)
                BulkConst.OP_COMMIT -> {
                    if (confirmed != dataLen) {
                        state = BulkState.ERROR
                        error = BulkError.INCOMPLETE
                    } else if (crc32Ieee(stage) != expectedCrc) {
                        state = BulkState.ERROR
                        error = BulkError.CRC_MISMATCH
                    } else {
                        state = BulkState.FLASHING
                        pct = 92
                    }
                    BulkStatus(state, error, pct, target, confirmed.toLong(), dataLen.toLong())
                }
                BulkConst.OP_STATUS -> {
                    if (state == BulkState.FLASHING) {
                        state = BulkState.DONE
                        pct = 100
                    }
                    BulkStatus(state, error, pct, target, confirmed.toLong(), dataLen.toLong())
                }
                else -> BulkStatus(state, error, pct, target, confirmed.toLong(), dataLen.toLong())
            }
        }

        override suspend fun sendChunkFireAndForget(payload: ByteArray): Boolean {
            // Simulate dropping chunk #1 once to trigger out-of-order rewind & retry
            val off = leU32(payload, 2).toInt()
            if (dropChunkOnce && off == BulkConst.CHUNK_SIZE) {
                dropChunkOnce = false
                return true
            }
            handleChunk(payload)
            return true
        }

        private fun handleChunk(payload: ByteArray): BulkStatus {
            val off = leU32(payload, 2).toInt()
            val chunkLen = payload.size - 6
            if (off == confirmed && off + chunkLen <= dataLen) {
                System.arraycopy(payload, 6, stage, off, chunkLen)
                confirmed += chunkLen
                pct = ((confirmed * 90L) / dataLen).toInt()
            }
            return BulkStatus(state, error, pct, target, confirmed.toLong(), dataLen.toLong())
        }

        override suspend fun waitStatusUpdate(timeoutMs: Long): BulkStatus? {
            notifyCount++
            if (dropFirstFinalNotify && notifyCount == 1) {
                // Drop final notification over RF so BulkTransferRunner must recover via OP_STATUS poll!
                return null
            }
            state = BulkState.DONE
            pct = 100
            return BulkStatus(state, error, pct, target, confirmed.toLong(), dataLen.toLong())
        }
    }

    @Test
    fun droppedChunkRewindsAndDroppedFinalNotifyRecoversViaPoll() = runBlocking {
        val data = ByteArray(1024) { (it * 7 + 3).toByte() }
        val dev = SimulatedBulkDevice(data.size, dropFirstFinalNotify = true)
        var maxPct = 0f
        val res = BulkTransferRunner.run(dev, BulkTarget.NAM, 1, data) { p, _ ->
            if (p > maxPct) maxPct = p
        }
        assertTrue("expected success after chunk rewind + status poll recovery", res.isSuccess)
        val st = res.getOrThrow()
        assertEquals(BulkState.DONE, st.state)
        assertEquals(data.size.toLong(), st.confirmedOffset)
        assertEquals(1.0f, maxPct, 1e-4f)
    }

    @Test
    fun unsafeFirmwareImageRejectedBeforeSendingByteZero() {
        val badMagic = ByteArray(128) { 0 }
        val res = HtfwValidator.validateAndExtractApp0x62(badMagic)
        assertTrue(res.isFailure)
        assertTrue(res.exceptionOrNull()!!.message!!.contains("Unsafe firmware image"))
    }

    @Test
    fun bulkStatusDecodesLowBatteryErrorMessage() {
        val raw = BulkStatus(
            state = BulkState.ERROR,
            error = BulkError.LOW_BATTERY,
            progressPct = 0,
            target = BulkTarget.OTA_APP,
            confirmedOffset = 0,
            totalLen = 4096,
        ).encode()
        val dec = BulkStatus.decode(raw)!!
        assertEquals(BulkState.ERROR, dec.state)
        assertEquals(BulkError.LOW_BATTERY, dec.error)
        assertFalse(dec.error.message.isBlank())
        assertTrue(dec.error.message.contains("25%"))
    }
}
