// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import android.provider.Settings
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Bluetooth
import androidx.compose.material.icons.filled.BluetoothConnected
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.BiasAlignment
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.log10
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt
import org.opengp150.suite.protocol.BlockCatalog
import org.opengp150.suite.protocol.GlobalEqBand
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.protocol.ParamSpec
import org.opengp150.suite.transport.TransportKind

object KnobMath {
    private fun safeBounds(min: Float, max: Float): Pair<Float, Float> {
        val lo = if (min.isFinite()) min else 0f
        val hi = if (max.isFinite()) max else lo
        return if (lo <= hi) lo to hi else hi to lo
    }

    fun normalize(value: Float, min: Float, max: Float): Float {
        val (lo, hi) = safeBounds(min, max)
        val span = hi - lo
        if (span <= 1e-5f) return 0f
        val v = if (value.isFinite()) value else lo
        return ((v - lo) / span).coerceIn(0f, 1f)
    }

    fun snap(value: Float, min: Float, max: Float, step: Float): Float {
        val (lo, hi) = safeBounds(min, max)
        if (hi - lo <= 1e-5f) return lo
        val v = if (value.isFinite()) value else lo
        val c = v.coerceIn(lo, hi)
        if (!step.isFinite() || step <= 0f) return c
        val snapped = lo + ((c - lo) / step).roundToInt() * step
        val res = if (step < 0.09f) {
            (snapped * 100f).roundToInt() / 100f
        } else if (step < 0.99f) {
            (snapped * 10f).roundToInt() / 10f
        } else {
            snapped
        }
        return if (res.isFinite()) res.coerceIn(lo, hi) else lo
    }

    fun dragDeltaValue(
        curVal: Float,
        deltaY: Float,
        min: Float,
        max: Float,
        step: Float,
        sensitivityPx: Float = 150f,
    ): Float {
        val (lo, hi) = safeBounds(min, max)
        val span = hi - lo
        if (span <= 1e-5f) return lo
        val base = if (curVal.isFinite()) curVal.coerceIn(lo, hi) else lo
        val dy = if (deltaY.isFinite()) deltaY else 0f
        val sens = if (sensitivityPx.isFinite()) sensitivityPx.coerceAtLeast(1f) else 150f
        val deltaNorm = -dy / sens
        val raw = base + deltaNorm * span
        val next = if (raw.isFinite()) raw.coerceIn(lo, hi) else base
        return snap(next, lo, hi, step)
    }

    fun dragDeltaRaw(
        curVal: Float,
        deltaX: Float,
        deltaY: Float,
        min: Float,
        max: Float,
        sensitivityPx: Float = 150f,
    ): Float {
        val (lo, hi) = safeBounds(min, max)
        val span = hi - lo
        if (span <= 1e-5f) return lo
        val base = if (curVal.isFinite()) curVal.coerceIn(lo, hi) else lo
        val dx = if (deltaX.isFinite()) deltaX else 0f
        val dy = if (deltaY.isFinite()) deltaY else 0f
        val sens = if (sensitivityPx.isFinite()) sensitivityPx.coerceAtLeast(1f) else 150f
        val deltaNorm = (-dy + dx * 0.45f) / sens
        val raw = base + deltaNorm * span
        return if (raw.isFinite()) raw.coerceIn(lo, hi) else base
    }

    fun parseInput(text: String, min: Float, max: Float, unit: String): Float? {
        var s = text.trim().lowercase()
        if (s.isEmpty()) return null
        var mult = 1f
        when {
            s.endsWith(":1") -> s = s.removeSuffix(":1").trim()
            s.endsWith("dbu") -> s = s.removeSuffix("dbu").trim()
            s.endsWith("db") -> s = s.removeSuffix("db").trim()
            s.endsWith("khz") -> {
                s = s.removeSuffix("khz").trim()
                mult = 1000f
            }
            s.endsWith("hz") -> s = s.removeSuffix("hz").trim()
            s.endsWith("ms") -> s = s.removeSuffix("ms").trim()
            s.endsWith("%") -> s = s.removeSuffix("%").trim()
            s.endsWith("k") -> {
                s = s.removeSuffix("k").trim()
                mult = 1000f
            }
            s.endsWith("s") -> {
                s = s.removeSuffix("s").trim()
                if (unit.equals("ms", ignoreCase = true)) {
                    mult = 1000f
                }
            }
        }
        val parsed = s.toFloatOrNull() ?: return null
        if (!parsed.isFinite()) return null
        return (parsed * mult).coerceIn(min, max)
    }

    fun defaultVal(min: Float, max: Float): Float =
        if (min < 0f && max > 0f) 0f else ((min + max) * 0.5f)

    private fun biquadMagDb(coeffs: FloatArray, w: Double): Double {
        val c1 = cos(w)
        val s1 = sin(w)
        val c2 = 2.0 * c1 * c1 - 1.0
        val s2 = 2.0 * s1 * c1
        val nr = coeffs[0] + coeffs[1] * c1 + coeffs[2] * c2
        val ni = -(coeffs[1] * s1 + coeffs[2] * s2)
        val dr = 1.0 + coeffs[3] * c1 + coeffs[4] * c2
        val di = -(coeffs[3] * s1 + coeffs[4] * s2)
        val mag2 = ((nr * nr + ni * ni) / (dr * dr + di * di).coerceAtLeast(1e-12)).coerceAtLeast(1e-12)
        return 10.0 * log10(mag2)
    }

