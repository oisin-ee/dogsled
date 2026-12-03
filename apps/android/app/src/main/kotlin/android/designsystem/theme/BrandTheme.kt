package ee.dogsled.android.designsystem.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.dimensionResource
import ee.dogsled.android.R

/**
 * The static brand theme. The colors follow the system light or dark setting
 * through Android resources. Text uses the Material type scale with the
 * system font, so it scales with the user's font size.
 */
@Composable
fun BrandTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = brandColorScheme(),
        typography = Typography(),
        shapes = brandShapes(),
        content = content,
    )
}

/** The receiver of the layout spacing roles in `Spacing.kt`. */
object BrandTheme

@Composable
private fun brandShapes(): Shapes {
    val radius = RoundedCornerShape(dimensionResource(R.dimen.brand_radius))
    return Shapes(extraSmall = radius, small = radius, medium = radius, large = radius, extraLarge = radius)
}
