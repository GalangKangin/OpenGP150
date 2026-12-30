// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Locale

/**
 * Clean-room Whitebox Circuit Modeler wire contract (`OWBX` v1, 80 bytes) & `.amp` INI codec.
 * Matches `crates/opengp150-core/src/whitebox.rs` bit-for-bit (including `byte[7]` packing).
 */
object WhiteboxStage {
    const val PRE = 0
    const val PREAMP = 1
    const val TONESTACK = 2
    const val POWER = 3

    fun token(id: Int): String = when (id) {
        PRE -> "pre"
        PREAMP -> "preamp"
        TONESTACK -> "tonestack"
        else -> "power"
    }

    fun label(id: Int): String = when (id) {
        PRE -> "Pre-EQ"
        PREAMP -> "Preamp"
        TONESTACK -> "ToneStack"
        else -> "Power/Tx"
    }

    fun fromToken(raw: String): Int? = when (raw.trim().lowercase(Locale.US)) {
        "pre", "input", "pre_eq", "pre-eq" -> PRE
        "preamp", "gain", "clip", "drive" -> PREAMP
        "tonestack", "tone", "eq", "tone_stack" -> TONESTACK
        "power", "pwr", "tx", "sag", "output" -> POWER
        else -> null
    }
}

enum class WhiteboxTopology(val code: Int, val label: String) {
    TRIODE_12AX7(0, "Triode 12AX7 (Asym Tube)"),
    JFET_CLASS_A(1, "JFET Class-A (Warm Mu)"),
    SILICON_ASYM(2, "Silicon / LED Asym Clip"),
    GERMANIUM_FUZZ(3, "Germanium Starved Fuzz"),
    CMOS_OVERDRIVE(4, "CMOS Cascaded Overdrive");

    companion object {
        fun fromCode(code: Int): WhiteboxTopology =
            entries.firstOrNull { it.code == code } ?: CMOS_OVERDRIVE
    }
}

enum class WhiteboxRoutingPreset(val token: String, val label: String) {
    CLASSIC("classic", "Classic"),
    MID_STACK("mid_stack", "Mid-Stack"),
    POST_PREAMP_EQ("post_preamp_eq", "Gain -> EQ"),
    PRE_STACK("pre_stack", "EQ -> Gain"),
    CUSTOM("custom", "Custom");

    companion object {
        fun fromToken(raw: String): WhiteboxRoutingPreset = when (raw.trim().lowercase(Locale.US)) {
            "classic" -> CLASSIC
            "mid_stack", "mid-stack", "midstack" -> MID_STACK
            "post_preamp_eq", "post_eq", "gain_eq", "legacy_post_eq" -> POST_PREAMP_EQ
            "pre_stack", "pre-stack", "prestack", "eq_gain" -> PRE_STACK
            else -> CUSTOM
        }
    }
}

enum class AmpCategory(val code: Int, val label: String) {
    CLEAN(0, "Clean"),
    CRUNCH(1, "Crunch"),
    HIGH_GAIN(2, "High Gain"),
    BASS(3, "Bass"),
    ACOUSTIC(4, "Acoustic"),
}

data class BuiltinAmpMeta(
    val id: Int,
    val shortName: String,
    val token: String,
    val fullName: String,
    val oversample: String,
    val typCycles: Int,
    val stages: List<String>,
    val category: AmpCategory = AmpCategory.CLEAN,
)

object WhiteboxCatalog {
    const val BUILTIN_AMP_COUNT = 16
    const val ROUTING_CODE_MID_STACK = 24

    fun ampCategory(model: Int): AmpCategory = when (model) {
        0, 1, 5, 8, 9 -> AmpCategory.CLEAN
        2, 3, 10, 12 -> AmpCategory.CRUNCH
        4, 6, 7, 11 -> AmpCategory.HIGH_GAIN
        13, 14 -> AmpCategory.BASS
        15 -> AmpCategory.ACOUSTIC
        else -> AmpCategory.CLEAN
    }

