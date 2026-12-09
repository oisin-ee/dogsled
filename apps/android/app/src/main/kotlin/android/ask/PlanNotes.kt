package ee.dogsled.android.ask

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.Note
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap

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
