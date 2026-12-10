package ee.dogsled.android.ask

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import app.Change
import app.Diff
import app.Event
import app.Note
import ee.dogsled.android.R
import ee.dogsled.android.RegionFailure
import ee.dogsled.android.designsystem.components.LoadingContent

@Composable
internal fun SelectablePlanText(
    source: String,
    annotate: Boolean,
    firstLine: ULong,
    notes: List<Note>,
    note: (String, UInt, UInt) -> Unit,
) {
    var selection by remember(source) { mutableStateOf(TextRange.Zero) }
    val highlight = MaterialTheme.colorScheme.secondaryContainer
    val text =
        remember(source, firstLine, notes, highlight) {
            buildAnnotatedString {
                append(source)
                var start = 0
                source.split('\n').forEachIndexed { index, line ->
                    val number = firstLine + index.toULong()
                    val end = start + line.length
                    if (notes.any { number in it.startLine..it.endLine }) addStyle(SpanStyle(background = highlight), start, end)
                    if (line.trimStart().startsWith("#")) addStyle(SpanStyle(fontWeight = FontWeight.Bold), start, end)
                    start = end + 1
                }
            }
        }
    // Only the OS selection handles are local state. The text always comes from this revision.
    BasicTextField(
        value = TextFieldValue(text, selection),
        onValueChange = { selection = it.selection },
        readOnly = true,
        textStyle = MaterialTheme.typography.bodyLarge.copy(color = LocalContentColor.current),
        modifier = Modifier.fillMaxWidth(),
    )
    if (annotate && !selection.collapsed) {
        val quote = source.substring(selection.min, selection.max)
        TextButton(enabled = quote.isNotBlank(), onClick = {
            val start = source.take(selection.min).count { it == '\n' }.toUInt() + 1u
            val end = start + quote.dropLast(1).count { it == '\n' }.toUInt()
            note(quote, start, end)
        }) { Text(stringResource(R.string.add_note)) }
    }
}

internal fun LazyListScope.changes(
    diff: Diff,
    dispatch: (Event) -> Unit,
) {
    when (diff) {
        Diff.Loading -> {
            item { LoadingContent(stringResource(R.string.loading)) }
        }

        Diff.Waiting -> {
            item { Text(stringResource(R.string.waiting_changes)) }
        }

        is Diff.Failed -> {
            item { RegionFailure(diff.value, dispatch) }
        }

        is Diff.Ready -> {
            item { Text("${diff.from} → ${diff.to}", style = MaterialTheme.typography.labelLarge) }
            items(diff.lines) { line ->
                val prefix =
                    when (line.change) {
                        Change.ADDED -> "+"
                        Change.REMOVED -> "−"
                        Change.SAME -> " "
                    }
                Text("$prefix ${line.old ?: ""} ${line.new ?: ""} ${line.text}", fontFamily = FontFamily.Monospace)
            }
        }
    }
}
