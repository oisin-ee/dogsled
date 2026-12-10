package ee.dogsled.android.designsystem.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.dimensionResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import ee.dogsled.android.R

/**
 * The static brand theme. The colors follow the system light or dark setting
 * through Android resources. Headings and large numbers (the display, headline
 * and large title styles) use Nunito 800; row titles, body text and controls use
 * the system font. All keep the Material type scale and follow the user's font size.
 */
@Composable
fun BrandTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = brandColorScheme(),
        typography = brandTypography,
        shapes = brandShapes(),
        content = content,
    )
}

private val headingFamily =
    FontFamily(Font(R.font.brand_nunito, FontWeight.ExtraBold, variationSettings = FontVariation.Settings(FontVariation.weight(800))))

private fun TextStyle.withNunito() = copy(fontFamily = headingFamily, fontWeight = FontWeight.ExtraBold)

private val brandTypography =
    Typography().let { defaults ->
        defaults.copy(
            displayLarge = defaults.displayLarge.withNunito(),
            displayMedium = defaults.displayMedium.withNunito(),
            displaySmall = defaults.displaySmall.withNunito(),
            headlineLarge = defaults.headlineLarge.withNunito(),
            headlineMedium = defaults.headlineMedium.withNunito(),
            headlineSmall = defaults.headlineSmall.withNunito(),
            titleLarge = defaults.titleLarge.withNunito(),
        )
    }

/** The receiver of the layout spacing roles in `Spacing.kt`. */
object BrandTheme

val BrandTheme.running
    @Composable get() = colorResource(R.color.brand_running)

val BrandTheme.waiting
    @Composable get() = colorResource(R.color.brand_waiting)

val BrandTheme.onWaiting
    @Composable get() = colorResource(R.color.brand_on_waiting)

val BrandTheme.waitingSoft
    @Composable get() = colorResource(R.color.brand_waiting_soft)

val BrandTheme.waitingText
    @Composable get() = colorResource(R.color.brand_waiting_text)

@Composable
private fun brandShapes(): Shapes {
    val radius = RoundedCornerShape(dimensionResource(R.dimen.brand_radius))
    return Shapes(extraSmall = radius, small = radius, medium = radius, large = radius, extraLarge = radius)
}