    /** Exact 24-entry lexicographic permutation table matching Rust `ROUTING_PERMS_4`. */
    val ROUTING_PERMS_4: List<List<Int>> = listOf(
        listOf(0, 1, 2, 3), // 0  Classic
        listOf(0, 1, 3, 2), // 1  LegacyPostEq
        listOf(0, 2, 1, 3), // 2  PreStack
        listOf(0, 2, 3, 1), // 3
        listOf(0, 3, 1, 2), // 4
        listOf(0, 3, 2, 1), // 5
        listOf(1, 0, 2, 3), // 6  PostPreampEq
        listOf(1, 0, 3, 2), // 7
        listOf(1, 2, 0, 3), // 8
        listOf(1, 2, 3, 0), // 9
        listOf(1, 3, 0, 2), // 10
        listOf(1, 3, 2, 0), // 11
        listOf(2, 0, 1, 3), // 12
        listOf(2, 0, 3, 1), // 13
        listOf(2, 1, 0, 3), // 14
        listOf(2, 1, 3, 0), // 15
        listOf(2, 3, 0, 1), // 16
        listOf(2, 3, 1, 0), // 17
        listOf(3, 0, 1, 2), // 18
        listOf(3, 0, 2, 1), // 19
        listOf(3, 1, 0, 2), // 20
        listOf(3, 1, 2, 0), // 21
        listOf(3, 2, 0, 1), // 22
        listOf(3, 2, 1, 0), // 23
    )

    fun permIndex(order: List<Int>): Int {
        val idx = ROUTING_PERMS_4.indexOf(order)
        return if (idx >= 0) idx else 0
    }

    fun orderFromCode(code: Int): Pair<List<Int>, Boolean> = when {
        code == ROUTING_CODE_MID_STACK -> listOf(0, 1, 2, 3) to true
        code in 0..23 -> ROUTING_PERMS_4[code] to false
        else -> ROUTING_PERMS_4[0] to false
    }

