package ee.dogsled.android.designsystem.components

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics

/** A title that screen readers announce as a heading. */
@Composable
fun SectionHeading(
    title: String,
    modifier: Modifier = Modifier,
) {
    Text(title, modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
}
