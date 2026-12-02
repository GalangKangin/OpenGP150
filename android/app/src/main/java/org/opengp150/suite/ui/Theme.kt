// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

object StudioColors {
    val Canvas = Color(0xFF08080A)
    val SurfaceDark = Color(0xFF141518)
    val CardDark = Color(0xFF1C1E22)
    val Border = Color(0xFF2A2D34)
    val Accent = Color(0xFF29B6F6)
    val Green = Color(0xFF43D158)
    val Amber = Color(0xFFE8C547)
    val Red = Color(0xFFE53935)
    val Teal = Color(0xFF26A69A)
    val Magenta = Color(0xFFEC407A)
    val Text = Color(0xFFF2F4F8)
    val Muted = Color(0xFF8A909C)
}

private val DarkScheme = darkColorScheme(
    primary = StudioColors.Accent,
    secondary = StudioColors.Green,
    tertiary = StudioColors.Amber,
    background = StudioColors.Canvas,
    surface = StudioColors.SurfaceDark,
    surfaceVariant = StudioColors.CardDark,
    onPrimary = StudioColors.Canvas,
    onBackground = StudioColors.Text,
    onSurface = StudioColors.Text,
    onSurfaceVariant = StudioColors.Muted,
    error = StudioColors.Red,
)

@Composable
fun OpenGp150Theme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = DarkScheme,
        content = content,
    )
}
