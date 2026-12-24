// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

enum class SuiteTheme(val label: String, val prefKey: String) {
    STUDIO_GRAPHITE("Studio Graphite", "graphite"),
    WARM_AMBER("Warm Amber", "amber"),
    OLED_PURE("OLED Pure Black", "oled"),
    STUDIO_SLATE("Studio Slate", "slate");

    companion object {
        fun fromPrefKey(key: String?): SuiteTheme =
            entries.firstOrNull { it.prefKey == key } ?: STUDIO_GRAPHITE
    }
}

data class StudioPalette(
    val canvas: Color,
    val surfaceDark: Color,
    val cardDark: Color,
    val cardElevated: Color,
    val border: Color,
    val accentOrange: Color,
    val accent: Color,
    val green: Color,
    val amber: Color,
    val red: Color,
    val teal: Color,
    val magenta: Color,
    val text: Color,
    val muted: Color,
)

private val GraphitePalette = StudioPalette(
    canvas = Color(0xFF0B0D10),
    surfaceDark = Color(0xFF14171C),
    cardDark = Color(0xFF1C2129),
    cardElevated = Color(0xFF242A34),
    border = Color(0xFF2E3643),
    accentOrange = Color(0xFFF2541B),
    accent = Color(0xFF29B6F6),
    green = Color(0xFF43D158),
    amber = Color(0xFFF2A93B),
    red = Color(0xFFE53935),
    teal = Color(0xFF26A69A),
    magenta = Color(0xFFEC407A),
    text = Color(0xFFF2F4F8),
    muted = Color(0xFF8E97A4),
)

private val WarmAmberPalette = StudioPalette(
    canvas = Color(0xFF100C09),
    surfaceDark = Color(0xFF19130E),
    cardDark = Color(0xFF231A13),
    cardElevated = Color(0xFF2E2219),
    border = Color(0xFF443326),
    accentOrange = Color(0xFFFF7A2F),
    accent = Color(0xFFFFB74D),
    green = Color(0xFF66D17A),
    amber = Color(0xFFFFC145),
    red = Color(0xFFEF5350),
    teal = Color(0xFF4DB6AC),
    magenta = Color(0xFFF06292),
    text = Color(0xFFF7F0E6),
    muted = Color(0xFFAD9B8A),
)

private val OledPurePalette = StudioPalette(
    canvas = Color(0xFF000000),
    surfaceDark = Color(0xFF06080A),
    cardDark = Color(0xFF0E1116),
    cardElevated = Color(0xFF171C24),
    border = Color(0xFF2A323E),
    accentOrange = Color(0xFFFF5E26),
    accent = Color(0xFFE8ECF4),
    green = Color(0xFF4CE066),
    amber = Color(0xFFFFB84D),
    red = Color(0xFFFF4D4A),
    teal = Color(0xFF33C4B6),
    magenta = Color(0xFFF45A8D),
    text = Color(0xFFFFFFFF),
    muted = Color(0xFF9AA3B0),
)

private val StudioSlatePalette = StudioPalette(
    canvas = Color(0xFF11161D),
    surfaceDark = Color(0xFF19202A),
    cardDark = Color(0xFF212A37),
    cardElevated = Color(0xFF2B3646),
    border = Color(0xFF3B495D),
    accentOrange = Color(0xFFFF6D3A),
    accent = Color(0xFF2DD4BF),
    green = Color(0xFF52D669),
    amber = Color(0xFFF4B94F),
    red = Color(0xFFEC5B56),
    teal = Color(0xFF3CC2B4),
    magenta = Color(0xFFEE6290),
    text = Color(0xFFEFF4FA),
    muted = Color(0xFF9FB0C4),
)

fun paletteFor(theme: SuiteTheme): StudioPalette = when (theme) {
    SuiteTheme.STUDIO_GRAPHITE -> GraphitePalette
    SuiteTheme.WARM_AMBER -> WarmAmberPalette
    SuiteTheme.OLED_PURE -> OledPurePalette
    SuiteTheme.STUDIO_SLATE -> StudioSlatePalette
}

val LocalStudioColors = staticCompositionLocalOf { GraphitePalette }

object StudioColors {
    var Canvas by mutableStateOf(GraphitePalette.canvas)
        private set
    var SurfaceDark by mutableStateOf(GraphitePalette.surfaceDark)
        private set
    var CardDark by mutableStateOf(GraphitePalette.cardDark)
        private set
    var CardElevated by mutableStateOf(GraphitePalette.cardElevated)
        private set
    var Border by mutableStateOf(GraphitePalette.border)
        private set
    var AccentOrange by mutableStateOf(GraphitePalette.accentOrange)
        private set
    var Accent by mutableStateOf(GraphitePalette.accent)
        private set
    var Green by mutableStateOf(GraphitePalette.green)
        private set
    var Amber by mutableStateOf(GraphitePalette.amber)
        private set
    var Red by mutableStateOf(GraphitePalette.red)
        private set
    var Teal by mutableStateOf(GraphitePalette.teal)
        private set
    var Magenta by mutableStateOf(GraphitePalette.magenta)
        private set
    var Text by mutableStateOf(GraphitePalette.text)
        private set
    var Muted by mutableStateOf(GraphitePalette.muted)
        private set

    fun applyTheme(theme: SuiteTheme) {
        val p = paletteFor(theme)
        Canvas = p.canvas
        SurfaceDark = p.surfaceDark
        CardDark = p.cardDark
        CardElevated = p.cardElevated
        Border = p.border
        AccentOrange = p.accentOrange
        Accent = p.accent
        Green = p.green
        Amber = p.amber
        Red = p.red
        Teal = p.teal
        Magenta = p.magenta
        Text = p.text
        Muted = p.muted
    }
}

private fun colorSchemeFor(p: StudioPalette): ColorScheme = darkColorScheme(
    primary = p.amber,
    onPrimary = p.canvas,
    primaryContainer = p.cardElevated,
    onPrimaryContainer = p.text,
    secondary = p.teal,
    onSecondary = p.canvas,
    secondaryContainer = p.cardElevated,
    onSecondaryContainer = p.text,
    tertiary = p.accentOrange,
    onTertiary = p.text,
    tertiaryContainer = p.cardElevated,
    onTertiaryContainer = p.text,
    background = p.canvas,
    onBackground = p.text,
    surface = p.surfaceDark,
    onSurface = p.text,
    surfaceVariant = p.cardDark,
    onSurfaceVariant = p.muted,
    outline = p.border,
    outlineVariant = p.border,
    error = p.red,
    onError = p.text,
)

@Composable
fun OpenGp150Theme(
    theme: SuiteTheme = SuiteTheme.STUDIO_GRAPHITE,
    content: @Composable () -> Unit,
) {
    val palette = paletteFor(theme)
    androidx.compose.runtime.SideEffect {
        StudioColors.applyTheme(theme)
    }
    CompositionLocalProvider(LocalStudioColors provides palette) {
        MaterialTheme(
            colorScheme = colorSchemeFor(palette),
            content = content,
        )
    }
}
