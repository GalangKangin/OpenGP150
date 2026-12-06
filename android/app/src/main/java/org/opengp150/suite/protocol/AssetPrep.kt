// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.pow
import kotlin.math.roundToInt

/**
 * Pure-Kotlin WAV Cab IR & NAM A2-Lite (`.nam` JSON / `.opnm`) compiler for Android BLE & USB uploads.
 * Produces wire payloads byte-identical to Desktop Suite (`src/model.rs`: `prepare_ir_wav`, `prepare_nam_a2_lite`, `create_import_record`).
 */
object AssetPrep {
    const val IMPORT_RECORD_LEN = 8220
    const val IMPORT_PAYLOAD_MAX = 8192
    const val OPNM_WIRE_LEN = 7680
    const val OPNM_V3_HDR_LEN = 64
    const val A2_LITE_WEIGHT_COUNT = 1871
    const val OPNM_V3_DATA_LEN = OPNM_V3_HDR_LEN + A2_LITE_WEIGHT_COUNT * 4 // 7548

    private val STRIP_EXTS = listOf(".opnm", ".namb", ".nam", ".wav", ".amp")

    fun ieeeCrc32(bytes: ByteArray, from: Int = 0, to: Int = bytes.size): Int {
        var crc = -1
        for (idx in from until to) {
            crc = crc xor (bytes[idx].toInt() and 0xFF)
            repeat(8) {
                crc = if ((crc and 1) != 0) (crc ushr 1) xor -0x12477CE0 else (crc ushr 1)
            }
        }
        return crc.inv()
    }

    fun sanitizeDisplayName48(name: String): ByteArray {
        var trimmed = name.trim()
        val lower = trimmed.lowercase()
        for (ext in STRIP_EXTS) {
            if (lower.endsWith(ext) && trimmed.length > ext.length) {
                trimmed = trimmed.substring(0, trimmed.length - ext.length).trimEnd()
                break
            }
        }
        val clean = trimmed.filter { !it.isISOControl() }
        val raw = clean.toByteArray(Charsets.UTF_8)
        val out = ByteArray(48)
        raw.copyInto(out, 0, 0, raw.size.coerceAtMost(48))
        return out
    }

    fun createImportRecord(isNam: Boolean, slot: Int, name: String, payload: ByteArray): ByteArray {
        require(payload.isNotEmpty() && payload.size <= IMPORT_PAYLOAD_MAX) {
            "Upload payload must be 1..$IMPORT_PAYLOAD_MAX bytes, got ${payload.size}"
        }
        val longBuf = sanitizeDisplayName48(name)
        val safeName = String(longBuf, Charsets.UTF_8).trimEnd('\u0000').trim()
            .ifEmpty { if (isNam) "NAM_${slot + 1}" else "IR_${slot + 1}" }
            .take(15)
        val safeBytes = safeName.toByteArray(Charsets.UTF_8)

        val uploadCmd = if (isNam) ProtocolConst.CMD_UPLOAD_NAM else ProtocolConst.CMD_UPLOAD_CAB
        val tag = if (isNam) 0x1050 else 0x1040

        val out = ByteArray(IMPORT_RECORD_LEN)
        out[0] = (tag and 0xFF).toByte()
        out[1] = ((tag ushr 8) and 0xFF).toByte()
        out[2] = (IMPORT_RECORD_LEN and 0xFF).toByte()
        out[3] = ((IMPORT_RECORD_LEN ushr 8) and 0xFF).toByte()
        val s = slot.coerceIn(0, 9)
        out[4] = (s and 0xFF).toByte()
        out[5] = ((s ushr 8) and 0xFF).toByte()
        out[8] = (uploadCmd and 0xFF).toByte()
        out[9] = 0x10
        out[10] = 0x1C
        out[11] = 0x20
        safeBytes.copyInto(out, 12, 0, safeBytes.size.coerceAtMost(15))
        payload.copyInto(out, 28, 0, payload.size)
        if (28 + payload.size <= 8168) {
            out[8168] = 'N'.code.toByte()
            out[8169] = 'M'.code.toByte()
            out[8170] = '4'.code.toByte()
            out[8171] = '8'.code.toByte()
            longBuf.copyInto(out, 8172, 0, 48)
        }
        return out
    }