    val BUILTIN_AMPS: List<BuiltinAmpMeta> = listOf(
        BuiltinAmpMeta(
            0, "DBLCAL", "dblcal", "Twin Cali Clean", "2x OS", 22900,
            listOf("V1A 290V", "Mid-Scoop 440Hz TMB + 120pF Bright", "V1B", "Dual 6L6GC (820R/100R NFB)", "2x12 Reactive"),
            AmpCategory.CLEAN,
        ),
        BuiltinAmpMeta(
            1, "CHIM30", "chim30", "Brit Chime 30", "2x OS", 23100,
            listOf("V1 220k + 500pF", "V2A + 100k CF", "Chime Stack", "Tone Cut (250k/4.7nF)", "EL84 (GZ34)", "2x12 Alnico"),
            AmpCategory.CLEAN,
        ),
        BuiltinAmpMeta(
            2, "STK800", "stk800", "Brit Stack 800", "4x OS", 31900,
            listOf("Hi/Lo In", "V1B 2.7k/0.68u + 1nF Bright", "10k Cold V1A (4x)", "V2A + 100k CF", "33k TMB", "EL34"),
            AmpCategory.CRUNCH,
        ),
        BuiltinAmpMeta(
            3, "CT120", "ct120", "Citrus Roar 120", "2x OS", 28300,
            listOf("V1A 100k 1.5k/22uF", "Passive Baxandall TMB", "V1B 100k", "6-Pos FAC HPF", "V2A + OD", "LTP PI -> Quad EL34"),
            AmpCategory.CRUNCH,
        ),
        BuiltinAmpMeta(
            4, "SOL100", "sol100", "Solo Lead 100", "4x OS", 35300,
            listOf("Normal/Crunch/OD + Bright", "39k Cold V2B (4x)", "100k CF", "33k TMB", "6L6GC Depth/Pres", "4x12 V-Cone"),
            AmpCategory.HIGH_GAIN,
        ),
        BuiltinAmpMeta(
            5, "TRDCH1", "trdch1", "Dual Tread Ch1", "2x OS", 23500,
            listOf("Clean/Pushed", "Tread TMB", "6L6GC/EL34 (Si/5U4)", "Bold/Spongy", "2x12 Reactive"),
            AmpCategory.CLEAN,
        ),
        BuiltinAmpMeta(
            6, "TRDCH2", "trdch2", "Dual Tread Ch2", "4x OS", 35400,
            listOf("V1A/V1B", "V2A", "39k Cold V3A (4x)", "100k CF", "Tread TMB", "Raw/Vint/Mod (25k/1.6kHz)"),
            AmpCategory.HIGH_GAIN,
        ),
        BuiltinAmpMeta(
            7, "TRDCH3", "trdch3", "Dual Tread Ch3", "4x OS", 35400,
            listOf("V1A/V1B (2.2nF)", "V2A", "39k Cold V3A (4x)", "100k CF", "Tread TMB", "Modern (100k/2.24kHz)"),
            AmpCategory.HIGH_GAIN,
        ),
        BuiltinAmpMeta(
            8, "DOM30", "dom30", "Brit Dom 30", "2x OS", 23600,
            listOf("Normal/Top EF86+ECC83", "Tight Coupling HPF", "Tone Cut", "Cathode-Biased EL84", "Sweet Sag"),
            AmpCategory.CLEAN,
        ),
        BuiltinAmpMeta(
            9, "TWD59", "twd59", "Tweed 59", "2x OS", 23800,
            listOf("Normal/Bright Input", "100k CF Passive TMB", "Warm Mid Bloom", "5U4 Tube Sag", "4x10 Pine"),
            AmpCategory.CLEAN,
        ),
        BuiltinAmpMeta(
            10, "PLX68", "plx68", "Brit Plex 68", "4x OS", 31600,
            listOf("4-In Jump/Bright/Norm", "Bright Cap Pre-Emp", "Cascaded Preamp", "33k TMB", "Push-Pull EL34"),
            AmpCategory.CRUNCH,
        ),
        BuiltinAmpMeta(
            11, "USHI65", "ushi65", "US High 65", "4x OS", 35800,
            listOf("Tight Coupling HPF", "5-Stage Cascaded Triode", "39k Cold Clip", "6L6GC Res/Pres", "4x12 Modern"),
            AmpCategory.HIGH_GAIN,
        ),
        BuiltinAmpMeta(
            12, "BTQODS", "btqods", "Boutique ODS", "4x OS", 31200,
            listOf("Clean/OD Mode", "Mid-Focus TMB", "Mid Boost", "Warm Soft-Knee OD", "Smooth Bloom"),
            AmpCategory.CRUNCH,
        ),
        BuiltinAmpMeta(
            13, "BASS15", "bass15", "Studio Bass 15", "2x OS", 22400,
            listOf("Ultra-Lo / Ultra-Hi", "Baxandall Bass/Treb", "5-Pos Mid Shift", "Warm Tube Sat", "1x15 Full-Range"),
            AmpCategory.BASS,
        ),
        BuiltinAmpMeta(
            14, "BS300", "bs300", "Tube Bass 300", "2x OS", 22800,
            listOf("Ultra-Lo / Ultra-Hi", "James Bass/Treb", "5-Pos Mid Shift", "6550/KT88 Power Sat", "8x10 Tight"),
            AmpCategory.BASS,
        ),
        BuiltinAmpMeta(
            15, "ACPRE", "acpre", "Acoustic Studio Pre", "1x OS", 18400,
            listOf("80Hz Low-Cut", "Body Resonance EQ", "Anti-Feedback Notch", "Air Sheen", "Gentle Opto Comp"),
            AmpCategory.ACOUSTIC,
        ),
    )

    fun schematicToken(id: Int): String =
        BUILTIN_AMPS.getOrElse(id.coerceIn(0, BUILTIN_AMP_COUNT - 1)) { BUILTIN_AMPS[0] }.token

    fun schematicIdFromToken(raw: String): Int {
        val t = raw.trim().lowercase(Locale.US)
        return BUILTIN_AMPS.firstOrNull { it.token == t || it.shortName.lowercase(Locale.US) == t }?.id ?: 0
    }
}

