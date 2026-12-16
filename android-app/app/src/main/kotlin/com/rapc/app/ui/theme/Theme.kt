package com.rapc.app.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

val BgObsidian = Color(0xFF080D18)
val SurfaceDark = Color(0xFF10192B)
val SurfaceElevated = Color(0xFF17233B)
val AccentCyan = Color(0xFF38BDF8)
val AccentEmerald = Color(0xFF34D399)
val AccentAmber = Color(0xFFFBBF24)
val AccentCrimson = Color(0xFFF87171)
val TextPrimary = Color(0xFFF1F5F9)
val TextMuted = Color(0xFF94A3B8)

private val RapcDarkScheme = darkColorScheme(
    primary = AccentCyan,
    onPrimary = Color(0xFF04131E),
    secondary = AccentEmerald,
    onSecondary = Color(0xFF031A12),
    tertiary = AccentAmber,
    error = AccentCrimson,
    background = BgObsidian,
    onBackground = TextPrimary,
    surface = SurfaceDark,
    onSurface = TextPrimary,
    surfaceVariant = SurfaceElevated,
    onSurfaceVariant = TextMuted
)

@Composable
fun RapcTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = RapcDarkScheme,
        content = content
    )
}