    /**
     * Converts a RIFF/WAVE IR (PCM 16/24/32 or IEEE Float32) to 2048 signed 24-bit-scaled i32 LE taps (8192 bytes).
     */
    fun prepareIrWav(wavBytes: ByteArray, targetRate: Int = 48000): Result<ByteArray> = runCatching {
        require(wavBytes.size >= 44 &&
            wavBytes[0] == 'R'.code.toByte() && wavBytes[1] == 'I'.code.toByte() &&
            wavBytes[2] == 'F'.code.toByte() && wavBytes[3] == 'F'.code.toByte() &&
            wavBytes[8] == 'W'.code.toByte() && wavBytes[9] == 'A'.code.toByte() &&
            wavBytes[10] == 'V'.code.toByte() && wavBytes[11] == 'E'.code.toByte()
        ) { "Not a valid RIFF/WAVE file." }

        val bb = ByteBuffer.wrap(wavBytes).order(ByteOrder.LITTLE_ENDIAN)
        var pos = 12
        var audioFmt = 0
        var channels = 0
        var sampleRate = 0
        var bitsPerSample = 0
        var dataOffset = -1
        var dataSize = 0

        while (pos + 8 <= wavBytes.size) {
            val id = String(wavBytes, pos, 4, Charsets.US_ASCII)
            val sz = (bb.getInt(pos + 4).toLong() and 0xFFFF_FFFFL).toInt().coerceAtLeast(0)
            val bodyStart = pos + 8
            val bodyEnd = (bodyStart + sz).coerceAtMost(wavBytes.size)
            if (id == "fmt " && bodyEnd - bodyStart >= 16) {
                audioFmt = bb.getShort(bodyStart).toInt() and 0xFFFF
                channels = bb.getShort(bodyStart + 2).toInt() and 0xFFFF
                sampleRate = bb.getInt(bodyStart + 4)
                bitsPerSample = bb.getShort(bodyStart + 14).toInt() and 0xFFFF
            } else if (id == "data") {
                dataOffset = bodyStart
                dataSize = bodyEnd - bodyStart
            }
            pos = bodyEnd + (sz and 1)
        }

        require(dataOffset >= 0 && channels > 0 && sampleRate > 0) { "WAV file missing valid fmt/data chunks." }
        val bytesPerSample = bitsPerSample / 8
        val frameStride = bytesPerSample * channels
        require(frameStride > 0) { "Invalid WAV bit depth: $bitsPerSample-bit" }

        val frameCount = dataSize / frameStride
        require(frameCount > 0) { "WAV audio data is empty." }

        val mono = DoubleArray(frameCount)
        for (f in 0 until frameCount) {
            val base = dataOffset + f * frameStride
            mono[f] = when {
                audioFmt == 1 && bitsPerSample == 16 -> bb.getShort(base).toDouble() / 32768.0
                audioFmt == 1 && bitsPerSample == 24 -> {
                    val b0 = wavBytes[base].toInt() and 0xFF
                    val b1 = wavBytes[base + 1].toInt() and 0xFF
                    val b2 = wavBytes[base + 2].toInt() // sign-extended
                    ((b2 shl 16) or (b1 shl 8) or b0).toDouble() / 8388608.0
                }
                audioFmt == 1 && bitsPerSample == 32 -> bb.getInt(base).toDouble() / 2147483648.0
                audioFmt == 3 && bitsPerSample == 32 -> bb.getFloat(base).toDouble()
                audioFmt == 3 && bitsPerSample == 64 -> bb.getDouble(base)
                else -> error("Unsupported WAV format=$audioFmt ($bitsPerSample-bit). Use 16/24/32-bit PCM or float32.")
            }
        }

        val resampled = if (sampleRate == targetRate) {
            mono
        } else {
            val ratio = sampleRate.toDouble() / targetRate.toDouble()
            val outLen = (mono.size / ratio).roundToInt().coerceAtLeast(1)
            DoubleArray(outLen) { i ->
                val srcPos = i * ratio
                val idx = floor(srcPos).toInt().coerceIn(0, mono.lastIndex)
                val frac = srcPos - idx
                val s0 = mono[idx]
                val s1 = if (idx + 1 < mono.size) mono[idx + 1] else s0
                s0 + (s1 - s0) * frac
            }
        }

        val samples = DoubleArray(2048)
        val copyN = resampled.size.coerceAtMost(2048)
        resampled.copyInto(samples, 0, 0, copyN)

        var maxAbs = 0.0
        for (v in samples) {
            val a = kotlin.math.abs(v)
            if (a > maxAbs) maxAbs = a
        }
        if (maxAbs > 1.0) {
            val inv = 0.99 / maxAbs
            for (i in samples.indices) samples[i] *= inv
        }
        for (i in 0 until 64) {
            val w = 0.5 * (1.0 + cos(PI * i.toDouble() / 64.0))
            samples[2048 - 64 + i] *= w
        }

        val out = ByteArray(IMPORT_PAYLOAD_MAX)
        val outBb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        for (i in 0 until 2048) {
            val scaled = (samples[i] * 8388608.0).roundToInt().coerceIn(-8388608, 8388607)
            outBb.putInt(i * 4, scaled)
        }
        out
    }