data class WhiteboxSpec(
    val enabled: Boolean = false,
    val topology: Int = WhiteboxTopology.TRIODE_12AX7.code,
    val routingOrder: List<Int> = listOf(0, 1, 2, 3),
    val midStackSplit: Boolean = false,
    val activeSchematicId: Int = 0,
    val name: String = "Brit Gold 50",
    val preHpfHz: Float = 85f,
    val brightDb: Float = 3.0f,
    val driveDb: Float = 24.0f,
    val biasAsym: Float = 0.25f,
    val hardness: Float = 1.25f,
    val millerLpfHz: Float = 7200f,
    val psuSag: Float = 0.30f,
    val txSat: Float = 0.28f,
    val bass: Float = 50f,
    val mid: Float = 55f,
    val treble: Float = 60f,
    val presence: Float = 55f,
    val mix: Float = 100f,
    val levelDb: Float = 0f,
) {
    fun clamped(): WhiteboxSpec {
        val cleanOrder = if (routingOrder.size == 4 && routingOrder.toSet() == setOf(0, 1, 2, 3)) {
            routingOrder
        } else {
            listOf(0, 1, 2, 3)
        }
        return copy(
            topology = topology.coerceIn(0, 4),
            routingOrder = cleanOrder,
            midStackSplit = midStackSplit && cleanOrder == listOf(0, 1, 2, 3),
            activeSchematicId = activeSchematicId.coerceIn(0, WhiteboxCatalog.BUILTIN_AMP_COUNT - 1),
            name = name.filter { it.code in 0x20..0x7E }.take(16).ifEmpty { "Custom Amp" },
            preHpfHz = preHpfHz.takeIf { it.isFinite() }?.coerceIn(20f, 1200f) ?: 85f,
            brightDb = brightDb.takeIf { it.isFinite() }?.coerceIn(-6f, 12f) ?: 3f,
            driveDb = driveDb.takeIf { it.isFinite() }?.coerceIn(0f, 48f) ?: 24f,
            biasAsym = biasAsym.takeIf { it.isFinite() }?.coerceIn(0f, 1f) ?: 0.25f,
            hardness = hardness.takeIf { it.isFinite() }?.coerceIn(0.4f, 4f) ?: 1.25f,
            millerLpfHz = millerLpfHz.takeIf { it.isFinite() }?.coerceIn(1500f, 18000f) ?: 7200f,
            psuSag = psuSag.takeIf { it.isFinite() }?.coerceIn(0f, 1f) ?: 0.30f,
            txSat = txSat.takeIf { it.isFinite() }?.coerceIn(0f, 1f) ?: 0.28f,
            bass = bass.takeIf { it.isFinite() }?.coerceIn(0f, 100f) ?: 50f,
            mid = mid.takeIf { it.isFinite() }?.coerceIn(0f, 100f) ?: 55f,
            treble = treble.takeIf { it.isFinite() }?.coerceIn(0f, 100f) ?: 60f,
            presence = presence.takeIf { it.isFinite() }?.coerceIn(0f, 100f) ?: 55f,
            mix = mix.takeIf { it.isFinite() }?.coerceIn(0f, 100f) ?: 100f,
            levelDb = levelDb.takeIf { it.isFinite() }?.coerceIn(-24f, 18f) ?: 0f,
        )
    }

    fun routingCode(): Int = if (midStackSplit) {
        WhiteboxCatalog.ROUTING_CODE_MID_STACK
    } else {
        WhiteboxCatalog.permIndex(routingOrder)
    }

    fun routingPreset(): WhiteboxRoutingPreset = when {
        midStackSplit -> WhiteboxRoutingPreset.MID_STACK
        routingOrder == listOf(0, 1, 2, 3) -> WhiteboxRoutingPreset.CLASSIC
        routingOrder == listOf(1, 0, 2, 3) -> WhiteboxRoutingPreset.POST_PREAMP_EQ
        routingOrder == listOf(0, 2, 1, 3) -> WhiteboxRoutingPreset.PRE_STACK
        else -> WhiteboxRoutingPreset.CUSTOM
    }

    fun withRoutingPreset(preset: WhiteboxRoutingPreset): WhiteboxSpec = when (preset) {
        WhiteboxRoutingPreset.CLASSIC -> copy(routingOrder = listOf(0, 1, 2, 3), midStackSplit = false)
        WhiteboxRoutingPreset.MID_STACK -> copy(routingOrder = listOf(0, 1, 2, 3), midStackSplit = true)
        WhiteboxRoutingPreset.POST_PREAMP_EQ -> copy(routingOrder = listOf(1, 0, 2, 3), midStackSplit = false)
        WhiteboxRoutingPreset.PRE_STACK -> copy(routingOrder = listOf(0, 2, 1, 3), midStackSplit = false)
        WhiteboxRoutingPreset.CUSTOM -> copy(midStackSplit = false)
    }

    fun swapRoutingStages(idxA: Int, idxB: Int): WhiteboxSpec {
        if (idxA !in 0..3 || idxB !in 0..3 || idxA == idxB) return this
        val next = routingOrder.toMutableList()
        val tmp = next[idxA]
        next[idxA] = next[idxB]
        next[idxB] = tmp
        return copy(routingOrder = next, midStackSplit = false)
    }

    fun encode(): ByteArray {
        val s = clamped()
        val out = ByteArray(WIRE_LEN)
        out[0] = 'O'.code.toByte(); out[1] = 'W'.code.toByte(); out[2] = 'B'.code.toByte(); out[3] = 'X'.code.toByte()
        out[4] = VERSION.toByte()
        out[5] = s.topology.toByte()
        // Backward-compatible OWBX v1 packing: activeSchematicId bits 0..2 in byte[7] bits 5..7, bits 3..5 in byte[6] bits 1..3.
        val byte6 = (if (s.enabled) 1 else 0) or (((s.activeSchematicId ushr 3) and 0x07) shl 1)
        out[6] = byte6.toByte()
        val byte7 = (s.routingCode() and 0x1F) or ((s.activeSchematicId and 0x07) shl 5)
        out[7] = byte7.toByte()
        val nameBytes = s.name.toByteArray(Charsets.US_ASCII)
        System.arraycopy(nameBytes, 0, out, 8, nameBytes.size.coerceAtMost(16))
        val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        val vals = floatArrayOf(
            s.preHpfHz, s.brightDb, s.driveDb, s.biasAsym, s.hardness, s.millerLpfHz,
            s.psuSag, s.txSat, s.bass, s.mid, s.treble, s.presence, s.mix, s.levelDb,
        )
        for (i in vals.indices) {
            bb.putFloat(24 + i * 4, vals[i])
        }
        return out
    }

    fun toAmpNetlist(): String {
        val s = clamped()
        val orderStr = s.routingOrder.joinToString(", ") { WhiteboxStage.token(it) }
        return buildString {
            appendLine("[routing]")
            appendLine("preset = ${s.routingPreset().token}")
            appendLine("order = $orderStr")
            appendLine("schematic = ${WhiteboxCatalog.schematicToken(s.activeSchematicId)}")
            appendLine()
            appendLine("[amp]")
            appendLine("name = ${s.name}")
            appendLine("topology = ${s.topology}")
            appendLine("enabled = ${if (s.enabled) 1 else 0}")
            appendLine()
            appendLine("[preamp]")
            appendLine(String.format(Locale.US, "pre_hpf_hz = %.1f Hz", s.preHpfHz))
            appendLine(String.format(Locale.US, "bright_db = %.1f dB", s.brightDb))
            appendLine(String.format(Locale.US, "drive_db = %.1f dB", s.driveDb))
            appendLine(String.format(Locale.US, "bias_asym = %.2f", s.biasAsym))
            appendLine(String.format(Locale.US, "hardness = %.2f", s.hardness))
            appendLine(String.format(Locale.US, "miller_lpf_hz = %.0f Hz", s.millerLpfHz))
            appendLine()
            appendLine("[power]")
            appendLine(String.format(Locale.US, "psu_sag = %.2f", s.psuSag))
            appendLine(String.format(Locale.US, "tx_sat = %.2f", s.txSat))
            appendLine()
            appendLine("[tonestack]")
            appendLine(String.format(Locale.US, "bass = %.1f %%", s.bass))
            appendLine(String.format(Locale.US, "mid = %.1f %%", s.mid))
            appendLine(String.format(Locale.US, "treble = %.1f %%", s.treble))
            appendLine(String.format(Locale.US, "presence = %.1f %%", s.presence))
            appendLine()
            appendLine("[output]")
            appendLine(String.format(Locale.US, "mix = %.1f %%", s.mix))
            appendLine(String.format(Locale.US, "level_db = %.1f dB", s.levelDb))
        }
    }

    companion object {
        const val WIRE_LEN = 80
        const val VERSION = 1

        fun decode(bytes: ByteArray): WhiteboxSpec? {
            if (bytes.size < WIRE_LEN) return null
            if (bytes[0] != 'O'.code.toByte() || bytes[1] != 'W'.code.toByte() ||
                bytes[2] != 'B'.code.toByte() || bytes[3] != 'X'.code.toByte()
            ) return null
            if ((bytes[4].toInt() and 0xFF) != VERSION) return null
            val byte6 = bytes[6].toInt() and 0xFF
            val byte7 = bytes[7].toInt() and 0xFF
            val (order, midSplit) = WhiteboxCatalog.orderFromCode(byte7 and 0x1F)
            val schemId = ((byte7 ushr 5) and 0x07) or (((byte6 ushr 1) and 0x07) shl 3)
            val rawName = bytes.copyOfRange(8, 24)
            val nul = rawName.indexOf(0).let { if (it < 0) rawName.size else it }
            val name = String(rawName, 0, nul, Charsets.US_ASCII).trim()
            val bb = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
            fun rd(i: Int): Float = bb.getFloat(24 + i * 4)
            return WhiteboxSpec(
                enabled = (byte6 and 0x01) != 0,
                topology = bytes[5].toInt() and 0xFF,
                routingOrder = order,
                midStackSplit = midSplit,
                activeSchematicId = schemId,
                name = name,
                preHpfHz = rd(0),
                brightDb = rd(1),
                driveDb = rd(2),
                biasAsym = rd(3),
                hardness = rd(4),
                millerLpfHz = rd(5),
                psuSag = rd(6),
                txSat = rd(7),
                bass = rd(8),
                mid = rd(9),
                treble = rd(10),
                presence = rd(11),
                mix = rd(12),
                levelDb = rd(13),
            ).clamped()
        }

        fun fromBuiltin(id: Int, enabled: Boolean = false): WhiteboxSpec = when (id.coerceIn(0, WhiteboxCatalog.BUILTIN_AMP_COUNT - 1)) {
            0 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 0, name = "Twin Cali Clean",
                preHpfHz = 32f, brightDb = 4.2f, driveDb = 9f, biasAsym = 0.10f, hardness = 0.85f,
                millerLpfHz = 15500f, psuSag = 0.10f, txSat = 0.12f, bass = 54f, mid = 38f, treble = 62f, presence = 58f,
            )
            1 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 1, name = "Brit Chime 30",
                preHpfHz = 95f, brightDb = 5.5f, driveDb = 20f, biasAsym = 0.28f, hardness = 1.25f,
                millerLpfHz = 8200f, psuSag = 0.56f, txSat = 0.42f, bass = 50f, mid = 56f, treble = 64f, presence = 55f,
            )
            2 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 2, name = "Brit Stack 800",
                preHpfHz = 110f, brightDb = 4.2f, driveDb = 32f, biasAsym = 0.42f, hardness = 1.65f,
                millerLpfHz = 6200f, psuSag = 0.34f, txSat = 0.38f, bass = 54f, mid = 66f, treble = 62f, presence = 60f, levelDb = -1.5f,
            )
            3 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 3, name = "Citrus Roar 120",
                preHpfHz = 58f, brightDb = 1.5f, driveDb = 31f, biasAsym = 0.34f, hardness = 1.35f,
                millerLpfHz = 4900f, psuSag = 0.54f, txSat = 0.46f, bass = 64f, mid = 70f, treble = 54f, presence = 48f, levelDb = -1.0f,
            )
            4 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 4, name = "Solo Lead 100",
                preHpfHz = 140f, brightDb = 3.2f, driveDb = 40f, biasAsym = 0.52f, hardness = 1.95f,
                millerLpfHz = 5400f, psuSag = 0.24f, txSat = 0.30f, bass = 52f, mid = 58f, treble = 60f, presence = 62f, levelDb = -2.5f,
            )
            5 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 5, name = "Tread Ch1 Cln",
                preHpfHz = 38f, brightDb = 3.0f, driveDb = 12f, biasAsym = 0.14f, hardness = 0.95f,
                millerLpfHz = 12500f, psuSag = 0.18f, txSat = 0.18f, bass = 54f, mid = 46f, treble = 58f, presence = 54f,
            )
            6 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 6, name = "Tread Ch2 Amb",
                preHpfHz = 72f, brightDb = 2.4f, driveDb = 42f, biasAsym = 0.48f, hardness = 1.95f,
                millerLpfHz = 4800f, psuSag = 0.40f, txSat = 0.28f, bass = 58f, mid = 52f, treble = 62f, presence = 52f, levelDb = -2.5f,
            )
            7 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 7, name = "Tread Ch3 Red",
                preHpfHz = 154f, brightDb = 4.2f, driveDb = 44f, biasAsym = 0.50f, hardness = 2.15f,
                millerLpfHz = 5600f, psuSag = 0.18f, txSat = 0.24f, bass = 54f, mid = 48f, treble = 64f, presence = 58f, levelDb = -2.5f,
            )
            8 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 8, name = "Brit Dom 30",
                preHpfHz = 88f, brightDb = 3.8f, driveDb = 18f, biasAsym = 0.26f, hardness = 1.15f,
                millerLpfHz = 8800f, psuSag = 0.48f, txSat = 0.36f, bass = 50f, mid = 52f, treble = 58f, presence = 52f,
            )
            9 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 9, name = "Tweed 59",
                preHpfHz = 62f, brightDb = 2.5f, driveDb = 21f, biasAsym = 0.30f, hardness = 1.20f,
                millerLpfHz = 7600f, psuSag = 0.62f, txSat = 0.44f, bass = 50f, mid = 58f, treble = 56f, presence = 50f,
            )
            10 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 10, name = "Brit Plex 68",
                preHpfHz = 96f, brightDb = 4.8f, driveDb = 29f, biasAsym = 0.38f, hardness = 1.48f,
                millerLpfHz = 7000f, psuSag = 0.42f, txSat = 0.40f, bass = 52f, mid = 60f, treble = 58f, presence = 55f, levelDb = -1.0f,
            )
            11 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 11, name = "US High 65",
                preHpfHz = 148f, brightDb = 3.0f, driveDb = 41f, biasAsym = 0.50f, hardness = 2.05f,
                millerLpfHz = 5200f, psuSag = 0.20f, txSat = 0.26f, bass = 56f, mid = 48f, treble = 62f, presence = 58f, levelDb = -2.5f,
            )
            12 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 12, name = "Boutique ODS",
                preHpfHz = 78f, brightDb = 2.2f, driveDb = 28f, biasAsym = 0.32f, hardness = 1.10f,
                millerLpfHz = 6800f, psuSag = 0.36f, txSat = 0.30f, bass = 54f, mid = 64f, treble = 56f, presence = 50f, levelDb = -1.0f,
            )
            13 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 13, name = "Studio Bass 15",
                preHpfHz = 28f, brightDb = 1.0f, driveDb = 14f, biasAsym = 0.20f, hardness = 1.00f,
                millerLpfHz = 6400f, psuSag = 0.26f, txSat = 0.32f, bass = 56f, mid = 52f, treble = 50f, presence = 48f,
            )
            14 -> WhiteboxSpec(
                enabled = enabled, topology = 0, activeSchematicId = 14, name = "Tube Bass 300",
                preHpfHz = 24f, brightDb = 1.2f, driveDb = 18f, biasAsym = 0.22f, hardness = 1.12f,
                millerLpfHz = 7200f, psuSag = 0.16f, txSat = 0.38f, bass = 58f, mid = 54f, treble = 52f, presence = 52f,
            )
            else -> WhiteboxSpec(
                enabled = enabled, topology = 1, activeSchematicId = 15, name = "Acoustic Pre",
                preHpfHz = 80f, brightDb = 2.8f, driveDb = 4f, biasAsym = 0.04f, hardness = 0.70f,
                millerLpfHz = 18000f, psuSag = 0.05f, txSat = 0.06f, bass = 50f, mid = 50f, treble = 54f, presence = 52f,
            )
        }

        private fun stripComment(line: String): String {
            var s = line
            for (marker in listOf("//", "#", ";")) {
                val idx = s.indexOf(marker)
                if (idx >= 0) s = s.substring(0, idx)
            }
            return s.trim()
        }

        private fun parseNum(raw: String): Float? {
            var s = raw.trim()
            var scale = 1f
            when {
                s.endsWith("kHz", ignoreCase = true) -> {
                    s = s.dropLast(3).trim()
                    scale = 1000f
                }
                s.endsWith("Hz", ignoreCase = true) -> s = s.dropLast(2).trim()
                s.endsWith("dB", ignoreCase = true) -> s = s.dropLast(2).trim()
                s.endsWith("%") -> s = s.dropLast(1).trim()
            }
            val v = s.toFloatOrNull() ?: return null
            val out = v * scale
            return out.takeIf { it.isFinite() }
        }

        fun fromAmpNetlist(text: String, base: WhiteboxSpec = WhiteboxSpec()): WhiteboxSpec {
            var s = base
            var explicitOrder = false
            var parsedPreset: WhiteboxRoutingPreset? = null
            var section = ""
            val bounded = if (text.length > 65_536) text.substring(0, 65_536) else text
            for (rawLine in bounded.lineSequence()) {
                val line = stripComment(rawLine)
                if (line.isEmpty()) continue
                if (line.startsWith("[") && line.endsWith("]")) {
                    section = line.substring(1, line.length - 1).trim().lowercase(Locale.US)
                    continue
                }
                val eq = line.indexOf('=')
                if (eq <= 0) continue
                val key = line.substring(0, eq).trim().lowercase(Locale.US)
                val valStr = line.substring(eq + 1).trim()
                when (section) {
                    "routing" -> when (key) {
                        "preset" -> parsedPreset = WhiteboxRoutingPreset.fromToken(valStr)
                        "order" -> {
                            val ids = valStr.split(",").mapNotNull { WhiteboxStage.fromToken(it) }
                            if (ids.size == 4 && ids.toSet() == setOf(0, 1, 2, 3)) {
                                s = s.copy(routingOrder = ids, midStackSplit = false)
                                explicitOrder = true
                            }
                        }
                        "schematic" -> s = s.copy(activeSchematicId = WhiteboxCatalog.schematicIdFromToken(valStr))
                    }
                    "amp" -> when (key) {
                        "name" -> s = s.copy(name = valStr.take(16))
                        "topology" -> parseNum(valStr)?.let { s = s.copy(topology = it.coerceIn(0f, 4f).toInt()) }
                        "enabled" -> s = s.copy(enabled = valStr == "1" || valStr.equals("true", true) || valStr.equals("on", true))
                    }
                    "preamp" -> parseNum(valStr)?.let { v ->
                        s = when (key) {
                            "pre_hpf_hz", "hpf_hz" -> s.copy(preHpfHz = v)
                            "bright_db" -> s.copy(brightDb = v)
                            "drive_db", "gain_db" -> s.copy(driveDb = v)
                            "bias_asym" -> s.copy(biasAsym = v)
                            "hardness" -> s.copy(hardness = v)
                            "miller_lpf_hz", "lpf_hz" -> s.copy(millerLpfHz = v)
                            else -> s
                        }
                    }
                    "power" -> parseNum(valStr)?.let { v ->
                        s = when (key) {
                            "psu_sag", "sag" -> s.copy(psuSag = v)
                            "tx_sat", "sat" -> s.copy(txSat = v)
                            else -> s
                        }
                    }
                    "tonestack" -> parseNum(valStr)?.let { v ->
                        s = when (key) {
                            "bass" -> s.copy(bass = v)
                            "mid" -> s.copy(mid = v)
                            "treble" -> s.copy(treble = v)
                            "presence" -> s.copy(presence = v)
                            else -> s
                        }
                    }
                    "output" -> parseNum(valStr)?.let { v ->
                        s = when (key) {
                            "mix" -> s.copy(mix = v)
                            "level_db", "trim_db" -> s.copy(levelDb = v)
                            else -> s
                        }
                    }
                }
            }
            if (parsedPreset != null) {
                s = when {
                    parsedPreset == WhiteboxRoutingPreset.MID_STACK -> s.withRoutingPreset(WhiteboxRoutingPreset.MID_STACK)
                    !explicitOrder -> s.withRoutingPreset(parsedPreset)
                    else -> s
                }
            }
            return s.clamped()
        }
    }
}

/** Minimal telemetry view of `CMD_CUSTOM_NAM_DIAG` (`0x330EC`) incl. M7F `wb_cycles` at `48..52`. */
data class NamDiagSnapshot(
    val overrunSkips: Int = 0,
    val namCycles: Long = 0L,
    val cabCycles: Long = 0L,
    val isrCycles: Long = 0L,
    val cpuMhz: Int = 0,
    val dieTempC: Int = 0,
    val wbCycles: Long = 0L,
) {
    companion object {
        fun decode(bytes: ByteArray): NamDiagSnapshot? {
            if (bytes.size < 36) return null
            val bb = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
            return NamDiagSnapshot(
                overrunSkips = leU16(bytes, 6),
                namCycles = bb.getInt(20).toLong() and 0xFFFF_FFFFL,
                cabCycles = bb.getInt(24).toLong() and 0xFFFF_FFFFL,
                isrCycles = bb.getInt(28).toLong() and 0xFFFF_FFFFL,
                cpuMhz = (bytes[34].toInt() and 0xFF) * 4,
                dieTempC = bytes[35].toInt(),
                wbCycles = if (bytes.size >= 52) bb.getInt(48).toLong() and 0xFFFF_FFFFL else 0L,
            )
        }
    }
}
