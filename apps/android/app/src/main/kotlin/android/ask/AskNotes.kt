package ee.dogsled.android.ask

import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import app.AskBlock
import app.AskIntent
import app.AskView
import app.Editor
import app.Event
import app.FieldInput
import app.Note
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.review.PasteNoteImage
import ee.dogsled.android.review.PlanNote
import ee.dogsled.android.review.PlanNoteDialog

internal fun LazyListScope.askQuestionIndex(
    blocks: List<AskBlock>,
    open: (String) -> Unit,
) {
    val questions = blocks.filterIsInstance<AskBlock.Question>().filter { it.field.input != FieldInput.Info || it.imageAnswer != null }
    if (questions.isEmpty()) return
    item { SectionHeading(stringResource(R.string.ask_question_index)) }
    items(questions) { question ->
        val status = stringResource(if (question.answered) R.string.ask_answered else R.string.ask_unanswered)
        TextButton(onClick = { open(question.field.id) }) {
            Text(stringResource(R.string.ask_question_state, question.field.question, status))
        }
    }
}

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
