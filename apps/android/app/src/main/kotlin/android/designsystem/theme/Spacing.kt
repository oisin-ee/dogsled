package ee.dogsled.android.designsystem.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.res.dimensionResource
import androidx.compose.ui.unit.Dp
import ee.dogsled.android.R

// Layout spacing only. Material controls keep their own internal geometry.
// Each role is one brand spacing token (`brand/tokens/size.tokens.json`).

/** Space around the content of a screen. */
val BrandTheme.screenGutter: Dp
    @Composable
    @ReadOnlyComposable
    get() = dimensionResource(R.dimen.brand_spacing_large)

/** Space between the sections of a screen. */
val BrandTheme.sectionGap: Dp
    @Composable
    @ReadOnlyComposable
    get() = dimensionResource(R.dimen.brand_spacing_large)

/** Space between the items of a stack. */
val BrandTheme.contentGap: Dp
    @Composable
    @ReadOnlyComposable
    get() = dimensionResource(R.dimen.brand_spacing_medium)

/** Space between closely related items, such as an icon and its label. */
val BrandTheme.compactGap: Dp
    @Composable
    @ReadOnlyComposable
    get() = dimensionResource(R.dimen.brand_spacing_small)
