package dev.oxideck.app.ui

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.oxideck.app.R

/** Iron oxide on dark steel. */
private val Colors = darkColorScheme(
    primary = Color(0xFFF08A4B),
    onPrimary = Color(0xFF2B1405),
    primaryContainer = Color(0xFF4A2814),
    onPrimaryContainer = Color(0xFFFFDCC7),
    secondary = Color(0xFFB9C2CC),
    onSecondary = Color(0xFF1F262D),
    secondaryContainer = Color(0xFF2E353D),
    onSecondaryContainer = Color(0xFFDDE4EB),
    background = Color(0xFF111317),
    onBackground = Color(0xFFF1EDE9),
    surface = Color(0xFF111317),
    onSurface = Color(0xFFF1EDE9),
    onSurfaceVariant = Color(0xFFA9B0B8),
    surfaceContainerLow = Color(0xFF17191D),
    surfaceContainer = Color(0xFF1C1F24),
    surfaceContainerHigh = Color(0xFF25292F),
    surfaceContainerHighest = Color(0xFF2E333A),
    outline = Color(0xFF6B737C),
    outlineVariant = Color(0xFF343A41),
)

val Good = Color(0xFF7BC99A)

@OptIn(ExperimentalTextApi::class)
private val Figtree = FontFamily(
    listOf(FontWeight.Normal, FontWeight.Medium, FontWeight.SemiBold, FontWeight.Bold).map {
        Font(R.font.figtree, it, variationSettings = FontVariation.Settings(FontVariation.weight(it.weight)))
    },
)

private val Letters = Typography().run {
    fun TextStyle.own(weight: FontWeight = FontWeight.Normal) = copy(fontFamily = Figtree, fontWeight = weight)
    copy(
        headlineMedium = headlineMedium.own(FontWeight.Bold),
        headlineSmall = headlineSmall.own(FontWeight.Bold),
        titleLarge = titleLarge.own(FontWeight.Bold),
        titleMedium = titleMedium.own(FontWeight.SemiBold),
        bodyLarge = bodyLarge.own(),
        bodyMedium = bodyMedium.own(),
        bodySmall = bodySmall.own(),
        labelLarge = labelLarge.own(FontWeight.SemiBold),
        labelMedium = labelMedium.own(FontWeight.Medium),
        labelSmall = labelSmall.own(FontWeight.Medium),
    )
}

private val Corners = Shapes(medium = RoundedCornerShape(20.dp), large = RoundedCornerShape(26.dp))

@Composable
fun OxiDeckTheme(content: @Composable () -> Unit) =
    MaterialTheme(colorScheme = Colors, typography = Letters, shapes = Corners, content = content)