    fun evalEqMagDb(g: GlobalSettings, freqHz: Double): Float {
        val sr = 48000.0
        var accDb = 0.0
        if (g.eqLowCutHz in 20..500) {
            val w0 = 2.0 * PI * g.eqLowCutHz / sr
            val c = cos(w0)
            val alpha = sin(w0) / sqrt(2.0)
            val inv = 1.0 / (1.0 + alpha)
            val coeffs = floatArrayOf(
                ((1.0 + c) * 0.5 * inv).toFloat(),
                (-(1.0 + c) * inv).toFloat(),
                ((1.0 + c) * 0.5 * inv).toFloat(),
                (-2.0 * c * inv).toFloat(),
                ((1.0 - alpha) * inv).toFloat(),
            )
            accDb += biquadMagDb(coeffs, 2.0 * PI * freqHz / sr)
        }
        if (g.eqHighCutHz in 1000..20000) {
            val w0 = 2.0 * PI * g.eqHighCutHz / sr
            val c = cos(w0)
            val alpha = sin(w0) / sqrt(2.0)
            val inv = 1.0 / (1.0 + alpha)
            val coeffs = floatArrayOf(
                ((1.0 - c) * 0.5 * inv).toFloat(),
                ((1.0 - c) * inv).toFloat(),
                ((1.0 - c) * 0.5 * inv).toFloat(),
                (-2.0 * c * inv).toFloat(),
                ((1.0 - alpha) * inv).toFloat(),
            )
            accDb += biquadMagDb(coeffs, 2.0 * PI * freqHz / sr)
        }
        g.eqBands.forEachIndexed { idx, b ->
            val gdb = b.gainDb10 * 0.1
            if (kotlin.math.abs(gdb) > 0.05) {
                val f = b.freqHz.coerceIn(20, 20000).toDouble()
                val q = b.qX10.coerceIn(3, 100) * 0.1
                val a = 10.0.pow(gdb / 40.0)
                val w0 = 2.0 * PI * f / sr
                val c = cos(w0)
                val s = sin(w0)
                val alpha = s / (2.0 * q)
                val coeffs = when {
                    idx == 0 && (g.eqBandTypes and 1) == 0 -> {
                        val tsa = 2.0 * sqrt(a) * alpha
                        val inv = 1.0 / ((a + 1.0) + (a - 1.0) * c + tsa)
                        floatArrayOf(
                            (a * ((a + 1.0) - (a - 1.0) * c + tsa) * inv).toFloat(),
                            (2.0 * a * ((a - 1.0) - (a + 1.0) * c) * inv).toFloat(),
                            (a * ((a + 1.0) - (a - 1.0) * c - tsa) * inv).toFloat(),
                            (-2.0 * ((a - 1.0) + (a + 1.0) * c) * inv).toFloat(),
                            (((a + 1.0) + (a - 1.0) * c - tsa) * inv).toFloat(),
                        )
                    }
                    idx == g.eqBands.lastIndex && (g.eqBandTypes and 2) == 0 -> {
                        val tsa = 2.0 * sqrt(a) * alpha
                        val inv = 1.0 / ((a + 1.0) - (a - 1.0) * c + tsa)
                        floatArrayOf(
                            (a * ((a + 1.0) + (a - 1.0) * c + tsa) * inv).toFloat(),
                            (-2.0 * a * ((a - 1.0) + (a + 1.0) * c) * inv).toFloat(),
                            (a * ((a + 1.0) + (a - 1.0) * c - tsa) * inv).toFloat(),
                            (2.0 * ((a - 1.0) - (a + 1.0) * c) * inv).toFloat(),
                            (((a + 1.0) - (a - 1.0) * c - tsa) * inv).toFloat(),
                        )
                    }
                    else -> {
                        val inv = 1.0 / (1.0 + alpha / a)
                        floatArrayOf(
                            ((1.0 + alpha * a) * inv).toFloat(),
                            (-2.0 * c * inv).toFloat(),
                            ((1.0 - alpha * a) * inv).toFloat(),
                            (-2.0 * c * inv).toFloat(),
                            ((1.0 - alpha / a) * inv).toFloat(),
                        )
                    }
                }
                accDb += biquadMagDb(coeffs, 2.0 * PI * freqHz / sr)
            }
        }
        return accDb.toFloat().coerceIn(-12f, 12f)
    }

    fun peqBlockAsGlobalSettings(modelIdx: Int, p: FloatArray): GlobalSettings? {
        fun safe(idx: Int, def: Float): Float {
            val v = p.getOrElse(idx) { def }
            return if (v.isFinite()) v else def
        }
        return when (modelIdx) {
            BlockCatalog.EQ_PARA5 -> GlobalSettings(
                eqEnabled = true,
                eqLowCutHz = if (safe(0, 20f) > 22f) safe(0, 20f).coerceIn(20f, 500f).roundToInt() else 0,
                eqHighCutHz = if (safe(16, 20000f) < 19500f) safe(16, 20000f).coerceIn(2000f, 20000f).roundToInt() else 0,
                eqBandTypes = 0,
                eqBands = listOf(
                    GlobalEqBand(safe(1, 100f).coerceIn(30f, 400f).roundToInt(), (safe(2, 0f).coerceIn(-15f, 15f) * 10f).roundToInt(), (safe(3, 0.7f).coerceIn(0.3f, 10f) * 10f).roundToInt()),
                    GlobalEqBand(safe(4, 320f).coerceIn(100f, 1200f).roundToInt(), (safe(5, 0f).coerceIn(-15f, 15f) * 10f).roundToInt(), (safe(6, 1.4f).coerceIn(0.3f, 10f) * 10f).roundToInt()),
                    GlobalEqBand(safe(7, 1000f).coerceIn(250f, 4000f).roundToInt(), (safe(8, 0f).coerceIn(-15f, 15f) * 10f).roundToInt(), (safe(9, 1.4f).coerceIn(0.3f, 10f) * 10f).roundToInt()),
                    GlobalEqBand(safe(10, 3200f).coerceIn(800f, 8000f).roundToInt(), (safe(11, 0f).coerceIn(-15f, 15f) * 10f).roundToInt(), (safe(12, 1.4f).coerceIn(0.3f, 10f) * 10f).roundToInt()),
                    GlobalEqBand(safe(13, 8000f).coerceIn(2000f, 16000f).roundToInt(), (safe(14, 0f).coerceIn(-15f, 15f) * 10f).roundToInt(), (safe(15, 0.7f).coerceIn(0.3f, 10f) * 10f).roundToInt()),
                ),
            )
            else -> null
        }
    }

