package ai.puppyone.mobile.ui

import ai.puppyone.mobile.model.Appearance
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

// Material 3 baseline scheme from seed #415F91 (the design's tokens: --pri, --surf, --onv …).
private val Light = lightColorScheme(
    primary = Color(0xFF415F91), onPrimary = Color.White, primaryContainer = Color(0xFFD6E3FF), onPrimaryContainer = Color(0xFF284777),
    secondary = Color(0xFF565F71), secondaryContainer = Color(0xFFDAE2F9), onSecondaryContainer = Color(0xFF3E4759),
    surface = Color(0xFFF9F9FF), background = Color(0xFFF9F9FF), onSurface = Color(0xFF191C20), onBackground = Color(0xFF191C20),
    onSurfaceVariant = Color(0xFF44474E), outline = Color(0xFF74777F), outlineVariant = Color(0xFFC4C6D0),
    surfaceContainerLowest = Color.White, surfaceContainerLow = Color(0xFFF3F3FA), surfaceContainer = Color(0xFFEDEDF4),
    surfaceContainerHigh = Color(0xFFE7E8EE), surfaceContainerHighest = Color(0xFFE2E2E9), error = Color(0xFFBA1A1A),
)
private val Dark = darkColorScheme(
    primary = Color(0xFFAAC7FF), onPrimary = Color(0xFF0A305F), primaryContainer = Color(0xFF284777), onPrimaryContainer = Color(0xFFD6E3FF),
    secondary = Color(0xFFBEC6DC), secondaryContainer = Color(0xFF3E4759), onSecondaryContainer = Color(0xFFDAE2F9),
    surface = Color(0xFF111318), background = Color(0xFF111318), onSurface = Color(0xFFE2E2E9), onBackground = Color(0xFFE2E2E9),
    onSurfaceVariant = Color(0xFFC4C6D0), outline = Color(0xFF8E9099), outlineVariant = Color(0xFF44474E),
    surfaceContainerLowest = Color(0xFF0C0E13), surfaceContainerLow = Color(0xFF191C20), surfaceContainer = Color(0xFF1D2024),
    surfaceContainerHigh = Color(0xFF282A2F), surfaceContainerHighest = Color(0xFF33353A), error = Color(0xFFFFB4AB),
)

@Composable
fun PuppyTheme(appearance: Appearance, content: @Composable () -> Unit) {
    val dark = when (appearance) { Appearance.SYSTEM -> isSystemInDarkTheme(); Appearance.DARK -> true; Appearance.LIGHT -> false }
    MaterialTheme(colorScheme = if (dark) Dark else Light, content = content)
}

val Green = Color(0xFF3FB26B)
val Orange = Color(0xFFE8862A)
val Red = Color(0xFFD93A3A)
