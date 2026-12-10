package ee.dogsled.android.ask

import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import app.AskIntent
import app.AskView
import app.Editor
import app.Event
import app.Note
import ee.dogsled.android.R

internal fun LazyListScope.askNotes(
    notes: List<Note>,
    view: AskView,
    act: (AskIntent) -> Unit,
    dispatch: (Event) -> Unit,
) {
    if (notes.isEmpty()) item { Text(stringResource(if (view.writable) R.string.select_passage else R.string.ask_no_notes)) }
    items(notes, key = { it.id }) { note ->
        PlanNote(note, view.writable, { act(AskIntent.EditNote(note.id)) }, { act(AskIntent.DeleteNote(note.id)) }) {
            AskImages(note.images, view, act, dispatch)
        }
    }
}

@Composable
internal fun AskNoteEditor(
    editor: Editor,
    view: AskView,
    act: (AskIntent) -> Unit,
    dispatch: (Event) -> Unit,
) {
    val instance = editor.instance
    val save = view.writable && (editor.note.comment.isNotBlank() || editor.note.images.isNotEmpty())
    PlanNoteDialog(
        note = editor.note,
        editable = view.writable,
        edit = { act(AskIntent.NoteComment(instance, it)) },
        save = if (save) ({ act(AskIntent.SaveNote(instance)) }) else null,
        cancel = if (view.writable) ({ act(AskIntent.CancelNote(instance)) }) else null,
    ) {
        AskImages(editor.note.images, view, act, dispatch) { act(AskIntent.RemoveNoteImage(instance, it)) }
        PasteNoteImage(view.writable) { act(AskIntent.UploadNoteImages(instance, listOf(it))) }
        AskWriteStatus(view.submission, dispatch)
    }
}