    fun evalPeq5MagDb(params: FloatArray, freqHz: Double, sr: Double = 48000.0): Float {
        fun safe(idx: Int, def: Float): Double {
            val v = params.getOrElse(idx) { def }
            return if (v.isFinite()) v.toDouble() else def.toDouble()
        }
        val loCut = safe(0, 20f).coerceIn(20.0, 500.0)
        val hiCut = safe(16, 20000f).coerceIn(2000.0, 20000.0)
        val lvlDb = safe(17, 0f).coerceIn(-15.0, 15.0)
        var accDb = lvlDb
        if (loCut > 22.0) {
            val r = (freqHz / loCut).coerceAtLeast(1e-4)
            accDb += (10.0 * kotlin.math.log10((r * r * r * r) / (1.0 + r * r * r * r))).coerceIn(-36.0, 0.0)
        }
        if (hiCut < 19500.0) {
            val r = (freqHz / hiCut).coerceAtLeast(1e-4)
            accDb += (10.0 * kotlin.math.log10(1.0 / (1.0 + r * r * r * r))).coerceIn(-36.0, 0.0)
        }
        val ranges = arrayOf(
            30.0..400.0 to 100.0,
            100.0..1200.0 to 320.0,
            250.0..4000.0 to 1000.0,
            800.0..8000.0 to 3200.0,
            2000.0..16000.0 to 8000.0,
        )
        for (bi in 0 until 5) {
            val (rng, defF) = ranges[bi]
            val f0 = safe(1 + bi * 3, defF.toFloat()).coerceIn(rng.start, rng.endInclusive)
            val gDb = safe(2 + bi * 3, 0f).coerceIn(-15.0, 15.0)
            val q = safe(3 + bi * 3, if (bi == 0 || bi == 4) 0.7f else 1.4f).coerceIn(0.3, 10.0)
            if (kotlin.math.abs(gDb) <= 0.05) continue
            val w0 = 2.0 * PI * f0.coerceIn(25.0, sr * 0.43) / sr
            val c = cos(w0)
            val s = sin(w0)
            val a = 10.0.pow(gDb / 40.0)
            val alpha = s / (2.0 * q)
            val coeffs = when {
                bi == 0 && q <= 0.75 -> {
                    val tsa = 2.0 * sqrt(a) * alpha
                    val inv = 1.0 / ((a + 1.0) + (a - 1.0) * c + tsa)
                    floatArrayOf(
                        (a * ((a + 1.0) - (a - 1.0) * c + tsa) * inv).toFloat(),
                        (2.0 * a * ((a - 1.0) - (a + 1.0) * c) * inv).toFloat(),
                        (a * ((a + 1.0) - (a - 1.0) * c - tsa) * inv).toFloat(),
                        (-2.0 * ((a - 1.0) + (a + 1.0) * c) * inv).toFloat(),
                        (((a + 1.0) + (a - 1.0) * c - tsa) * inv).toFloat(),
                    )
                }
                bi == 4 && q <= 0.75 -> {
                    val tsa = 2.0 * sqrt(a) * alpha
                    val inv = 1.0 / ((a + 1.0) - (a - 1.0) * c + tsa)
                    floatArrayOf(
                        (a * ((a + 1.0) + (a - 1.0) * c + tsa) * inv).toFloat(),
                        (-2.0 * a * ((a - 1.0) + (a + 1.0) * c) * inv).toFloat(),
                        (a * ((a + 1.0) + (a - 1.0) * c - tsa) * inv).toFloat(),
                        (2.0 * ((a - 1.0) - (a + 1.0) * c) * inv).toFloat(),
                        (((a + 1.0) - (a - 1.0) * c - tsa) * inv).toFloat(),
                    )
                }
                else -> {
                    val inv = 1.0 / (1.0 + alpha / a)
                    floatArrayOf(
                        ((1.0 + alpha * a) * inv).toFloat(),
                        (-2.0 * c * inv).toFloat(),
                        ((1.0 - alpha * a) * inv).toFloat(),
                        (-2.0 * c * inv).toFloat(),
                        ((1.0 - alpha / a) * inv).toFloat(),
                    )
                }
            }
            accDb += biquadMagDb(coeffs, 2.0 * PI * freqHz / sr)
        }
        return accDb.toFloat().coerceIn(-15f, 15f)
    }
}

