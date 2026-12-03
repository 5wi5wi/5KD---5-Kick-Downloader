package com.fivekd.downloader.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

// 5KD "Broadcast Console" exact palette tokens from DESIGN.md
object FiveKdColors {
    val VoidBlack = Color(0xFF000000)
    val ConsoleSurface = Color(0xFF0D0E10)
    val ElevatedPanel = Color(0xFF15171A)
    val HairlineBorder = Color(0xFF1F2328)
    val HoverBorder = Color(0xFF2E343C)
    val CrispWhite = Color(0xFFF4F6F8)
    val SlateMuted = Color(0xFF8B949E)
    val TerminalText = Color(0xFFC6CCD4)

    val KickGreen = Color(0xFF00E701)
    val KickGreenTint = Color(0xFF001603)
    val KickGreenHover = Color(0xFF061A08)
    val KickGreenStroke = Color(0xFF82FF83)

    val SignalFailed = Color(0xFFF87171)
    val SignalCanceled = Color(0xFFFBBF24)
}

private val BroadcastConsoleColorScheme = darkColorScheme(
    primary = FiveKdColors.KickGreen,
    onPrimary = FiveKdColors.VoidBlack,
    primaryContainer = FiveKdColors.KickGreenTint,
    onPrimaryContainer = FiveKdColors.KickGreen,
    secondary = FiveKdColors.ElevatedPanel,
    onSecondary = FiveKdColors.CrispWhite,
    secondaryContainer = FiveKdColors.KickGreenTint,
    onSecondaryContainer = FiveKdColors.KickGreen,
    tertiary = FiveKdColors.SignalCanceled,
    onTertiary = FiveKdColors.VoidBlack,
    background = FiveKdColors.VoidBlack,
    onBackground = FiveKdColors.CrispWhite,
    surface = FiveKdColors.ConsoleSurface,
    onSurface = FiveKdColors.CrispWhite,
    surfaceVariant = FiveKdColors.ElevatedPanel,
    onSurfaceVariant = FiveKdColors.SlateMuted,
    surfaceContainerLowest = FiveKdColors.VoidBlack,
    surfaceContainerLow = FiveKdColors.ConsoleSurface,
    surfaceContainer = FiveKdColors.ConsoleSurface,
    surfaceContainerHigh = FiveKdColors.ElevatedPanel,
    surfaceContainerHighest = FiveKdColors.ElevatedPanel,
    outline = FiveKdColors.HairlineBorder,
    outlineVariant = FiveKdColors.HoverBorder,
    error = FiveKdColors.SignalFailed,
    onError = FiveKdColors.VoidBlack,
)

val FiveKdTypography = Typography(
    titleLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Bold,
        fontSize = 18.sp,
        lineHeight = 23.sp,
        color = FiveKdColors.CrispWhite,
    ),
    titleMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Bold,
        fontSize = 15.sp,
        lineHeight = 20.sp,
        color = FiveKdColors.CrispWhite,
    ),
    titleSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 13.5.sp,
        lineHeight = 18.sp,
        color = FiveKdColors.CrispWhite,
    ),
    bodyMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 13.sp,
        lineHeight = 18.sp,
        color = FiveKdColors.CrispWhite,
    ),
    bodySmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 12.sp,
        lineHeight = 16.sp,
        color = FiveKdColors.SlateMuted,
    ),
    labelLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Bold,
        fontSize = 13.sp,
        lineHeight = 17.sp,
    ),
    labelMedium = TextStyle(
        fontFamily = FontFamily.Monospace,
        fontWeight = FontWeight.Bold,
        fontSize = 12.sp,
        lineHeight = 15.sp,
        fontFeatureSettings = "tnum",
    ),
    labelSmall = TextStyle(
        fontFamily = FontFamily.Monospace,
        fontWeight = FontWeight.Normal,
        fontSize = 11.sp,
        lineHeight = 14.sp,
        fontFeatureSettings = "tnum",
    ),
)

@Composable
fun FiveKdTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = BroadcastConsoleColorScheme,
        typography = FiveKdTypography,
        content = content,
    )
}
