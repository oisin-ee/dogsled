package ee.dogsled.android.designsystem.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.platform.LocalDensity

/**
 * True at the largest text sizes. A row of controls there stacks or scrolls, so that its
 * labels keep whole words.
 */
val BrandTheme.largeText: Boolean
    @Composable
    @ReadOnlyComposable
    get() = LocalDensity.current.fontScale >= 1.5f
