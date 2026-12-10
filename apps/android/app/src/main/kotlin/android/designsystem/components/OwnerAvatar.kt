package ee.dogsled.android.designsystem.components

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import ee.dogsled.android.R

@Composable
internal fun OwnerAvatar(modifier: Modifier = Modifier) {
    // C2: owner initials.
    Surface(
        modifier = modifier,
        shape = CircleShape,
        color = MaterialTheme.colorScheme.inverseSurface,
        contentColor = MaterialTheme.colorScheme.inverseOnSurface,
    ) {
        Icon(painterResource(R.drawable.symbol_account), contentDescription = null, modifier = Modifier.size(32.dp).padding(6.dp))
    }
}