    /**
     * Compiles an `.opnm` binary or official NAM A2-Lite `.nam` JSON (`1871` weights / SlimmableContainer)
     * into a `7680`-byte `OPNM v3` payload ready for `CMD_UPLOAD_NAM`.
     */
    fun prepareNamA2Lite(bytes: ByteArray): Result<ByteArray> = runCatching {
        if (bytes.size >= 4 &&
            bytes[0] == 'O'.code.toByte() && bytes[1] == 'P'.code.toByte() &&
            bytes[2] == 'N'.code.toByte() && bytes[3] == 'M'.code.toByte()
        ) {
            require(bytes.size >= 3520) { "Truncated OPNM file (${bytes.size} bytes)." }
            val out = ByteArray(OPNM_WIRE_LEN)
            bytes.copyInto(out, 0, 0, bytes.size.coerceAtMost(OPNM_WIRE_LEN))
            return@runCatching out
        }

        val text = String(bytes, Charsets.UTF_8)
        val topObj = MiniJson.parseObject(text)
            ?: error("File is neither an .opnm binary nor valid .nam JSON.")

        val root = unwrapA2LiteRoot(topObj)
        @Suppress("UNCHECKED_CAST")
        val weightsList = (root["weights"] as? List<Any?>)
            ?: error("Missing weights array in .nam model.")
        require(weightsList.size == A2_LITE_WEIGHT_COUNT) {
            "Android supports NAM A2-Lite (${A2_LITE_WEIGHT_COUNT} weights) or pre-compiled .opnm files; this model has ${weightsList.size} weights. Export as A2-Lite or convert via Desktop Suite first."
        }

        val weights = FloatArray(A2_LITE_WEIGHT_COUNT) { idx ->
            val v = (weightsList[idx] as? Number)?.toFloat() ?: 0f
            if (v.isFinite()) v else 0f
        }

        val topMeta = topObj["metadata"] as? Map<*, *>
        val rootMeta = root["metadata"] as? Map<*, *>
        val meta = if (rootMeta != null) rootMeta else topMeta

        val inDbu = (meta?.get("input_level_dbu") as? Number)?.toFloat()?.takeIf { it.isFinite() }
        val outDbu = (meta?.get("output_level_dbu") as? Number)?.toFloat()?.takeIf { it.isFinite() }
        val loudness = (meta?.get("loudness") as? Number)?.toFloat()?.takeIf { it.isFinite() }

        val sr = ((root["sample_rate"] as? Number) ?: (topObj["sample_rate"] as? Number))
            ?.toInt()?.coerceAtLeast(8000) ?: 48000

        val cfg = root["config"] as? Map<*, *>
        val head = cfg?.get("head") as? Map<*, *>
        val headDilation = ((head?.get("dilation") as? Number)?.toInt() ?: 1).coerceIn(1, 8)

        val inGain = if (inDbu != null) 10.0.pow(((12f - inDbu) / 20f).toDouble()).toFloat().coerceIn(0.25f, 4f) else 1f
        val outGain = when {
            loudness != null -> 10.0.pow(((-18f - loudness) / 20f).toDouble()).toFloat().coerceIn(0.25f, 4f)
            outDbu != null -> 10.0.pow(((-outDbu) / 20f).toDouble()).toFloat().coerceIn(0.25f, 4f)
            else -> 1f
        }
        val headScale = weights[1870]
        val headBias = weights[1869] * headScale

        var cflags = 0
        if (inDbu != null) cflags = cflags or 1
        if (outDbu != null) cflags = cflags or 2
        if (loudness != null) cflags = cflags or 4

        val out = ByteArray(OPNM_WIRE_LEN)
        val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        out[0] = 'O'.code.toByte(); out[1] = 'P'.code.toByte(); out[2] = 'N'.code.toByte(); out[3] = 'M'.code.toByte()
        bb.putShort(4, 3.toShort()) // OPNM v3 (A2-Lite)
        out[6] = 3
        out[7] = 23
        out[8] = 2 // LeakyRelu
        out[9] = 1 // A2Lite23
        out[10] = headDilation.toByte()
        bb.putInt(12, sr)
        bb.putFloat(16, inGain)
        bb.putFloat(20, outGain)
        bb.putFloat(24, headScale)
        bb.putFloat(28, headBias)
        bb.putFloat(36, inDbu ?: 12f)
        bb.putFloat(40, outDbu ?: 0f)
        bb.putFloat(44, loudness ?: -18f)
        out[48] = cflags.toByte()

        for (i in 0 until A2_LITE_WEIGHT_COUNT) {
            bb.putFloat(OPNM_V3_HDR_LEN + i * 4, weights[i])
        }
        val crc = ieeeCrc32(out, OPNM_V3_HDR_LEN, OPNM_V3_DATA_LEN)
        bb.putInt(32, crc)
        out
    }

