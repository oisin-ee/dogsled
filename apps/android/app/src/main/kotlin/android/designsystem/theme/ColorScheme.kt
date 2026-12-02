package ee.dogsled.android.designsystem.theme

import androidx.compose.material3.ColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.colorResource
import ee.dogsled.android.R

/**
 * Every Material 3 role comes from `brand/tokens/android-material*.tokens.json`.
 * Android selects the `values-night` resources while the device uses the dark
 * theme, so one scheme serves both modes. Dynamic color is not used.
 */
@Composable
internal fun brandColorScheme(): ColorScheme =
    ColorScheme(
        primary = colorResource(R.color.brand_android_material_primary),
        onPrimary = colorResource(R.color.brand_android_material_on_primary),
        primaryContainer = colorResource(R.color.brand_android_material_primary_container),
        onPrimaryContainer = colorResource(R.color.brand_android_material_on_primary_container),
        secondary = colorResource(R.color.brand_android_material_secondary),
        onSecondary = colorResource(R.color.brand_android_material_on_secondary),
        secondaryContainer = colorResource(R.color.brand_android_material_secondary_container),
        onSecondaryContainer = colorResource(R.color.brand_android_material_on_secondary_container),
        tertiary = colorResource(R.color.brand_android_material_tertiary),
        onTertiary = colorResource(R.color.brand_android_material_on_tertiary),
        tertiaryContainer = colorResource(R.color.brand_android_material_tertiary_container),
        onTertiaryContainer = colorResource(R.color.brand_android_material_on_tertiary_container),
        background = colorResource(R.color.brand_android_material_background),
        onBackground = colorResource(R.color.brand_android_material_on_background),
        surface = colorResource(R.color.brand_android_material_surface),
        onSurface = colorResource(R.color.brand_android_material_on_surface),
        surfaceVariant = colorResource(R.color.brand_android_material_surface_variant),
        onSurfaceVariant = colorResource(R.color.brand_android_material_on_surface_variant),
        surfaceContainerLowest = colorResource(R.color.brand_android_material_surface_container_lowest),
        surfaceContainerLow = colorResource(R.color.brand_android_material_surface_container_low),
        surfaceContainer = colorResource(R.color.brand_android_material_surface_container),
        surfaceContainerHigh = colorResource(R.color.brand_android_material_surface_container_high),
        surfaceContainerHighest = colorResource(R.color.brand_android_material_surface_container_highest),
        surfaceDim = colorResource(R.color.brand_android_material_surface_dim),
        surfaceBright = colorResource(R.color.brand_android_material_surface_bright),
        outline = colorResource(R.color.brand_android_material_outline),
        outlineVariant = colorResource(R.color.brand_android_material_outline_variant),
        error = colorResource(R.color.brand_android_material_error),
        onError = colorResource(R.color.brand_android_material_on_error),
        errorContainer = colorResource(R.color.brand_android_material_error_container),
        onErrorContainer = colorResource(R.color.brand_android_material_on_error_container),
        inverseSurface = colorResource(R.color.brand_android_material_inverse_surface),
        inverseOnSurface = colorResource(R.color.brand_android_material_inverse_on_surface),
        inversePrimary = colorResource(R.color.brand_android_material_inverse_primary),
        surfaceTint = colorResource(R.color.brand_android_material_surface_tint),
        primaryFixed = colorResource(R.color.brand_android_material_primary_fixed),
        primaryFixedDim = colorResource(R.color.brand_android_material_primary_fixed_dim),
        onPrimaryFixed = colorResource(R.color.brand_android_material_on_primary_fixed),
        onPrimaryFixedVariant = colorResource(R.color.brand_android_material_on_primary_fixed_variant),
        secondaryFixed = colorResource(R.color.brand_android_material_secondary_fixed),
        secondaryFixedDim = colorResource(R.color.brand_android_material_secondary_fixed_dim),
        onSecondaryFixed = colorResource(R.color.brand_android_material_on_secondary_fixed),
        onSecondaryFixedVariant = colorResource(R.color.brand_android_material_on_secondary_fixed_variant),
        tertiaryFixed = colorResource(R.color.brand_android_material_tertiary_fixed),
        tertiaryFixedDim = colorResource(R.color.brand_android_material_tertiary_fixed_dim),
        onTertiaryFixed = colorResource(R.color.brand_android_material_on_tertiary_fixed),
        onTertiaryFixedVariant = colorResource(R.color.brand_android_material_on_tertiary_fixed_variant),
        scrim = Color.Black,
    )