@Composable
fun StudioTopBar(
    connectionKind: TransportKind,
    onBleClick: () -> Unit,
    batteryPct: Int = 255,
    batteryCharging: Boolean = false,
    exp1BActive: Boolean = false,
    onQuickGuideClick: (() -> Unit)? = null,
) {
    Surface(
        color = StudioColors.SurfaceDark,
        border = BorderStroke(1.dp, StudioColors.Border),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .statusBarsPadding()
                .displayCutoutPadding()
                .height(52.dp)
                .padding(horizontal = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Canvas(modifier = Modifier.size(width = 22.dp, height = 16.dp)) {
                    val pts = listOf(
                        230f to 512f, 352f to 512f, 424f to 316f,
                        516f to 708f, 606f to 432f, 664f to 512f, 794f to 512f,
                    )
                    val path = Path().apply {
                        pts.forEachIndexed { idx, (nx, ny) ->
                            val x = size.width * ((nx - 210f) / 604f)
                            val y = size.height * ((ny - 260f) / 504f)
                            if (idx == 0) moveTo(x, y) else lineTo(x, y)
                        }
                    }
                    drawPath(
                        path = path,
                        color = StudioColors.AccentOrange,
                        style = Stroke(width = 2.2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round),
                    )
                }
                Column {
                    Text(
                        "OpenGP150 Suite",
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.Bold,
                        color = StudioColors.Text,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            connectionKind.label,
                            style = MaterialTheme.typography.labelSmall,
                            color = when (connectionKind) {
                                TransportKind.BLE_MIDI -> StudioColors.Accent
                                TransportKind.USB_OTG -> StudioColors.Green
                                TransportKind.DEMO -> StudioColors.Muted
                            },
                            maxLines = 1,
                        )
                        if (connectionKind != TransportKind.DEMO) {
                            Text(
                                if (exp1BActive) "EXP 1-B" else "EXP 1-A",
                                style = MaterialTheme.typography.labelSmall,
                                fontWeight = FontWeight.Bold,
                                color = if (exp1BActive) StudioColors.Amber else StudioColors.Accent,
                                maxLines = 1,
                                softWrap = false,
                            )
                        }
                        if (connectionKind != TransportKind.DEMO && (batteryPct in 0..100 || batteryPct == 255)) {
                            val batLabel = when {
                                batteryPct == 255 -> "BAT --%"
                                batteryCharging -> "BAT $batteryPct%+"
                                else -> "BAT $batteryPct%"
                            }
                            val batColor = when {
                                batteryPct == 255 -> StudioColors.Muted
                                batteryCharging -> StudioColors.Accent
                                batteryPct <= 20 -> StudioColors.Red
                                batteryPct <= 50 -> StudioColors.Amber
                                else -> StudioColors.Green
                            }
                            Text(
                                batLabel,
                                style = MaterialTheme.typography.labelSmall,
                                fontWeight = FontWeight.SemiBold,
                                color = batColor,
                                maxLines = 1,
                                softWrap = false,
                            )
                        }
                    }
                }
            }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                if (onQuickGuideClick != null) {
                    OutlinedButton(
                        onClick = onQuickGuideClick,
                        border = BorderStroke(1.dp, StudioColors.Border),
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                        modifier = Modifier.heightIn(min = 44.dp),
                    ) {
                        Text("Guide", style = MaterialTheme.typography.labelSmall, color = StudioColors.Text, maxLines = 1)
                    }
                }
                val isBle = connectionKind == TransportKind.BLE_MIDI
                OutlinedButton(
                    onClick = onBleClick,
                    border = BorderStroke(1.dp, if (isBle) StudioColors.Green else StudioColors.Accent),
                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                    modifier = Modifier.heightIn(min = 44.dp),
                ) {
                Icon(
                    if (isBle) Icons.Default.BluetoothConnected else Icons.Default.Bluetooth,
                    contentDescription = "Connect Bluetooth LE",
                    tint = if (isBle) StudioColors.Green else StudioColors.Accent,
                    modifier = Modifier.size(15.dp),
                )
                Spacer(Modifier.width(4.dp))
                Text(
                    "BLE",
                    color = if (isBle) StudioColors.Green else StudioColors.Accent,
                    fontWeight = FontWeight.Bold,
                    style = MaterialTheme.typography.labelSmall,
                    maxLines = 1,
                    softWrap = false,
                )
                if (isBle) {
                    Spacer(Modifier.width(5.dp))
                    Box(Modifier.size(7.dp).clip(CircleShape).background(StudioColors.Green))
                }
            }
            }
        }
    }
}

