package ee.dogsled.android.designsystem.components

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.dp
import ee.dogsled.android.R

@Composable
internal fun OwnerAvatar(
    initials: String?,
    name: String?,
    modifier: Modifier = Modifier,
) {
    Surface(
        modifier = if (name == null) modifier else modifier.clearAndSetSemantics { contentDescription = name },
        shape = CircleShape,
        color = MaterialTheme.colorScheme.inverseSurface,
        contentColor = MaterialTheme.colorScheme.inverseOnSurface,
    ) {
        Box(Modifier.defaultMinSize(minWidth = 32.dp, minHeight = 32.dp).padding(6.dp), contentAlignment = Alignment.Center) {
            if (initials.isNullOrBlank()) {
                Icon(painterResource(R.drawable.symbol_account), contentDescription = null)
            } else {
                Text(initials, style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}
