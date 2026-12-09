package ee.dogsled.android.designsystem.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap

/**
 * A region that is loading: Momo and Kaya ride the sled above the label. Screen
 * readers announce the label.
 */
@Composable
fun LoadingContent(
    label: String,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
    ) {
        SledScene()
        Text(label)
    }
}

/** Inline words for work in progress, after the small sled on its track. */
@Composable
fun LoadingLabel(
    label: String,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
    ) {
        SledTrack()
        Text(label)
    }
}
