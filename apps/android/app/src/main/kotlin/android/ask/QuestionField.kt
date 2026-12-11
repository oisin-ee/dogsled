package ee.dogsled.android.ask

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import app.ContentView
import app.FieldInput
import app.FieldView
import app.MediaPlacement
import app.MediaView
import app.OptionView
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.MarkdownText
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.contentGap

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
        Text(title, style = MaterialTheme.typography.headlineSmall)
        field.context?.let { Text(it) }
        field.content?.let { QuestionContent(it) }
        val media = field.media
        val above = field.mediaPlacement == MediaPlacement.ABOVE
        if (media != null && above) mediaContent(media)
        when (val input = field.input) {
            is FieldInput.Single, is FieldInput.Multi -> {
                val multi = input is FieldInput.Multi
                val options = if (input is FieldInput.Single) input.value else (input as FieldInput.Multi).value
                Column(
                    modifier = if (multi) Modifier else Modifier.selectableGroup(),
                    verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
                ) {
                    for (option in options) {
                        AnswerOption(
                            option = option,
                            multi = multi,
                            enabled = writable,
                            choose = { choose(option.label) },
                            editNote = { editNote(option.label, it) },
                        )
                    }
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
    val scheme = MaterialTheme.colorScheme
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = if (option.selected) scheme.secondaryContainer else scheme.surface,
        contentColor = scheme.onSurface,
        border = BorderStroke(1.dp, if (option.selected) scheme.primary else scheme.outline),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .then(select)
                .heightIn(min = 48.dp)
                .padding(BrandTheme.compactGap),
            horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (multi) {
                Checkbox(checked = option.selected, onCheckedChange = null, enabled = enabled)
            } else {
                RadioButton(selected = option.selected, onClick = null, enabled = enabled)
            }
            Text(option.label, modifier = Modifier.weight(1f))
            if (option.recommended) {
                // The approved mark: a sparkle and the word, in the primary colour.
                Row(
                    horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(painterResource(R.drawable.symbol_model), null, Modifier.size(14.dp), tint = scheme.primary)
                    Text(stringResource(R.string.recommended), color = scheme.primary, style = MaterialTheme.typography.labelMedium)
                }
            }
        }
    }
    option.content?.let { QuestionContent(it) }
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

/** Content that the agent marks as Markdown renders; other content shows its source. */
@Composable
private fun QuestionContent(content: ContentView) {
    if (content.markdown) {
        MarkdownText(content.source, style = MaterialTheme.typography.bodyLarge)
    } else {
        Text(content.source, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodyMedium)
    }
}
