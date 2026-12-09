package ee.dogsled.android.review

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.Actions
import app.Editor
import app.Event
import app.Note
import app.ReviewIntent
import app.ReviewView
import ee.dogsled.android.R
import ee.dogsled.android.SubmissionStatus
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.inbox.AttachmentPreview

internal fun LazyListScope.reviewNotes(
    view: ReviewView,
    act: (ReviewIntent) -> Unit,
    dispatch: (Event) -> Unit,
) {
    val annotate = Actions.ANNOTATE in view.actions
    if (annotate && view.notes.isEmpty()) item { Text(stringResource(R.string.select_passage)) }
    items(view.notes, key = { it.id }) { note ->
        PlanNote(note, annotate, { act(ReviewIntent.Edit(note.id)) }, { act(ReviewIntent.Delete(note.id)) }) {
            NoteImages(note.images, view, act, dispatch)
        }
    }
}

@Composable
internal fun PlanNote(
    note: Note,
    editable: Boolean,
    edit: () -> Unit,
    delete: () -> Unit,
    images: @Composable () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
        Text(note.quote, style = MaterialTheme.typography.titleMedium)
        Text(note.comment)
        images()
        if (editable) {
            FlowRow {
                TextButton(onClick = edit) { Text(stringResource(R.string.edit_note)) }
                TextButton(onClick = delete) { Text(stringResource(R.string.delete_note)) }
            }
        }
    }
}

@Composable
internal fun NoteEditor(
    editor: Editor,
    review: ReviewView,
    act: (ReviewIntent) -> Unit,
    dispatch: (Event) -> Unit,
) {
    val instance = editor.instance
    val actions = review.actions
    val cancel = Actions.CANCEL in actions
    val save = Actions.SAVE in actions
    PlanNoteDialog(
        note = editor.note,
        editable = save || review.uploadRemaining != null,
        edit = { act(ReviewIntent.Comment(instance, it)) },
        save = if (save) ({ act(ReviewIntent.Save(instance)) }) else null,
        cancel = if (cancel) ({ act(ReviewIntent.Cancel(instance)) }) else null,
    ) {
        NoteImages(editor.note.images, review, act, dispatch)
        for (index in editor.note.images.indices) {
            TextButton(enabled = Actions.UPLOAD in actions, onClick = { act(ReviewIntent.RemoveImage(instance, index.toUInt())) }) {
                Text(stringResource(R.string.remove_image, index + 1))
            }
        }
        PasteNoteImage(enabled = Actions.UPLOAD in actions) { act(ReviewIntent.Upload(instance, listOf(it))) }
        TextButton(enabled = Actions.QUOTE in actions, onClick = { act(ReviewIntent.Quote(instance)) }) {
            Text(stringResource(R.string.quote_note))
        }
        ReviewFeedback(
            review.feedbackMessage,
            dispatchRetry = if (Actions.RETRY in actions) ({ act(ReviewIntent.Retry) }) else null,
        )
        SubmissionStatus(review.write, dispatch)
    }
}

@Composable
internal fun PlanNoteDialog(
    note: Note,
    editable: Boolean,
    edit: (String) -> Unit,
    save: (() -> Unit)?,
    cancel: (() -> Unit)?,
    details: @Composable () -> Unit,
) {
    AlertDialog(
        onDismissRequest = { cancel?.invoke() },
        title = { Text(stringResource(R.string.note)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
                Text(note.quote)
                OutlinedTextField(
                    value = note.comment,
                    onValueChange = edit,
                    enabled = editable,
                    label = { Text(stringResource(R.string.note)) },
                    modifier = Modifier.fillMaxWidth(),
                )
                details()
            }
        },
        confirmButton = {
            Button(enabled = save != null, onClick = { save?.invoke() }) { Text(stringResource(R.string.save_note)) }
        },
        dismissButton = {
            TextButton(enabled = cancel != null, onClick = { cancel?.invoke() }) { Text(stringResource(R.string.cancel)) }
        },
    )
}

@Composable
private fun NoteImages(
    paths: List<String>,
    view: ReviewView,
    act: (ReviewIntent) -> Unit,
    dispatch: (Event) -> Unit,
) {
    for (path in paths) {
        val name = path.substringAfterLast('/')
        val image = view.images.find { it.name == name }
        if (image == null && name.isNotEmpty()) LaunchedEffect(view.control, name) { act(ReviewIntent.ShowImage(name)) }
        AttachmentPreview(image?.state, name, dispatch)
    }
}
