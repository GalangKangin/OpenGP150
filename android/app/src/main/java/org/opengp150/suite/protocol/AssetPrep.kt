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
    const val CAB_STEREO_IR_TAPS = 960

    private val A2_LITE_DILATIONS = listOf(
        1, 3, 7, 17, 41, 101, 239, 1, 3, 7, 17, 41, 101, 239, 1, 13, 1, 3, 7, 17, 41, 101, 239,
    )
    private val A2_LITE_KERNELS = listOf(
        6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 15, 15, 6, 6, 6, 6, 6, 6, 6,
    )

    data class CabNamSummary(
        val architecture: String,
        val sampleRate: Int,
        val outChannels: Int,
        val taps: Int,
        val isOpnm: Boolean,
    )

    data class SequentialRig(
        val layerCount: Int,
        val stage0Opnm: ByteArray,
        val stage1Cab: ByteArray,
        val stage1Summary: CabNamSummary,
        val stage0Json: String,
        val stage1Json: String,
    )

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
        val maxSlot = if (isNam) BlockCatalog.NAM_BANK - 1 else 9
        val s = slot.coerceIn(0, maxSlot)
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
        require(targetRate in 8_000..192_000) { "Unsupported target sample rate: $targetRate" }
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
            val szLong = bb.getInt(pos + 4).toLong() and 0xFFFF_FFFFL
            val bodyStart = pos + 8
            val bodyEnd = (bodyStart.toLong() + szLong).coerceAtMost(wavBytes.size.toLong()).toInt()
            if (id == "fmt " && bodyEnd - bodyStart >= 16) {
                audioFmt = bb.getShort(bodyStart).toInt() and 0xFFFF
                channels = bb.getShort(bodyStart + 2).toInt() and 0xFFFF
                sampleRate = bb.getInt(bodyStart + 4)
                bitsPerSample = bb.getShort(bodyStart + 14).toInt() and 0xFFFF
            } else if (id == "data") {
                dataOffset = bodyStart
                dataSize = bodyEnd - bodyStart
            }
            val pad = (szLong and 1L).toInt()
            val nextPos = bodyEnd.toLong() + pad
            if (nextPos <= pos.toLong() || nextPos > wavBytes.size.toLong()) break
            pos = nextPos.toInt()
        }

        require(dataOffset >= 0 && channels in 1..64 && sampleRate in 4_000..384_000) {
            "WAV file missing valid fmt/data chunks."
        }
        val bytesPerSample = bitsPerSample / 8
        val frameStride = bytesPerSample * channels
        require(frameStride > 0) { "Invalid WAV bit depth: $bitsPerSample-bit" }

        val frameCount = dataSize / frameStride
        require(frameCount in 1..4_800_000) { "WAV audio data is empty or exceeds safe limit." }

        val mono = DoubleArray(frameCount)
        for (f in 0 until frameCount) {
            val base = dataOffset + f * frameStride
            val s = when {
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
            mono[f] = if (s.isFinite()) s else 0.0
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
    private fun nambCrc32(bytes: ByteArray, totalSize: Int): Int {
        var crc = -1
        for (idx in 0 until totalSize) {
            if (idx in 24..27) continue
            crc = crc xor (bytes[idx].toInt() and 0xFF)
            repeat(8) {
                crc = if ((crc and 1) != 0) (crc ushr 1) xor -0x12477CE0 else (crc ushr 1)
            }
        }
        return crc.inv()
    }

    private fun packA2LiteOpnm(
        weights: FloatArray,
        sr: Int,
        headDilation: Int,
        inDbu: Float?,
        outDbu: Float?,
        loudness: Float?,
    ): ByteArray {
        val inGain = if (inDbu != null) 10.0.pow(((12f - inDbu) / 20f).toDouble()).toFloat().coerceIn(0.0625f, 16f) else 1f
        val outGain = when {
            loudness != null -> 10.0.pow(((-18f - loudness) / 20f).toDouble()).toFloat().coerceIn(0.0625f, 16f)
            outDbu != null -> 10.0.pow(((-outDbu) / 20f).toDouble()).toFloat().coerceIn(0.0625f, 16f)
            else -> 1f
        }
        val headScale = weights[1870]
        require(headScale.isFinite() && headScale != 0f) {
            "A2-Lite head_scale weight must be finite and non-zero."
        }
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
        out[10] = headDilation.coerceIn(1, 8).toByte()
        bb.putInt(12, sr.coerceAtLeast(8000))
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
        return out
    }

    @Suppress("UNCHECKED_CAST")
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

        if (bytes.size >= 102 &&
            bytes[0] == 'B'.code.toByte() && bytes[1] == 'M'.code.toByte() &&
            bytes[2] == 'A'.code.toByte() && bytes[3] == 'N'.code.toByte()
        ) {
            val bb = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
            val ver = bb.getShort(4).toInt() and 0xFFFF
            require(ver == 1) { "Unsupported .namb version $ver." }
            val totalSize = bb.getInt(8)
            val weightsOff = bb.getInt(12)
            val weightCount = bb.getInt(16)
            val storedCrc = bb.getInt(24)
            require(totalSize >= 102 && totalSize <= bytes.size && weightsOff >= 102 && weightsOff.toLong() + weightCount.toLong() * 4L <= totalSize.toLong()) {
                "Truncated .namb file."
            }
            require(nambCrc32(bytes, totalSize) == storedCrc) { "Corrupted .namb CRC32." }
            val metaFlags = bytes[35].toInt() and 0xFF
            val sr = bb.getDouble(36).roundToInt().coerceIn(8000, 192000)
            val loudness = bb.getDouble(44).toFloat().takeIf { (metaFlags and 1) != 0 && it.isFinite() }
            val inDbu = bb.getDouble(52).toFloat().takeIf { (metaFlags and 2) != 0 && it.isFinite() }
            val outDbu = bb.getDouble(60).toFloat().takeIf { (metaFlags and 4) != 0 && it.isFinite() }
            require(bytes[80].toInt() == 3 && bytes[84].toInt() == 1 && bytes[86].toInt() == 1 && bytes[87].toInt() == 0) {
                "Unsupported .namb model shape (expected single WaveNet layer array)."
            }
            val ch = bb.getShort(94).toInt() and 0xFFFF
            val bn = bb.getShort(96).toInt() and 0xFFFF
            val headK = bb.getShort(98).toInt() and 0xFFFF
            val layers = bytes[101].toInt() and 0xFF
            if (weightCount == 12146 && ch == 8 && bn == 8 && headK == 16 && layers == 23) {
                error("Android supports A2-Lite (.namb 3ch x 23L, 1871 weights); distill A2-Full (8ch x 23L) to .opnm via Desktop Suite.")
            }
            require(weightCount == A2_LITE_WEIGHT_COUNT && ch == 3 && bn == 3 && headK == 16 && layers == 23) {
                "Unsupported .namb shape ${ch}ch x ${layers}L ($weightCount weights; expected A2-Lite 3ch x 23L)."
            }
            val weights = FloatArray(A2_LITE_WEIGHT_COUNT) { idx ->
                val v = bb.getFloat(weightsOff + idx * 4)
                require(v.isFinite()) { "Non-finite .namb weight at index $idx." }
                v
            }
            return@runCatching packA2LiteOpnm(weights, sr, 1, inDbu, outDbu, loudness)
        }

        val text = String(bytes, Charsets.UTF_8)
        val topObj = MiniJson.parseObject(text)
            ?: error("File is neither an .opnm binary nor valid .nam JSON.")

        val root = unwrapA2LiteRoot(topObj)
        val leafArch = root["architecture"] as? String ?: ""
        require(leafArch.equals("WaveNet", ignoreCase = true) || leafArch.isEmpty()) {
            "Expected WaveNet architecture for A2-Lite, got '$leafArch'."
        }

        @Suppress("UNCHECKED_CAST")
        val weightsList = (root["weights"] as? List<Any?>)
            ?: error("Missing weights array in .nam model.")
        require(weightsList.size == A2_LITE_WEIGHT_COUNT) {
            "Android supports NAM A2-Lite (${A2_LITE_WEIGHT_COUNT} weights) or pre-compiled .opnm files; this model has ${weightsList.size} weights. Export as A2-Lite or convert via Desktop Suite first."
        }

        val weights = FloatArray(A2_LITE_WEIGHT_COUNT) { idx ->
            val num = weightsList[idx] as? Number
                ?: error("Non-numeric weight at index $idx in .nam model.")
            val v = num.toFloat()
            require(v.isFinite()) { "Non-finite weight at index $idx in .nam model." }
            v
        }

        val cfg = root["config"] as? Map<*, *>
            ?: error("Missing config object in .nam WaveNet model.")
        if (cfg.containsKey("head_scale")) {
            val hsCfg = (cfg["head_scale"] as? Number)?.toFloat()
                ?: error("Non-numeric config.head_scale in .nam model.")
            require(hsCfg.isFinite() && hsCfg != 0f) {
                "config.head_scale must be finite and non-zero."
            }
        }
        require(cfg["condition_dsp"] == null) {
            "Conditioned WaveNet (condition_dsp) is unsupported on A2-Lite fast-path."
        }
        val topHead = cfg["head"] as? Map<*, *>
        if (topHead != null) {
            val isPostHeadModule = listOf("in_channels", "out_channels", "kernel_size", "activation", "bias")
                .any { topHead.containsKey(it) }
            require(!isPostHeadModule) {
                "Post-head WaveNet module (config.head) is unsupported on A2-Lite fast-path."
            }
        }
        val layersArr = cfg["layers"] as? List<*>
        if (layersArr != null) {
            require(layersArr.size == 1) {
                "A2-Lite fast-path requires 1 layer array (got ${layersArr.size})."
            }
            val arr0 = layersArr[0] as? Map<*, *>
                ?: error("Invalid layer array object in WaveNet config.")
            val condSize = (arr0["condition_size"] as? Number)?.toInt() ?: 1
            require(condSize == 1) {
                "Conditioned WaveNet (condition_size=$condSize) is unsupported on A2-Lite fast-path."
            }
            for (fk in listOf("conv_pre_film", "conv_post_film", "input_mixin_pre_film", "input_mixin_post_film", "activation_pre_film", "activation_post_film", "layer1x1_post_film", "head1x1_post_film")) {
                val fv = arr0[fk]
                require(fv == null || fv == false || (fv is Map<*, *> && fv["active"] == false)) {
                    "FiLM conditioning ('$fk') is unsupported on A2-Lite fast-path."
                }
            }
            val gatedFlag = arr0["gated"] as? Boolean ?: false
            require(!gatedFlag) { "Gated WaveNet is unsupported on A2-Lite fast-path." }
            val gm = arr0["gating_mode"]
            if (gm is String) {
                require(gm.equals("none", ignoreCase = true)) {
                    "Gating mode '$gm' is unsupported on A2-Lite fast-path."
                }
            } else if (gm is List<*>) {
                for (entry in gm) {
                    val s = entry as? String ?: "none"
                    require(s.equals("none", ignoreCase = true)) {
                        "Gating mode '$s' is unsupported on A2-Lite fast-path."
                    }
                }
            }
            fun checkAct(a: Any?) {
                val actType = when (a) {
                    is String -> a
                    is Map<*, *> -> a["type"] as? String ?: ""
                    else -> ""
                }
                if (actType.isNotEmpty() && !actType.equals("LeakyReLU", ignoreCase = true)) {
                    error("Activation '$actType' is unsupported on A2-Lite fast-path (requires LeakyReLU).")
                }
            }
            val act = arr0["activation"]
            if (act is List<*>) {
                act.forEach(::checkAct)
            } else {
                checkAct(act)
            }
            val chans = (arr0["channels"] as? Number)?.toInt()
            if (chans != null) {
                require(chans == 3) { "Expected 3 channels for A2-Lite, got $chans." }
            }
            val dils = arr0["dilations"] as? List<*>
            if (dils != null) {
                require(dils.size == A2_LITE_DILATIONS.size) {
                    "Expected ${A2_LITE_DILATIONS.size} dilations for A2-Lite, got ${dils.size}."
                }
                for (i in dils.indices) {
                    val d = (dils[i] as? Number)?.toInt()
                        ?: error("Non-numeric dilation at layer $i.")
                    require(d == A2_LITE_DILATIONS[i]) {
                        "Layer $i dilation $d != expected A2-Lite ${A2_LITE_DILATIONS[i]}."
                    }
                }
            }
            val ksList = arr0["kernel_sizes"] as? List<*>
            if (ksList != null) {
                require(ksList.size == A2_LITE_KERNELS.size) {
                    "Expected ${A2_LITE_KERNELS.size} kernel_sizes for A2-Lite."
                }
                for (i in ksList.indices) {
                    val k = (ksList[i] as? Number)?.toInt()
                        ?: error("Non-numeric kernel_size at layer $i.")
                    require(k == A2_LITE_KERNELS[i]) {
                        "Layer $i kernel_size $k != expected A2-Lite ${A2_LITE_KERNELS[i]}."
                    }
                }
            }
        }

        val topMeta = topObj["metadata"] as? Map<*, *>
        val rootMeta = root["metadata"] as? Map<*, *>
        val meta = if (rootMeta != null || topMeta != null) {
            buildMap<Any?, Any?> {
                topMeta?.forEach { (k, v) -> if (v != null) put(k, v) }
                rootMeta?.forEach { (k, v) -> if (v != null) put(k, v) }
            }
        } else null

        val inDbu = (meta?.get("input_level_dbu") as? Number)?.toFloat()?.takeIf { it.isFinite() }
        val outDbu = (meta?.get("output_level_dbu") as? Number)?.toFloat()?.takeIf { it.isFinite() }
        val loudness = (meta?.get("loudness") as? Number)?.toFloat()?.takeIf { it.isFinite() }

        val sr = ((root["sample_rate"] as? Number) ?: (topObj["sample_rate"] as? Number))
            ?.toInt()?.coerceAtLeast(8000) ?: 48000

        val arr0 = (cfg["layers"] as? List<*>)?.firstOrNull() as? Map<*, *>
        val head = (arr0?.get("head") as? Map<*, *>) ?: (cfg["head"] as? Map<*, *>)
        val rawHeadDilation = ((head?.get("dilation") ?: head?.get("head_dilation")) as? Number)?.toInt() ?: 1
        require(rawHeadDilation in 1..8) {
            "head_dilation=$rawHeadDilation is out of supported range 1..8."
        }
        val headDilation = rawHeadDilation

        packA2LiteOpnm(weights, sr, headDilation, inDbu, outDbu, loudness)
    }

    fun prepareCabNam(bytes: ByteArray, targetRate: Int = 48000): Result<Pair<ByteArray, CabNamSummary>> = runCatching {
        if (bytes.size >= 4 &&
            bytes[0] == 'O'.code.toByte() && bytes[1] == 'P'.code.toByte() &&
            bytes[2] == 'N'.code.toByte() && bytes[3] == 'M'.code.toByte()
        ) {
            val opnm = prepareNamA2Lite(bytes).getOrThrow()
            return@runCatching opnm to CabNamSummary("OPNM A2-Lite Cab", targetRate, 1, 0, true)
        }
        val text = String(bytes, Charsets.UTF_8)
        val parsedTop = MiniJson.parseObject(text)
            ?: error("File is neither an .opnm binary nor valid .nam JSON.")
        val topObj = if ((parsedTop["architecture"] as? String).equals("Sequential", ignoreCase = true)) {
            val flat = mutableListOf<Map<String, Any?>>()
            val resolvedSr = flattenSequentialStages(parsedTop, null, null, flat)
            validateSequentialChannelLinks(flat)
            if (flat.all { (it["architecture"] as? String).equals("Linear", ignoreCase = true) }) {
                convolveLinearStagesF64(flat, resolvedSr?.roundToInt() ?: targetRate)
            } else parsedTop
        } else parsedTop
        val arch = topObj["architecture"] as? String ?: ""
        if (arch.equals("Linear", ignoreCase = true)) {
            val cfg = topObj["config"] as? Map<*, *> ?: error("Linear .nam missing config.")
            val rf = (cfg["receptive_field"] as? Number)?.toInt()
                ?: error("Linear .nam missing receptive_field.")
            require(rf in 1..65536) { "Invalid Linear receptive_field: $rf." }
            val bias = cfg["bias"] as? Boolean ?: false
            val inCh = (cfg["in_channels"] as? Number)?.toInt() ?: 1
            val outCh = (cfg["out_channels"] as? Number)?.toInt() ?: 1
            require(inCh == 1 && outCh in 1..2) {
                "Unsupported Linear .nam channels ($inCh -> $outCh); expected 1->1 or 1->2."
            }
            val weightsList = topObj["weights"] as? List<*>
                ?: error("Missing weights array in Linear .nam.")
            val expected = outCh * rf + if (bias) outCh else 0
            require(weightsList.size == expected) {
                "Linear .nam weight count mismatch: expected $expected, got ${weightsList.size}."
            }
            val weights = DoubleArray(expected) { idx ->
                val v = (weightsList[idx] as? Number)?.toDouble()
                    ?: error("Non-numeric weight at index $idx.")
                require(v.isFinite()) { "Non-finite weight at index $idx." }
                v
            }
            val srcRate = (topObj["sample_rate"] as? Number)?.toDouble()?.roundToInt()
                ?.coerceIn(8000, 192000) ?: targetRate
            val meta = topObj["metadata"] as? Map<*, *>
            val outDbu = (meta?.get("output_level_dbu") as? Number)?.toDouble()?.takeIf { it.isFinite() }
            val calGain = if (outDbu != null) 10.0.pow(-outDbu / 20.0) else 1.0

            fun extractIr(oc: Int): DoubleArray {
                val base = oc * rf
                val raw = DoubleArray(rf) { i -> weights[base + (rf - 1 - i)] * calGain }
                return resampleSinc(raw, srcRate, targetRate)
            }

            val irL = extractIr(0)
            if (outCh == 1) {
                val taps = DoubleArray(2048)
                val copyN = irL.size.coerceAtMost(2048)
                irL.copyInto(taps, 0, 0, copyN)
                if (irL.size > 2048) {
                    for (i in 0 until 64) {
                        val w = 0.5 * (1.0 + cos(PI * i.toDouble() / 64.0))
                        taps[2048 - 64 + i] *= w
                    }
                }
                val out = ByteArray(IMPORT_PAYLOAD_MAX)
                val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
                for (i in 0 until 2048) {
                    val scaled = (taps[i] * 8388608.0).roundToInt().coerceIn(-8388608, 8388607)
                    bb.putInt(i * 4, scaled)
                }
                return@runCatching out to CabNamSummary("Linear Cab", srcRate, 1, copyN, false)
            }

            val irR = extractIr(1)
            val taps = irL.size.coerceAtLeast(irR.size).coerceIn(1, CAB_STEREO_IR_TAPS)
            val out = ByteArray(16 + taps * 8)
            val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
            out[0] = 'S'.code.toByte(); out[1] = 'T'.code.toByte(); out[2] = 'I'.code.toByte(); out[3] = 'R'.code.toByte()
            bb.putShort(4, 1.toShort()) // flags = 1 (raw linear calibrated FIR)
            bb.putShort(6, taps.toShort())
            bb.putInt(8, targetRate)
            bb.putInt(12, 0)
            var wp = 16
            for (ch in listOf(irL, irR)) {
                for (i in 0 until taps) {
                    val v = if (i < ch.size) ch[i] else 0.0
                    val w = if (ch.size > CAB_STEREO_IR_TAPS && i >= taps - 32) {
                        0.5 * (1.0 + cos(PI * (i - (taps - 32)).toDouble() / 32.0))
                    } else 1.0
                    val scaled = (v * w * 8388608.0).roundToInt().coerceIn(-8388608, 8388607)
                    bb.putInt(wp, scaled)
                    wp += 4
                }
            }
            return@runCatching out to CabNamSummary("Linear Stereo Cab", srcRate, 2, taps, false)
        }

        val opnm = prepareNamA2Lite(bytes).getOrThrow()
        opnm to CabNamSummary("A2-Lite Nonlinear Cab", targetRate, 1, 0, true)
    }

    private fun positiveSampleRate(m: Map<String, Any?>): Double? =
        (m["sample_rate"] as? Number)?.toDouble()?.takeIf { it.isFinite() && it > 0.0 }

    private fun checkSampleRateMatch(resolved: Double?, candidate: Double?): Double? {
        if (candidate == null) return resolved
        if (resolved != null) {
            require(kotlin.math.abs(resolved - candidate) <= 0.5) {
                "SequentialModel: submodel sample rate mismatch (expected $resolved, got $candidate)"
            }
            return resolved
        }
        return candidate
    }

    @Suppress("UNCHECKED_CAST")
    private fun flattenSequentialStages(
        node: Map<String, Any?>,
        parentVer: Any?,
        parentSr: Double?,
        out: MutableList<Map<String, Any?>>,
    ): Double? {
        val topWeights = node["weights"] as? List<*>
        require(topWeights == null || topWeights.isEmpty()) {
            "Sequential: top-level weights must be empty; weights belong to the child models"
        }
        var resolvedSr = checkSampleRateMatch(parentSr, positiveSampleRate(node))
        val cfg = node["config"] as? Map<String, Any?> ?: error("Sequential .nam missing config.")
        val stages = (cfg["models"] as? List<Any?>) ?: (cfg["layers"] as? List<Any?>)
            ?: error("Sequential .nam missing config.models/layers.")
        require(stages.isNotEmpty()) { "Sequential: 'models' must be a non-empty array" }
        val curVer = node["version"] ?: parentVer
        val curMeta = node["metadata"] as? Map<*, *>

        for (childAny in stages) {
            val child = childAny as? Map<String, Any?>
                ?: error("Sequential: each child model must be a JSON object.")
            require(child.containsKey("architecture") && child.containsKey("config")) {
                "Sequential: each child must specify architecture and config."
            }
            val childArch = child["architecture"] as? String ?: ""
            if (childArch.equals("Sequential", ignoreCase = true)) {
                resolvedSr = flattenSequentialStages(child, curVer, resolvedSr, out)
            } else {
                resolvedSr = checkSampleRateMatch(resolvedSr, positiveSampleRate(child))
                val leaf = child.toMutableMap()
                if (!leaf.containsKey("version") && curVer != null) leaf["version"] = curVer
                if (positiveSampleRate(leaf) == null && resolvedSr != null) leaf["sample_rate"] = resolvedSr
                if (!childArch.equals("Linear", ignoreCase = true) && curMeta != null) {
                    val childMeta = leaf["metadata"] as? Map<*, *>
                    val merged = LinkedHashMap<Any?, Any?>()
                    curMeta.forEach { (k, v) -> if (v != null) merged[k] = v }
                    childMeta?.forEach { (k, v) -> if (v != null) merged[k] = v }
                    if (merged.isNotEmpty()) leaf["metadata"] = merged
                }
                out.add(leaf)
            }
        }
        return resolvedSr
    }

    private fun stageChannelShape(stage: Map<String, Any?>): Pair<Int, Int> {
        val arch = stage["architecture"] as? String ?: ""
        if (arch.equals("Linear", ignoreCase = true)) {
            val cfg = stage["config"] as? Map<*, *> ?: error("missing Linear config")
            val inCh = (cfg["in_channels"] as? Number)?.toInt() ?: 1
            val outCh = (cfg["out_channels"] as? Number)?.toInt() ?: 1
            require(inCh >= 1 && outCh >= 1) { "Linear stage channel count must be >= 1" }
            return inCh to outCh
        }
        val resolved = unwrapA2LiteRoot(stage)
        val cfg = resolved["config"] as? Map<*, *>
        val arr0 = (cfg?.get("layers") as? List<*>)?.firstOrNull() as? Map<*, *>
        val inCh = ((cfg?.get("in_channels") ?: cfg?.get("input_size") ?: arr0?.get("input_size")) as? Number)?.toInt() ?: 1
        val outCh = (cfg?.get("out_channels") as? Number)?.toInt() ?: 1
        return inCh.coerceAtLeast(1) to outCh.coerceAtLeast(1)
    }

    private fun validateSequentialChannelLinks(stages: List<Map<String, Any?>>) {
        val shapes = stages.map { stageChannelShape(it) }
        for (i in 1 until shapes.size) {
            require(shapes[i - 1].second == shapes[i].first) {
                "SequentialModel: channel mismatch between submodels ${i - 1} and $i (${shapes[i - 1].second} output channels versus ${shapes[i].first} input channels)"
            }
        }
    }

    private class ParsedLinearFir(
        val inCh: Int,
        val outCh: Int,
        val rf: Int,
        val kernel: Array<Array<DoubleArray>>, // [oc][ic][lag]
        val bias: DoubleArray,
    )

    private fun parseLinearStageF64(stage: Map<String, Any?>): ParsedLinearFir {
        val cfg = stage["config"] as? Map<*, *> ?: error("Linear .nam missing config.")
        val rf = (cfg["receptive_field"] as? Number)?.toInt()
            ?: error("Linear .nam missing receptive_field.")
        require(rf in 1..65536) { "Invalid Linear receptive_field: $rf." }
        val hasBias = cfg["bias"] as? Boolean ?: false
        val inCh = (cfg["in_channels"] as? Number)?.toInt() ?: 1
        val outCh = (cfg["out_channels"] as? Number)?.toInt() ?: 1
        require(inCh in 1..2 && outCh in 1..2) { "Unsupported Linear channels ($inCh -> $outCh)." }
        val weightsList = stage["weights"] as? List<*> ?: error("Missing weights array in Linear .nam.")
        val expected = outCh * inCh * rf + if (hasBias) outCh else 0
        require(weightsList.size == expected) {
            "Linear .nam weight count mismatch: expected $expected, got ${weightsList.size}."
        }
        val calGain = ((stage["metadata"] as? Map<*, *>)?.get("output_level_dbu") as? Number)
            ?.toDouble()?.takeIf { it.isFinite() }?.let { 10.0.pow(-it / 20.0) } ?: 1.0
        val kernel = Array(outCh) { oc ->
            Array(inCh) { ic ->
                val base = (oc * inCh + ic) * rf
                DoubleArray(rf) { lag ->
                    val w = (weightsList[base + (rf - 1 - lag)] as? Number)?.toDouble()
                        ?: error("Non-numeric weight in Linear stage.")
                    require(w.isFinite()) { "Non-finite weight in Linear stage." }
                    w * calGain
                }
            }
        }
        val bias = DoubleArray(outCh) { oc ->
            if (!hasBias) 0.0 else ((weightsList[outCh * inCh * rf + oc] as? Number)?.toDouble() ?: 0.0) * calGain
        }
        return ParsedLinearFir(inCh, outCh, rf, kernel, bias)
    }

    private fun convolveLinearStagesF64(stages: List<Map<String, Any?>>, fallbackSr: Int): Map<String, Any?> {
        var acc = parseLinearStageF64(stages[0])
        for (idx in 1 until stages.size) {
            val nxt = parseLinearStageF64(stages[idx])
            require(acc.outCh == nxt.inCh) { "Linear FIR channel mismatch (${acc.outCh} vs ${nxt.inCh})." }
            val newRf = (acc.rf + nxt.rf - 1).coerceAtMost(65536)
            val combined = Array(nxt.outCh) { Array(acc.inCh) { DoubleArray(newRf) } }
            val newBias = nxt.bias.copyOf()
            for (oc in 0 until nxt.outCh) {
                for (mid in 0 until acc.outCh) {
                    val nxtOm = nxt.kernel[oc][mid]
                    newBias[oc] += nxtOm.sum() * acc.bias[mid]
                    for (ic in 0 until acc.inCh) {
                        val accMi = acc.kernel[mid][ic]
                        val dst = combined[oc][ic]
                        for (t1 in accMi.indices) {
                            val av = accMi[t1]
                            if (av == 0.0) continue
                            for (t2 in nxtOm.indices) {
                                val t = t1 + t2
                                if (t < newRf) dst[t] += av * nxtOm[t2]
                            }
                        }
                    }
                }
            }
            acc = ParsedLinearFir(acc.inCh, nxt.outCh, newRf, combined, newBias)
        }
        val emitBias = acc.bias.any { kotlin.math.abs(it) > 1e-12 }
        val weightsOut = ArrayList<Double>(acc.outCh * acc.inCh * acc.rf + if (emitBias) acc.outCh else 0)
        for (oc in 0 until acc.outCh) {
            for (ic in 0 until acc.inCh) {
                for (lag in (acc.rf - 1) downTo 0) weightsOut.add(acc.kernel[oc][ic][lag])
            }
        }
        if (emitBias) for (b in acc.bias) weightsOut.add(b)
        val sr = positiveSampleRate(stages[0]) ?: fallbackSr.toDouble()
        return linkedMapOf(
            "version" to (stages[0]["version"] ?: "0.7.0"),
            "architecture" to "Linear",
            "sample_rate" to sr,
            "config" to linkedMapOf(
                "receptive_field" to acc.rf,
                "bias" to emitBias,
                "in_channels" to acc.inCh,
                "out_channels" to acc.outCh,
            ),
            "weights" to weightsOut,
        )
    }

    @Suppress("UNCHECKED_CAST")
    fun parseSequentialNam(bytes: ByteArray, targetRate: Int = 48000): Result<SequentialRig?> = runCatching {
        val text = String(bytes, Charsets.UTF_8)
        val topObj = MiniJson.parseObject(text) ?: return@runCatching null
        val arch = topObj["architecture"] as? String ?: ""
        if (!arch.equals("Sequential", ignoreCase = true)) return@runCatching null
        val flat = mutableListOf<Map<String, Any?>>()
        val resolvedSr = flattenSequentialStages(topObj, null, null, flat)
        validateSequentialChannelLinks(flat)
        if (flat.size < 2) return@runCatching null
        val trailingLin = flat.asReversed().takeWhile {
            (it["architecture"] as? String).equals("Linear", ignoreCase = true)
        }.size
        if (trailingLin == flat.size) return@runCatching null
        val split = if (trailingLin > 0) flat.size - trailingLin else flat.size - 1
        require(split == 1) {
            "Multi-stage nonlinear Sequential ($split amp stages) requires Desktop Suite distillation."
        }
        val s0Json = MiniJson.encode(flat[0])
        val s1Map = if (flat.size - split == 1) {
            flat[split]
        } else {
            convolveLinearStagesF64(flat.subList(split, flat.size), resolvedSr?.roundToInt() ?: targetRate)
        }
        val s1Json = MiniJson.encode(s1Map)
        val s0Opnm = prepareNamA2Lite(s0Json.toByteArray(Charsets.UTF_8)).getOrThrow()
        val (s1Cab, s1Sum) = prepareCabNam(s1Json.toByteArray(Charsets.UTF_8), targetRate).getOrThrow()
        SequentialRig(flat.size, s0Opnm, s1Cab, s1Sum, s0Json, s1Json)
    }

    private fun resampleSinc(samples: DoubleArray, srcRate: Int, dstRate: Int): DoubleArray {
        if (samples.isEmpty() || srcRate <= 0 || dstRate <= 0 || srcRate == dstRate) return samples
        val ratio = srcRate.toDouble() / dstRate.toDouble()
        val outLen = (samples.size / ratio).roundToInt().coerceAtLeast(1)
        val cutoff = (dstRate.toDouble() / srcRate.toDouble()).coerceAtMost(1.0)
        val half = 24
        return DoubleArray(outLen) { i ->
            val srcPos = i * ratio
            val center = floor(srcPos).toInt()
            var acc = 0.0
            var wSum = 0.0
            for (m in (center - half)..(center + half)) {
                val d = m - srcPos
                if (kotlin.math.abs(d) > half) continue
                val x = PI * d * cutoff
                val sinc = if (kotlin.math.abs(x) < 1e-9) cutoff else kotlin.math.sin(x) / (PI * d)
                val win = 0.5 * (1.0 + cos(PI * d / half.toDouble()))
                val k = sinc * win
                wSum += k
                if (m in samples.indices) acc += samples[m] * k
            }
            if (kotlin.math.abs(wSum) > 1e-12) acc / wSum else 0.0
        }
    }

    @Suppress("UNCHECKED_CAST")
    private fun unwrapA2LiteRoot(top: Map<String, Any?>): Map<String, Any?> {
        val arch = top["architecture"] as? String ?: ""
        if (arch == "SlimmableContainer" || arch == "SlimmableWaveNet") {
            val cfg = top["config"] as? Map<String, Any?>
            val submodels = cfg?.get("submodels") as? List<Any?>
            if (submodels != null) {
                var picked: Map<String, Any?>? = null
                for (entry in submodels) {
                    val em = entry as? Map<String, Any?> ?: continue
                    val maxVal = (em["max_value"] as? Number)?.toDouble()
                    val sizeVal = ((em["min_size"] ?: em["size"]) as? Number)?.toDouble()
                    val isLiteFlag = (maxVal != null && maxVal <= 0.5) || (sizeVal != null && sizeVal < 0.5)
                    val m = (em["model"] as? Map<String, Any?>) ?: em
                    val w = m["weights"] as? List<*>
                    if (w != null && (w.size == A2_LITE_WEIGHT_COUNT || (isLiteFlag && w.size == A2_LITE_WEIGHT_COUNT))) {
                        picked = m
                        break
                    }
                }
                if (picked == null) {
                    for (entry in submodels) {
                        val em = entry as? Map<String, Any?> ?: continue
                        val m = (em["model"] as? Map<String, Any?>) ?: em
                        if (m["weights"] is List<*>) {
                            picked = m
                            break
                        }
                    }
                }
                if (picked != null) {
                    val out = picked.toMutableMap()
                    if (!out.containsKey("sample_rate") && top.containsKey("sample_rate")) {
                        out["sample_rate"] = top["sample_rate"]
                    }
                    val topMeta = top["metadata"] as? Map<*, *>
                    if (topMeta != null) {
                        val childMeta = out["metadata"] as? Map<*, *>
                        val merged = LinkedHashMap<Any?, Any?>()
                        topMeta.forEach { (k, v) -> if (v != null) merged[k] = v }
                        childMeta?.forEach { (k, v) -> if (v != null) merged[k] = v }
                        out["metadata"] = merged
                    }
                    return out
                }
            }
        }
        return top
    }

    /** Minimal dependency-free JSON parser so `.nam` parsing works identically on Android and JVM tests. */
    private class MiniJson(private val src: String) {
        private var pos = 0
        private var depth = 0

        private fun skipWs() {
            while (pos < src.length && src[pos].isWhitespace()) pos++
        }

        private fun parseLiteral(lit: String, value: Any?): Any? {
            require(src.startsWith(lit, pos)) { "Invalid JSON literal at $pos" }
            pos += lit.length
            return value
        }

        private fun parseValue(): Any? {
            skipWs()
            if (pos >= src.length) error("Unexpected end of JSON")
            return when (val c = src[pos]) {
                '{' -> parseObj()
                '[' -> parseArr()
                '"' -> parseStr()
                't' -> parseLiteral("true", true)
                'f' -> parseLiteral("false", false)
                'n' -> parseLiteral("null", null)
                '-', in '0'..'9' -> parseNum()
                else -> error("Unexpected JSON token '$c' at $pos")
            }
        }

        private fun parseObj(): Map<String, Any?> {
            require(++depth <= MAX_DEPTH) { "JSON nesting too deep" }
            try {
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
            } finally {
                depth--
            }
        }

        private fun parseArr(): List<Any?> {
            require(++depth <= MAX_DEPTH) { "JSON nesting too deep" }
            try {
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
            } finally {
                depth--
            }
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
                            require(pos + 4 <= src.length) { "Truncated unicode escape at $pos" }
                            val hex = src.substring(pos, pos + 4)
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
            private const val MAX_DEPTH = 32
            fun parseObject(json: String): Map<String, Any?>? =
                runCatching { MiniJson(json).parseValue() as? Map<String, Any?> }.getOrNull()

            fun encode(v: Any?): String = buildString { writeJson(this, v) }

            private fun writeJson(sb: StringBuilder, v: Any?) {
                when (v) {
                    null -> sb.append("null")
                    is Boolean -> sb.append(if (v) "true" else "false")
                    is Number -> sb.append(v.toString())
                    is String -> {
                        sb.append('"')
                        for (c in v) {
                            when (c) {
                                '"' -> sb.append("\\\"")
                                '\\' -> sb.append("\\\\")
                                '\n' -> sb.append("\\n")
                                '\r' -> sb.append("\\r")
                                '\t' -> sb.append("\\t")
                                else -> sb.append(c)
                            }
                        }
                        sb.append('"')
                    }
                    is Map<*, *> -> {
                        sb.append('{')
                        var first = true
                        for ((k, vv) in v) {
                            if (!first) sb.append(',')
                            first = false
                            writeJson(sb, k?.toString() ?: "")
                            sb.append(':')
                            writeJson(sb, vv)
                        }
                        sb.append('}')
                    }
                    is List<*> -> {
                        sb.append('[')
                        for (i in v.indices) {
                            if (i > 0) sb.append(',')
                            writeJson(sb, v[i])
                        }
                        sb.append(']')
                    }
                    else -> writeJson(sb, v.toString())
                }
            }
        }
    }
}
