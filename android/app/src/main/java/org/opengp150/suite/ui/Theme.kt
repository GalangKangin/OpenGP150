// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

object StudioColors {
    val Canvas = Color(0xFF0B0D10)
    val SurfaceDark = Color(0xFF14171C)
    val CardDark = Color(0xFF1C2129)
    val CardElevated = Color(0xFF242A34)
    val Border = Color(0xFF2E3643)
    val AccentOrange = Color(0xFFF2541B)
    val Accent = Color(0xFF29B6F6)
    val Green = Color(0xFF43D158)
    val Amber = Color(0xFFF2A93B)
    val Red = Color(0xFFE53935)
    val Teal = Color(0xFF26A69A)
    val Magenta = Color(0xFFEC407A)
    val Text = Color(0xFFF2F4F8)
    val Muted = Color(0xFF8E97A4)
}

private val DarkScheme = darkColorScheme(
    primary = StudioColors.Amber,
    onPrimary = StudioColors.Canvas,
    primaryContainer = StudioColors.CardElevated,
    onPrimaryContainer = StudioColors.Text,
    secondary = StudioColors.Teal,
    onSecondary = StudioColors.Canvas,
    secondaryContainer = StudioColors.CardElevated,
    onSecondaryContainer = StudioColors.Text,
    tertiary = StudioColors.AccentOrange,
    onTertiary = StudioColors.Text,
    tertiaryContainer = StudioColors.CardElevated,
    onTertiaryContainer = StudioColors.Text,
    background = StudioColors.Canvas,
    onBackground = StudioColors.Text,
    surface = StudioColors.SurfaceDark,
    onSurface = StudioColors.Text,
    surfaceVariant = StudioColors.CardDark,
    onSurfaceVariant = StudioColors.Muted,
    outline = StudioColors.Border,
    outlineVariant = StudioColors.Border,
    error = StudioColors.Red,
    onError = StudioColors.Text,
)

@Composable
fun OpenGp150Theme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = DarkScheme,
        content = content,
    )
}
