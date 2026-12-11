package ee.dogsled.android.ask

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import app.AskPassage
import app.Change
import app.Diff
import app.Event
import app.Note
import ee.dogsled.android.R
import ee.dogsled.android.RegionFailure
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.MarkdownText
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap

/**
 * Plan prose as the Markdown passages that the core splits it into. Holding a passage notes
 * its source lines, so a passage is not a navigation surface and its links open nothing.
 */
@Composable
internal fun PlanProse(
    passages: List<AskPassage>,
    notes: List<Note>,
    note: ((AskPassage) -> Unit)?,
) {
    val highlight = MaterialTheme.colorScheme.secondaryContainer
    val shape = MaterialTheme.shapes.extraSmall
    val style = MaterialTheme.typography.bodyLarge
    val haptics = LocalHapticFeedback.current
    val label = stringResource(R.string.add_note)
    val current by rememberUpdatedState(note)
    Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
        for (passage in passages) {
            val marked = notes.any { it.startLine <= passage.endLine && passage.startLine <= it.endLine }
            val mark = if (marked) Modifier.background(highlight, shape) else Modifier
            if (note == null) {
                SelectionContainer { MarkdownText(passage.text, mark, style, linkColor = null) }
            } else {
                val hold =
                    mark
                        .pointerInput(passage) {
                            detectTapGestures(onLongPress = {
                                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                                current?.invoke(passage)
                            })
                        }.semantics {
                            onLongClick(label) {
                                current?.invoke(passage)
                                true
                            }
                        }
                MarkdownText(passage.text, hold, style, linkColor = null)
            }
        }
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
