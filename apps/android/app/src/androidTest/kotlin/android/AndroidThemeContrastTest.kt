package ee.dogsled.android

import android.content.res.Configuration
import androidx.compose.material3.CheckboxColors
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.RadioButtonColors
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.TextFieldColors
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.core.graphics.ColorUtils
import androidx.test.platform.app.InstrumentationRegistry
import ee.dogsled.android.designsystem.theme.BrandTheme
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized

/**
 * Checks the resolved scheme and the enabled Material control defaults that draw
 * with it, not a second table of token values. Labelled buttons and chips need no
 * boundary (WCAG 1.4.11), so their decorative outlineVariant edge is not gated;
 * the controls whose edge is their only cue are.
 */
@RunWith(Parameterized::class)
class AndroidThemeContrastTest(
    private val nightMode: Int,
) {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun materialForegroundsAndControlBoundariesRemainReadable() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val configuration =
            Configuration(context.resources.configuration).apply {
                uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or nightMode
            }
        lateinit var scheme: ColorScheme
        lateinit var field: TextFieldColors
        lateinit var checkbox: CheckboxColors
        lateinit var radio: RadioButtonColors
        compose.setContent {
            CompositionLocalProvider(
                LocalContext provides context.createConfigurationContext(configuration),
                LocalConfiguration provides configuration,
            ) {
                BrandTheme {
                    scheme = MaterialTheme.colorScheme
                    field = OutlinedTextFieldDefaults.colors()
                    checkbox = CheckboxDefaults.colors()
                    radio = RadioButtonDefaults.colors()
                }
            }
        }
        compose.runOnIdle {
            with(scheme) {
                val textPairs =
                    listOf(
                        "primary" to (onPrimary to primary),
                        "primary container" to (onPrimaryContainer to primaryContainer),
                        "secondary" to (onSecondary to secondary),
                        "secondary container" to (onSecondaryContainer to secondaryContainer),
                        "tertiary" to (onTertiary to tertiary),
                        "tertiary container" to (onTertiaryContainer to tertiaryContainer),
                        "error" to (onError to error),
                        "error container" to (onErrorContainer to errorContainer),
                        "background" to (onBackground to background),
                        "surface variant" to (onSurfaceVariant to surfaceVariant),
                        "inverse surface" to (inverseOnSurface to inverseSurface),
                        "inverse action" to (inversePrimary to inverseSurface),
                    )
                for ((name, pair) in textPairs) contrast(name, pair.first, pair.second, 4.5)
                val surfaces =
                    listOf(
                        surface,
                        surfaceDim,
                        surfaceBright,
                        surfaceContainerLowest,
                        surfaceContainerLow,
                        surfaceContainer,
                        surfaceContainerHigh,
                        surfaceContainerHighest,
                    )
                for ((index, background) in surfaces.withIndex()) {
                    contrast("surface $index", onSurface, background, 4.5)
                    contrast("supporting text $index", onSurfaceVariant, background, 4.5)
                    val edges =
                        listOf(
                            "text field" to field.unfocusedIndicatorColor,
                            "focused text field" to field.focusedIndicatorColor,
                            "error text field" to field.errorIndicatorColor,
                            "unchecked checkbox" to checkbox.uncheckedBorderColor,
                            "checked checkbox" to checkbox.checkedBoxColor,
                            "unselected radio" to radio.unselectedColor,
                            "selected radio" to radio.selectedColor,
                        )
                    for ((control, edge) in edges) contrast("$control edge $index", edge, background, 3.0)
                }
                contrast("checkmark", checkbox.checkedCheckmarkColor, checkbox.checkedBoxColor, 3.0)
                val fixed =
                    listOf(
                        listOf(primaryFixed, primaryFixedDim, onPrimaryFixed, onPrimaryFixedVariant),
                        listOf(secondaryFixed, secondaryFixedDim, onSecondaryFixed, onSecondaryFixedVariant),
                        listOf(tertiaryFixed, tertiaryFixedDim, onTertiaryFixed, onTertiaryFixedVariant),
                    )
                for ((index, roles) in fixed.withIndex()) {
                    for (background in roles.take(2)) {
                        for (foreground in roles.drop(2)) contrast("fixed $index", foreground, background, 4.5)
                    }
                }
            }
        }
    }

    private fun contrast(
        name: String,
        foreground: Color,
        background: Color,
        minimum: Double,
    ) {
        val painted = ColorUtils.compositeColors(foreground.toArgb(), background.toArgb())
        val ratio = ColorUtils.calculateContrast(painted, background.toArgb())
        assertTrue("$name in mode $nightMode: $ratio must be at least $minimum", ratio >= minimum)
    }

    companion object {
        @JvmStatic
        @Parameterized.Parameters(name = "night mode {0}")
        fun modes(): List<Array<Int>> =
            listOf(
                arrayOf(Configuration.UI_MODE_NIGHT_NO),
                arrayOf(Configuration.UI_MODE_NIGHT_YES),
            )
    }
}
