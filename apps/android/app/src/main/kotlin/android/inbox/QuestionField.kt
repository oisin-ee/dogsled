package ee.dogsled.android.inbox

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import app.AttachmentView
import app.Event
import app.FieldInput
import app.FieldView
import app.InboxEvent
import app.MediaPlacement
import app.MediaView
import app.OptionView
import app.QuestionKey
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap

@Composable
internal fun QuestionField(
    field: FieldView,
    question: QuestionKey,
    writable: Boolean,
    attachments: List<AttachmentView>,
    dispatch: (Event) -> Unit,
) = QuestionField(
    field = field,
    title = stringResource(R.string.field_number, field.number.toLong(), field.question),
    writable = writable,
    choose = { dispatch(Event.Inbox(InboxEvent.Choose(question, field.id, it))) },
    editText = { dispatch(Event.Inbox(InboxEvent.EditText(question, field.id, it))) },
    editNote = { label, note -> dispatch(Event.Inbox(InboxEvent.EditNote(question, field.id, label, note))) },
    mediaContent = { FieldMedia(it, question, attachments, dispatch) },
)

@Composable
internal fun QuestionField(
    field: FieldView,
    title: String,
    writable: Boolean,
    choose: (String) -> Unit,
    editText: (String) -> Unit,
    editNote: (String, String) -> Unit,
    mediaContent: @Composable (MediaView) -> Unit,
    answerContent: @Composable () -> Unit = {},
) {
    Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
        Text(title, style = MaterialTheme.typography.titleMedium)
        field.context?.let { Text(it) }
        field.content?.let { Text(it.source) }
        val media = field.media
        val above = field.mediaPlacement == MediaPlacement.ABOVE
        if (media != null && above) mediaContent(media)
        when (val input = field.input) {
            is FieldInput.Single, is FieldInput.Multi -> {
                val options = if (input is FieldInput.Single) input.value else (input as FieldInput.Multi).value
                for (option in options) {
                    AnswerOption(
                        option = option,
                        multi = input is FieldInput.Multi,
                        enabled = writable,
                        choose = { choose(option.label) },
                        editNote = { editNote(option.label, it) },
                    )
                }
            }

            is FieldInput.Text -> {
                OutlinedTextField(
                    value = input.value,
                    onValueChange = editText,
                    label = { Text(stringResource(R.string.answer)) },
                    enabled = writable,
                    modifier = Modifier.fillMaxWidth(),
                )
            }

            is FieldInput.Unsupported -> {
                Text(input.value)
            }

            FieldInput.Info -> {}
        }
        answerContent()
        if (media != null && !above) mediaContent(media)
    }
}

@Composable
private fun AnswerOption(
    option: OptionView,
    multi: Boolean,
    enabled: Boolean,
    choose: () -> Unit,
    editNote: (String) -> Unit,
) {
    val select =
        if (multi) {
            Modifier.toggleable(option.selected, enabled, Role.Checkbox) { choose() }
        } else {
            Modifier.selectable(
                selected = option.selected,
                enabled = enabled,
                role = Role.RadioButton,
                onClick = choose,
            )
        }
    Row(
        Modifier.fillMaxWidth().then(select),
        horizontalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (multi) {
            Checkbox(checked = option.selected, onCheckedChange = null, enabled = enabled)
        } else {
            RadioButton(selected = option.selected, onClick = null, enabled = enabled)
        }
        Text(if (option.recommended) stringResource(R.string.recommended_choice, option.label) else option.label)
    }
    option.content?.let { Text(it.source) }
    option.note?.let { note ->
        OutlinedTextField(
            value = note.text,
            onValueChange = editNote,
            enabled = enabled && option.selected,
            label = { Text(note.label) },
            isError = note.missing,
            modifier = Modifier.fillMaxWidth(),
        )
    }
}
