package com.rapc.app.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

// Legacy aliases kept for any references
val BgObsidian = Color(0xFF0F172A)
val SurfaceDark = Color(0xFF1E293B)
val SurfaceElevated = Color(0xFF334155)
val AccentCyan = Color(0xFF38BDF8)
val AccentEmerald = Color(0xFF2DD4BF)
val AccentAmber = Color(0xFFF4BF50)
val AccentCrimson = Color(0xFFFB7085)
val TextPrimary = Color(0xFFE2E8F0)
val TextMuted = Color(0xFF94A3B8)

@Immutable
data class DaisyPalette(
    val id: String,
    val label: String,
    val isLight: Boolean,
    val base100: Color,
    val base200: Color,
    val base300: Color,
    val baseContent: Color,
    val mutedContent: Color,
    val primary: Color,
    val primaryContent: Color,
    val secondary: Color,
    val secondaryContent: Color,
    val accent: Color,
    val accentContent: Color,
    val success: Color,
    val warning: Color,
    val error: Color,
    val roundedBox: Dp = 16.dp,
    val roundedBtn: Dp = 11.dp
)

object DaisyThemes {
    val Night = DaisyPalette(
        id = "night",
        label = "night",
        isLight = false,
        base100 = Color(0xFF0F172A),
        base200 = Color(0xFF1E293B),
        base300 = Color(0xFF334155),
        baseContent = Color(0xFFE2E8F0),
        mutedContent = Color(0xFF94A3B8),
        primary = Color(0xFF38BDF8),
        primaryContent = Color(0xFF082F49),
        secondary = Color(0xFF818CF8),
        secondaryContent = Color(0xFF1E1B4B),
        accent = Color(0xFFF471B5),
        accentContent = Color(0xFF500724),
        success = Color(0xFF2DD4BF),
        warning = Color(0xFFF4BF50),
        error = Color(0xFFFB7085),
        roundedBox = 16.dp,
        roundedBtn = 11.dp
    )

    val Dim = DaisyPalette(
        id = "dim",
        label = "dim",
        isLight = false,
        base100 = Color(0xFF2A303C),
        base200 = Color(0xFF242933),
        base300 = Color(0xFF20252E),
        baseContent = Color(0xFFD5E3EA),
        mutedContent = Color(0xFF94AAB6),
        primary = Color(0xFF9FE88D),
        primaryContent = Color(0xFF132A13),
        secondary = Color(0xFFFF7D5C),
        secondaryContent = Color(0xFF331109),
        accent = Color(0xFFC792E9),
        accentContent = Color(0xFF2B123B),
        success = Color(0xFF62EFBD),
        warning = Color(0xFFFCD067),
        error = Color(0xFFFF6F70),
        roundedBox = 16.dp,
        roundedBtn = 11.dp
    )

    val Dracula = DaisyPalette(
        id = "dracula",
        label = "dracula",
        isLight = false,
        base100 = Color(0xFF282A36),
        base200 = Color(0xFF21222C),
        base300 = Color(0xFF343746),
        baseContent = Color(0xFFF8F8F2),
        mutedContent = Color(0xFF9FA8C7),
        primary = Color(0xFFFF79C6),
        primaryContent = Color(0xFF280A1D),
        secondary = Color(0xFFBD93F9),
        secondaryContent = Color(0xFF1F1035),
        accent = Color(0xFFFFB86C),
        accentContent = Color(0xFF331D05),
        success = Color(0xFF50FA7B),
        warning = Color(0xFFF1FA8C),
        error = Color(0xFFFF5555),
        roundedBox = 16.dp,
        roundedBtn = 10.dp
    )

    val Business = DaisyPalette(
        id = "business",
        label = "business",
        isLight = false,
        base100 = Color(0xFF202020),
        base200 = Color(0xFF181818),
        base300 = Color(0xFF2E2E2E),
        baseContent = Color(0xFFE5E7EB),
        mutedContent = Color(0xFF9CA3AF),
        primary = Color(0xFF2B6CB0),
        primaryContent = Color(0xFFF8FAFC),
        secondary = Color(0xFF7C909A),
        secondaryContent = Color(0xFF0F172A),
        accent = Color(0xFFEA6947),
        accentContent = Color(0xFF2D0C05),
        success = Color(0xFF6BB187),
        warning = Color(0xFFDBAE59),
        error = Color(0xFFD9534F),
        roundedBox = 8.dp,
        roundedBtn = 6.dp
    )