@Composable
fun StudioBottomNav(
    tabs: List<Pair<String, ImageVector>>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
) {
    Surface(
        color = StudioColors.SurfaceDark,
        border = BorderStroke(1.dp, StudioColors.Border),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .displayCutoutPadding()
                .height(58.dp),
            horizontalArrangement = Arrangement.SpaceEvenly,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            tabs.forEachIndexed { idx, (label, icon) ->
                val sel = selectedIndex == idx
                val tint = if (sel) StudioColors.Amber else StudioColors.Muted
                Column(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxSize()
                        .clickable { onSelect(idx) },
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.Center,
                ) {
                    Box(
                        modifier = Modifier
                            .width(26.dp)
                            .height(3.dp)
                            .clip(RoundedCornerShape(2.dp))
                            .background(if (sel) StudioColors.AccentOrange else Color.Transparent),
                    )
                    Spacer(Modifier.height(4.dp))
                    Icon(icon, contentDescription = label, tint = tint, modifier = Modifier.size(20.dp))
                    Spacer(Modifier.height(2.dp))
                    Text(
                        label,
                        color = tint,
                        fontWeight = if (sel) FontWeight.Bold else FontWeight.Medium,
                        fontSize = 11.sp,
                        maxLines = 1,
                        softWrap = false,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}

const val STUDIO_MOTION_MS = 160
val StudioMotionEasing = CubicBezierEasing(0.22f, 1f, 0.36f, 1f)

/** Respects system reduced-motion (`ANIMATOR_DURATION_SCALE == 0f`). */
@Composable
fun rememberMotionEnabled(): Boolean {
    val context = LocalContext.current
    return remember(context) {
        runCatching {
            Settings.Global.getFloat(
                context.contentResolver,
                Settings.Global.ANIMATOR_DURATION_SCALE,
                1f,
            ) > 0f
        }.getOrDefault(true)
    }
}

fun <T> studioMotionSpec(enabled: Boolean, durationMs: Int = STUDIO_MOTION_MS): AnimationSpec<T> =
    if (enabled) tween(durationMillis = durationMs, easing = StudioMotionEasing) else snap()

@Composable
fun StudioSegmentedControl(
    options: List<String>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier,
    accentColor: Color? = null,
) {
    val pal = LocalStudioColors.current
    val ac = accentColor ?: pal.accent
    val motionEnabled = rememberMotionEnabled()
    Row(
        modifier = modifier
            .heightIn(min = 44.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(pal.canvas)
            .border(1.dp, pal.border, RoundedCornerShape(8.dp))
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        options.forEachIndexed { idx, lbl ->
            val sel = idx == selectedIndex
            val bgColor by animateColorAsState(
                targetValue = if (sel) ac else Color.Transparent,
                animationSpec = studioMotionSpec(motionEnabled),
                label = "segBg",
            )
            val txtColor by animateColorAsState(
                targetValue = if (sel) pal.canvas else pal.text,
                animationSpec = studioMotionSpec(motionEnabled),
                label = "segTxt",
            )
            Box(
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = 38.dp)
                    .clip(RoundedCornerShape(6.dp))
                    .background(bgColor)
                    .clickable { if (!sel) onSelect(idx) }
                    .padding(horizontal = 6.dp, vertical = 6.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    lbl,
                    color = txtColor,
                    fontWeight = if (sel) FontWeight.Bold else FontWeight.Medium,
                    style = MaterialTheme.typography.labelSmall,
                    maxLines = 1,
                    softWrap = false,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
fun StudioCompactSwitch(
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    accentColor: Color? = null,
) {
    val pal = LocalStudioColors.current
    val ac = accentColor ?: pal.green
    val motionEnabled = rememberMotionEnabled()
    val biasX by animateFloatAsState(
        targetValue = if (checked) 1f else -1f,
        animationSpec = studioMotionSpec(motionEnabled),
        label = "swBias",
    )
    val trackColor by animateColorAsState(
        targetValue = if (checked) ac.copy(alpha = 0.24f) else pal.canvas,
        animationSpec = studioMotionSpec(motionEnabled),
        label = "swTrack",
    )
    val borderColor by animateColorAsState(
        targetValue = if (checked) ac else pal.border,
        animationSpec = studioMotionSpec(motionEnabled),
        label = "swBorder",
    )
    val thumbColor by animateColorAsState(
        targetValue = if (checked) ac else pal.muted,
        animationSpec = studioMotionSpec(motionEnabled),
        label = "swThumb",
    )
    Box(
        modifier = Modifier
            .width(44.dp)
            .height(24.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(trackColor)
            .border(1.dp, borderColor, RoundedCornerShape(12.dp))
            .clickable { onCheckedChange(!checked) }
            .padding(horizontal = 3.dp),
        contentAlignment = BiasAlignment(biasX, 0f),
    ) {
        Box(
            modifier = Modifier
                .size(16.dp)
                .clip(CircleShape)
                .background(thumbColor),
        )
    }
}

@Composable
fun StudioRotaryKnob(
    spec: ParamSpec,
    cat: Int,
    value: Float,
    accentColor: Color,
    fineStepMode: Boolean,
    boundCc: Int?,
    onValueChange: (Float, Boolean) -> Unit,
    onArmLearn: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val curVal = if (value.isFinite()) value.coerceIn(spec.min, spec.max) else spec.min
    val stepInc = if (fineStepMode) {
        when {
            spec.step < 0.09f -> 0.05f
            spec.step >= 5f -> spec.step
            else -> 0.1f
        }
    } else {
        when {
            spec.step < 0.09f -> 0.05f
            spec.step >= 5f -> spec.step
            spec.max <= 10.5f && spec.min >= 0f -> 0.1f
            else -> spec.step.coerceAtLeast(1f)
        }
    }
    var rawDragVal by remember(spec.idx, spec.min, spec.max) { mutableFloatStateOf(curVal) }
    var dragVal by remember(spec.idx, spec.min, spec.max) { mutableFloatStateOf(curVal) }
    var isDragging by remember { mutableStateOf(false) }
    var showValueDialog by remember(spec.idx) { mutableStateOf(false) }
    val pal = LocalStudioColors.current
    val motionEnabled = rememberMotionEnabled()
    val displayVal = if (isDragging) dragVal else curVal
    val isDiscrete = spec.step >= 0.99f && (spec.max - spec.min) in 1f..16f
    val rawNorm = if (isDiscrete) {
        val steps = ((spec.max - spec.min) / spec.step).roundToInt().coerceAtLeast(1)
        val idx = ((displayVal - spec.min) / spec.step).roundToInt().coerceIn(0, steps)
        idx.toFloat() / steps.toFloat()
    } else {
        KnobMath.normalize(displayVal, spec.min, spec.max)
    }
    val norm by animateFloatAsState(
        targetValue = rawNorm,
        animationSpec = if (isDragging) snap() else studioMotionSpec(motionEnabled),
        label = "knobNorm",
    )
    val arcColor by animateColorAsState(
        targetValue = if (isDragging) accentColor else accentColor.copy(alpha = 0.82f),
        animationSpec = studioMotionSpec(motionEnabled),
        label = "knobArc",
    )
    val labelColor by animateColorAsState(
        targetValue = if (isDragging) pal.text else pal.muted,
        animationSpec = studioMotionSpec(motionEnabled),
        label = "knobLabel",
    )

    if (showValueDialog) {
        val seed = if (kotlin.math.abs(curVal - curVal.roundToInt()) < 1e-4f) {
            curVal.roundToInt().toString()
        } else {
            String.format(java.util.Locale.US, "%.2f", curVal).trimEnd('0').trimEnd('.')
        }
        var inputText by remember(showValueDialog) { mutableStateOf(seed) }
        AlertDialog(
            onDismissRequest = { showValueDialog = false },
            title = { Text(spec.label, color = accentColor, fontWeight = FontWeight.Bold) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "Range: ${BlockCatalog.formatValue(spec, spec.min, cat)} .. ${BlockCatalog.formatValue(spec, spec.max, cat)}",
                        style = MaterialTheme.typography.labelSmall,
                        color = StudioColors.Muted,
                    )
                    OutlinedTextField(
                        value = inputText,
                        onValueChange = { inputText = it },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                        label = { Text("Value${if (spec.unit.isNotEmpty()) " (${spec.unit})" else ""}") },
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    val parsed = KnobMath.parseInput(inputText, spec.min, spec.max, spec.unit)
                    if (parsed != null) {
                        val fine = if (stepInc < 0.1f) stepInc else 0.1f
                        onValueChange(KnobMath.snap(parsed, spec.min, spec.max, fine), true)
                    }
                    showValueDialog = false
                }) { Text("Set", color = accentColor) }
            },
            dismissButton = {
                Row {
                    TextButton(onClick = {
                        onValueChange(KnobMath.defaultVal(spec.min, spec.max), true)
                        showValueDialog = false
                    }) { Text("Reset") }
                    TextButton(onClick = { showValueDialog = false }) { Text("Cancel") }
                }
            },
        )
    }

    // Matte borderless container — contrast-only focus, zero red/square selection box.
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .background(if (isDragging) pal.surfaceDark else Color.Transparent)
            .padding(horizontal = 4.dp, vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        // Tier 2 (Medium): parameter label
        Text(
            spec.label,
            fontSize = 12.sp,
            color = labelColor,
            fontWeight = if (isDragging) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(5.dp))
        Canvas(
            modifier = Modifier
                .size(56.dp)
                .pointerInput(spec.idx, spec.min, spec.max, stepInc) {
                    detectTapGestures(
                        onDoubleTap = {
                            onValueChange(KnobMath.defaultVal(spec.min, spec.max), true)
                        },
                        onLongPress = { showValueDialog = true },
                    )
                }
                .pointerInput(spec.idx, spec.min, spec.max, stepInc) {
                    detectDragGestures(
                        onDragStart = {
                            rawDragVal = curVal
                            dragVal = curVal
                            isDragging = true
                        },
                        onDragEnd = {
                            isDragging = false
                            onValueChange(dragVal, true)
                        },
                        onDragCancel = {
                            isDragging = false
                            onValueChange(dragVal, true)
                        },
                        onDrag = { change, dragAmount ->
                            change.consume()
                            rawDragVal = KnobMath.dragDeltaRaw(
                                rawDragVal,
                                dragAmount.x,
                                dragAmount.y,
                                spec.min,
                                spec.max,
                            )
                            val snapped = KnobMath.snap(rawDragVal, spec.min, spec.max, stepInc)
                            if (snapped != dragVal) {
                                dragVal = snapped
                                onValueChange(dragVal, false)
                            }
                        },
                    )
                },
        ) {
            val strokeW = 4.dp.toPx()
            val arcSize = Size(size.width - strokeW * 2, size.height - strokeW * 2)
            val tl = Offset(strokeW, strokeW)
            // Matte 270° track (7:30 -> 4:30) with rounded caps
            drawArc(
                color = if (isDragging) pal.cardElevated else pal.border.copy(alpha = 0.72f),
                startAngle = 135f,
                sweepAngle = 270f,
                useCenter = false,
                topLeft = tl,
                size = arcSize,
                style = Stroke(width = strokeW, cap = StrokeCap.Round),
            )
            // Crisp proportional active progress arc
            if (norm > 0.002f) {
                drawArc(
                    color = arcColor,
                    startAngle = 135f,
                    sweepAngle = 270f * norm,
                    useCenter = false,
                    topLeft = tl,
                    size = arcSize,
                    style = Stroke(width = strokeW, cap = StrokeCap.Round),
                )
            }
            // Flat matte circular center disc (zero square bezel / gradient noise)
            val cx = size.width * 0.5f
            val cy = size.height * 0.5f
            val capR = size.minDimension * 0.34f
            drawCircle(
                color = if (isDragging) pal.cardElevated else pal.cardDark,
                radius = capR,
                center = Offset(cx, cy),
            )
            // Minimal radial indicator dot matching arc angle
            val angRad = Math.toRadians((135.0 + 270.0 * norm))
            val dotR = 2.4.dp.toPx()
            val dx = cx + cos(angRad).toFloat() * (capR * 0.66f)
            val dy = cy + sin(angRad).toFloat() * (capR * 0.66f)
            drawCircle(
                color = if (isDragging) pal.text else arcColor,
                radius = dotR,
                center = Offset(dx, dy),
            )
        }
        Spacer(Modifier.height(3.dp))
        // Tier 1 (Largest): centered tabular value readout with touch-friendly +/- steppers
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                "−",
                color = pal.muted,
                fontWeight = FontWeight.Bold,
                modifier = Modifier
                    .clip(RoundedCornerShape(4.dp))
                    .clickable {
                        val next = KnobMath.snap(curVal - stepInc, spec.min, spec.max, stepInc)
                        onValueChange(next, true)
                    }
                    .padding(horizontal = 8.dp, vertical = 6.dp),
            )
            Text(
                BlockCatalog.formatValue(spec, displayVal, cat),
                style = MaterialTheme.typography.titleSmall.copy(
                    fontSize = 13.sp,
                    fontFeatureSettings = "tnum",
                ),
                color = if (isDragging) pal.text else pal.text.copy(alpha = 0.92f),
                fontWeight = FontWeight.Bold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier
                    .clip(RoundedCornerShape(4.dp))
                    .clickable { showValueDialog = true }
                    .padding(horizontal = 4.dp, vertical = 6.dp),
            )
            Text(
                "+",
                color = pal.muted,
                fontWeight = FontWeight.Bold,
                modifier = Modifier
                    .clip(RoundedCornerShape(4.dp))
                    .clickable {
                        val next = KnobMath.snap(curVal + stepInc, spec.min, spec.max, stepInc)
                        onValueChange(next, true)
                    }
                    .padding(horizontal = 8.dp, vertical = 6.dp),
            )
        }
        // Tier 3 (Smallest): subtle MIDI learn / CC tag (zero bordered box)
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(4.dp))
                .clickable { onArmLearn() }
                .padding(vertical = 2.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                if (boundCc != null) "CC#$boundCc" else "MIDI",
                fontSize = 9.sp,
                style = MaterialTheme.typography.labelSmall.copy(fontFeatureSettings = "tnum"),
                color = if (boundCc != null) arcColor else pal.muted.copy(alpha = 0.8f),
                maxLines = 1,
            )
        }
    }
}

@Composable
fun StudioEqVisualizer(
    eqSettings: GlobalSettings,
    enabled: Boolean,
    accentColor: Color,
    bandLabels: List<String>,
    skipBandIndex: Int? = null,
    onBandDrag: ((bandIdx: Int, freqHz: Float, gainDb: Float, commit: Boolean) -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    val pal = LocalStudioColors.current
    val bandColors = listOf(
        pal.amber,
        pal.green,
        pal.accent,
        pal.magenta,
        pal.accentOrange,
    )
    var activeDragBand by remember { mutableStateOf<Int?>(null) }
    var canvasSize by remember { mutableStateOf(IntSize.Zero) }
    val dbSpan = if (eqSettings.eqBands.size >= 5) 15f else 12f

    Surface(
        color = StudioColors.Canvas,
        border = BorderStroke(1.dp, StudioColors.Border),
        shape = RoundedCornerShape(8.dp),
        modifier = modifier.fillMaxWidth().height(148.dp),
    ) {
        Canvas(
            modifier = Modifier
                .fillMaxSize()
                .padding(horizontal = 10.dp, vertical = 10.dp)
                .onSizeChanged { canvasSize = it }
                .pointerInput(eqSettings.eqBands, onBandDrag) {
                    if (onBandDrag == null) return@pointerInput
                    detectDragGestures(
                        onDragStart = { startOffset ->
                            val w = canvasSize.width.toFloat().coerceAtLeast(1f)
                            val h = canvasSize.height.toFloat().coerceAtLeast(1f)
                            var bestIdx: Int? = null
                            var bestDist = 48f
                            eqSettings.eqBands.forEachIndexed { idx, b ->
                                if (skipBandIndex == idx) return@forEachIndexed
                                val tx = (log10(b.freqHz.coerceIn(20, 20000) / 20.0) / 3.0).toFloat()
                                val bx = tx * w
                                val by = ((dbSpan - (b.gainDb10 * 0.1f)) / (2f * dbSpan)) * h
                                val d = hypot(startOffset.x - bx, startOffset.y - by)
                                if (d < bestDist) {
                                    bestDist = d
                                    bestIdx = idx
                                }
                            }
                            activeDragBand = bestIdx
                        },
                        onDragEnd = {
                            val bi = activeDragBand
                            activeDragBand = null
                            if (bi != null) {
                                val b = eqSettings.eqBands.getOrNull(bi)
                                if (b != null) onBandDrag(bi, b.freqHz.toFloat(), b.gainDb10 * 0.1f, true)
                            }
                        },
                        onDragCancel = { activeDragBand = null },
                        onDrag = { change, _ ->
                            val bi = activeDragBand ?: return@detectDragGestures
                            change.consume()
                            val w = canvasSize.width.toFloat().coerceAtLeast(1f)
                            val h = canvasSize.height.toFloat().coerceAtLeast(1f)
                            val tx = (change.position.x / w).coerceIn(0f, 1f)
                            val ty = (change.position.y / h).coerceIn(0f, 1f)
                            val hz = (20.0 * 1000.0.pow(tx.toDouble())).toFloat().coerceIn(20f, 20000f)
                            val db = ((dbSpan - ty * (2f * dbSpan)) * 10f).roundToInt() * 0.1f
                            onBandDrag(bi, hz, db.coerceIn(-dbSpan, dbSpan), false)
                        },
                    )
                },
        ) {
            val midY = size.height * 0.5f
            for (db in listOf(-6f, 0f, 6f)) {
                val y = ((12f - db) / 24f) * size.height
                drawLine(
                    color = if (db == 0f) StudioColors.Muted.copy(alpha = 0.45f) else StudioColors.Border.copy(alpha = 0.65f),
                    start = Offset(0f, y),
                    end = Offset(size.width, y),
                    strokeWidth = if (db == 0f) 1.5f else 1f,
                )
            }
            for (hz in listOf(100.0, 500.0, 1000.0, 5000.0)) {
                val tx = (log10(hz / 20.0) / 3.0).toFloat()
                drawLine(
                    color = StudioColors.Border.copy(alpha = 0.55f),
                    start = Offset(tx * size.width, 0f),
                    end = Offset(tx * size.width, size.height),
                    strokeWidth = 1f,
                )
            }
            val lineCol = if (enabled) accentColor else StudioColors.Muted
            val curvePath = Path()
            val fillPath = Path()
            val steps = 80
            for (i in 0 until steps) {
                val t = i / (steps - 1f)
                val hz = 20.0 * 1000.0.pow(t.toDouble())
                val db = KnobMath.evalEqMagDb(eqSettings, hz)
                val x = t * size.width
                val y = ((dbSpan - db) / (2f * dbSpan)) * size.height
                if (i == 0) {
                    curvePath.moveTo(x, y)
                    fillPath.moveTo(x, midY)
                    fillPath.lineTo(x, y)
                } else {
                    curvePath.lineTo(x, y)
                    fillPath.lineTo(x, y)
                }
                if (i == steps - 1) {
                    fillPath.lineTo(x, midY)
                    fillPath.close()
                }
            }
            drawPath(fillPath, color = lineCol.copy(alpha = 0.16f))
            drawPath(curvePath, color = lineCol, style = Stroke(width = 3.2f, cap = StrokeCap.Round))

            eqSettings.eqBands.forEachIndexed { idx, b ->
                if (skipBandIndex == idx) return@forEachIndexed
                val tx = (log10(b.freqHz.coerceIn(20, 20000) / 20.0) / 3.0).toFloat()
                val bx = tx * size.width
                val by = ((dbSpan - (b.gainDb10 * 0.1f)) / (2f * dbSpan)) * size.height
                val nCol = if (enabled) bandColors[idx % bandColors.size] else StudioColors.Muted
                drawCircle(color = StudioColors.Canvas, radius = 8.dp.toPx(), center = Offset(bx, by))
                drawCircle(color = nCol, radius = 8.dp.toPx(), center = Offset(bx, by), style = Stroke(width = 2.dp.toPx()))
                drawCircle(color = nCol, radius = 3.dp.toPx(), center = Offset(bx, by))
            }
        }
    }
}

@Composable
fun StudioDualMicCabVisualizer(
    enabled: Boolean,
    micATag: String,
    volA: Float,
    posA: Float,
    distA: Float,
    micBTag: String,
    volB: Float,
    posB: Float,
    distB: Float,
    selectedMic: Int,
    onSelectMic: (Int) -> Unit,
    onDragMic: (mic: Int, pos: Float, dist: Float, commit: Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    var activeDragMic by remember { mutableStateOf<Int?>(null) }
    var boxSize by remember { mutableStateOf(IntSize(1, 1)) }
    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(176.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(StudioColors.Canvas)
            .border(1.dp, StudioColors.Border, RoundedCornerShape(8.dp))
            .onSizeChanged { boxSize = it }
            .pointerInput(enabled, posA, distA, posB, distB) {
                if (!enabled) return@pointerInput
                detectDragGestures(
                    onDragStart = { offset ->
                        val w = boxSize.width.coerceAtLeast(1).toFloat()
                        val h = boxSize.height.coerceAtLeast(1).toFloat()
                        val r = minOf(w, h) * 0.40f
                        val c = Offset(w * 0.5f, h * 0.5f)
                        val ax = c.x + (posA * 0.01f) * (r - 6f)
                        val ay = c.y - ((distA - 50f) * 0.01f) * (r * 0.9f)
                        val bx = c.x - (posB * 0.01f) * (r - 6f)
                        val by = c.y + ((distB - 50f) * 0.01f) * (r * 0.9f)
                        val da = hypot(offset.x - ax, offset.y - ay)
                        val db = hypot(offset.x - bx, offset.y - by)
                        val picked = if (da <= db) 0 else 1
                        activeDragMic = picked
                        onSelectMic(picked)
                    },
                    onDrag = { change, _ ->
                        change.consume()
                        val target = activeDragMic ?: return@detectDragGestures
                        val w = boxSize.width.coerceAtLeast(1).toFloat()
                        val h = boxSize.height.coerceAtLeast(1).toFloat()
                        val r = minOf(w, h) * 0.40f
                        val c = Offset(w * 0.5f, h * 0.5f)
                        val ptr = change.position
                        val (np, nd) = if (target == 0) {
                            (((ptr.x - c.x) / (r - 6f)) * 100f).coerceIn(0f, 100f) to
                                (50f - ((ptr.y - c.y) / (r * 0.9f)) * 100f).coerceIn(0f, 100f)
                        } else {
                            (((c.x - ptr.x) / (r - 6f)) * 100f).coerceIn(0f, 100f) to
                                (50f + ((ptr.y - c.y) / (r * 0.9f)) * 100f).coerceIn(0f, 100f)
                        }
                        onDragMic(target, np, nd, false)
                    },
                    onDragEnd = {
                        val target = activeDragMic
                        activeDragMic = null
                        if (target == 0) onDragMic(0, posA, distA, true)
                        else if (target == 1) onDragMic(1, posB, distB, true)
                    },
                    onDragCancel = { activeDragMic = null },
                )
            }
            .pointerInput(enabled, posA, distA, posB, distB) {
                if (!enabled) return@pointerInput
                detectTapGestures { offset ->
                    val w = boxSize.width.coerceAtLeast(1).toFloat()
                    val h = boxSize.height.coerceAtLeast(1).toFloat()
                    val r = minOf(w, h) * 0.40f
                    val c = Offset(w * 0.5f, h * 0.5f)
                    val ax = c.x + (posA * 0.01f) * (r - 6f)
                    val ay = c.y - ((distA - 50f) * 0.01f) * (r * 0.9f)
                    val bx = c.x - (posB * 0.01f) * (r - 6f)
                    val by = c.y + ((distB - 50f) * 0.01f) * (r * 0.9f)
                    val picked = if (hypot(offset.x - ax, offset.y - ay) <= hypot(offset.x - bx, offset.y - by)) 0 else 1
                    onSelectMic(picked)
                }
            },
    ) {
        Canvas(modifier = Modifier.fillMaxSize()) {
            val c = Offset(size.width * 0.5f, size.height * 0.5f)
            val r = minOf(size.width, size.height) * 0.40f
            drawCircle(StudioColors.Border, radius = r, center = c, style = Stroke(2.dp.toPx()))
            drawCircle(StudioColors.Border.copy(alpha = 0.6f), radius = r * 0.66f, center = c, style = Stroke(1.dp.toPx()))
            drawCircle(StudioColors.Border.copy(alpha = 0.45f), radius = r * 0.24f, center = c)
            drawLine(StudioColors.Border.copy(alpha = 0.5f), Offset(c.x - r, c.y), Offset(c.x + r, c.y), 1f)
            drawLine(StudioColors.Border.copy(alpha = 0.5f), Offset(c.x, c.y - r), Offset(c.x, c.y + r), 1f)

            val ax = c.x + (posA * 0.01f) * (r - 6f)
            val ay = c.y - ((distA - 50f) * 0.01f) * (r * 0.9f)
            val bx = c.x - (posB * 0.01f) * (r - 6f)
            val by = c.y + ((distB - 50f) * 0.01f) * (r * 0.9f)

            val colA = if (!enabled || volA <= 0.1f) StudioColors.Muted.copy(alpha = 0.4f) else StudioColors.Accent
            val colB = if (!enabled || volB <= 0.1f) StudioColors.Muted.copy(alpha = 0.4f) else StudioColors.Amber
            for ((pt, col, sel) in listOf(
                Triple(Offset(ax, ay), colA, selectedMic == 0),
                Triple(Offset(bx, by), colB, selectedMic == 1),
            )) {
                drawCircle(col.copy(alpha = 0.22f), radius = if (sel) 12.dp.toPx() else 9.dp.toPx(), center = pt)
                drawCircle(col, radius = if (sel) 12.dp.toPx() else 9.dp.toPx(), center = pt, style = Stroke(2.dp.toPx()))
                drawCircle(col, radius = 3.5.dp.toPx(), center = pt)
            }
        }
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                "A·$micATag (${volA.roundToInt()}%)",
                style = MaterialTheme.typography.labelSmall,
                color = if (enabled && volA > 0.1f) StudioColors.Accent else StudioColors.Muted,
                fontWeight = FontWeight.Bold,
            )
            Text(
                "B·$micBTag (${volB.roundToInt()}%)",
                style = MaterialTheme.typography.labelSmall,
                color = if (enabled && volB > 0.1f) StudioColors.Amber else StudioColors.Muted,
                fontWeight = FontWeight.Bold,
            )
        }
    }
}