    @Suppress("UNCHECKED_CAST")
    private fun unwrapA2LiteRoot(top: Map<String, Any?>): Map<String, Any?> {
        val arch = top["architecture"] as? String ?: ""
        if (arch == "SlimmableContainer") {
            val cfg = top["config"] as? Map<String, Any?>
            val submodels = cfg?.get("submodels") as? List<Any?>
            if (submodels != null) {
                for (entry in submodels) {
                    val em = entry as? Map<String, Any?> ?: continue
                    val m = em["model"] as? Map<String, Any?> ?: continue
                    val w = m["weights"] as? List<*>
                    if (w != null && w.size == A2_LITE_WEIGHT_COUNT) return m
                }
                for (entry in submodels) {
                    val em = entry as? Map<String, Any?> ?: continue
                    val m = em["model"] as? Map<String, Any?> ?: continue
                    if (m["weights"] is List<*>) return m
                }
            }
        }
        return top
    }

    /** Minimal dependency-free JSON parser so `.nam` parsing works identically on Android and JVM tests. */
    private class MiniJson(private val src: String) {
        private var pos = 0

        private fun skipWs() {
            while (pos < src.length && src[pos].isWhitespace()) pos++
        }

        private fun parseValue(): Any? {
            skipWs()
            if (pos >= src.length) error("Unexpected end of JSON")
            return when (val c = src[pos]) {
                '{' -> parseObj()
                '[' -> parseArr()
                '"' -> parseStr()
                't' -> { pos += 4; true }
                'f' -> { pos += 5; false }
                'n' -> { pos += 4; null }
                '-', in '0'..'9' -> parseNum()
                else -> error("Unexpected JSON token '$c' at $pos")
            }
        }

        private fun parseObj(): Map<String, Any?> {
            pos++ // '{'
            val map = LinkedHashMap<String, Any?>()
            skipWs()
            if (pos < src.length && src[pos] == '}') {
                pos++
                return map
            }
            while (pos < src.length) {
                skipWs()
                val k = parseStr()
                skipWs()
                require(pos < src.length && src[pos] == ':') { "Expected ':' at $pos" }
                pos++
                map[k] = parseValue()
                skipWs()
                if (pos < src.length && src[pos] == ',') {
                    pos++
                } else {
                    require(pos < src.length && src[pos] == '}') { "Expected '}' at $pos" }
                    pos++
                    break
                }
            }
            return map
        }

        private fun parseArr(): List<Any?> {
            pos++ // '['
            val list = ArrayList<Any?>()
            skipWs()
            if (pos < src.length && src[pos] == ']') {
                pos++
                return list
            }
            while (pos < src.length) {
                list.add(parseValue())
                skipWs()
                if (pos < src.length && src[pos] == ',') {
                    pos++
                } else {
                    require(pos < src.length && src[pos] == ']') { "Expected ']' at $pos" }
                    pos++
                    break
                }
            }
            return list
        }

        private fun parseStr(): String {
            require(pos < src.length && src[pos] == '"') { "Expected '\"' at $pos" }
            pos++
            val sb = StringBuilder()
            while (pos < src.length) {
                val c = src[pos++]
                if (c == '"') return sb.toString()
                if (c == '\\' && pos < src.length) {
                    val esc = src[pos++]
                    when (esc) {
                        '"', '\\', '/' -> sb.append(esc)
                        'b' -> sb.append('\b')
                        'f' -> sb.append('\u000C')
                        'n' -> sb.append('\n')
                        'r' -> sb.append('\r')
                        't' -> sb.append('\t')
                        'u' -> {
                            val hex = src.substring(pos, (pos + 4).coerceAtMost(src.length))
                            sb.append(hex.toInt(16).toChar())
                            pos += 4
                        }
                        else -> sb.append(esc)
                    }
                } else {
                    sb.append(c)
                }
            }
            error("Unterminated JSON string")
        }

        private fun parseNum(): Number {
            val start = pos
            var isFloat = false
            while (pos < src.length) {
                val c = src[pos]
                if (c in '0'..'9' || c == '-' || c == '+') {
                    pos++
                } else if (c == '.' || c == 'e' || c == 'E') {
                    isFloat = true
                    pos++
                } else {
                    break
                }
            }
            val token = src.substring(start, pos)
            return if (isFloat) {
                token.toDouble()
            } else {
                token.toLongOrNull() ?: token.toDouble()
            }
        }

        companion object {
            fun parseObject(json: String): Map<String, Any?>? =
                runCatching { MiniJson(json).parseValue() as? Map<String, Any?> }.getOrNull()
        }
    }
}