    val Forest = DaisyPalette(
        id = "forest",
        label = "forest",
        isLight = false,
        base100 = Color(0xFF171212),
        base200 = Color(0xFF1F1A1A),
        base300 = Color(0xFF322929),
        baseContent = Color(0xFFEAEAEA),
        mutedContent = Color(0xFFA89F9F),
        primary = Color(0xFF1EB854),
        primaryContent = Color(0xFF04220F),
        secondary = Color(0xFF1DB88E),
        secondaryContent = Color(0xFF04241C),
        accent = Color(0xFF1DB8AB),
        accentContent = Color(0xFF042421),
        success = Color(0xFF1EB854),
        warning = Color(0xFFD99330),
        error = Color(0xFFE05252),
        roundedBox = 18.dp,
        roundedBtn = 24.dp
    )

    val Synthwave = DaisyPalette(
        id = "synthwave",
        label = "synthwave",
        isLight = false,
        base100 = Color(0xFF1A103D),
        base200 = Color(0xFF140B30),
        base300 = Color(0xFF2D1E63),
        baseContent = Color(0xFFF9F7FD),
        mutedContent = Color(0xFFB5A9D6),
        primary = Color(0xFFE779C1),
        primaryContent = Color(0xFF2B0921),
        secondary = Color(0xFF58C7F3),
        secondaryContent = Color(0xFF082633),
        accent = Color(0xFFF3CC30),
        accentContent = Color(0xFF2B2204),
        success = Color(0xFF53C0A3),
        warning = Color(0xFFF3CC30),
        error = Color(0xFFE24056),
        roundedBox = 16.dp,
        roundedBtn = 10.dp
    )

    val Nord = DaisyPalette(
        id = "nord",
        label = "nord",
        isLight = true,
        base100 = Color(0xFFECEFF4),
        base200 = Color(0xFFE5E9F0),
        base300 = Color(0xFFD8DEE9),
        baseContent = Color(0xFF2E3440),
        mutedContent = Color(0xFF4C566A),
        primary = Color(0xFF5E81AC),
        primaryContent = Color(0xFFF8FAFC),
        secondary = Color(0xFF81A1C1),
        secondaryContent = Color(0xFF0F172A),
        accent = Color(0xFF88C0D0),
        accentContent = Color(0xFF0C242B),
        success = Color(0xFF3E8E62),
        warning = Color(0xFFB87E22),
        error = Color(0xFFBF616A),
        roundedBox = 14.dp,
        roundedBtn = 10.dp
    )

    val all: List<DaisyPalette> = listOf(Night, Dim, Dracula, Business, Forest, Synthwave, Nord)

    fun byId(id: String): DaisyPalette = all.find { it.id == id } ?: Night
}

val LocalDaisyPalette = staticCompositionLocalOf { DaisyThemes.Night }

@Composable
fun RapcTheme(
    themeId: String = "night",
    content: @Composable () -> Unit
) {
    val daisy = DaisyThemes.byId(themeId)
    val colorScheme = if (daisy.isLight) {
        lightColorScheme(
            primary = daisy.primary,
            onPrimary = daisy.primaryContent,
            secondary = daisy.secondary,
            onSecondary = daisy.secondaryContent,
            tertiary = daisy.accent,
            error = daisy.error,
            background = daisy.base100,
            onBackground = daisy.baseContent,
            surface = daisy.base200,
            onSurface = daisy.baseContent,
            surfaceVariant = daisy.base300,
            onSurfaceVariant = daisy.mutedContent,
            outline = daisy.base300
        )
    } else {
        darkColorScheme(
            primary = daisy.primary,
            onPrimary = daisy.primaryContent,
            secondary = daisy.secondary,
            onSecondary = daisy.secondaryContent,
            tertiary = daisy.accent,
            error = daisy.error,
            background = daisy.base100,
            onBackground = daisy.baseContent,
            surface = daisy.base200,
            onSurface = daisy.baseContent,
            surfaceVariant = daisy.base300,
            onSurfaceVariant = daisy.mutedContent,
            outline = daisy.base300
        )
    }

    CompositionLocalProvider(LocalDaisyPalette provides daisy) {
        MaterialTheme(
            colorScheme = colorScheme,
            content = content
        )
    }
}
