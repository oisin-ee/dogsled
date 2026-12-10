package ee.dogsled.android.message

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.window.PopupProperties
import app.Event
import app.MessageDraft
import app.ThreadComposer
import app.ThreadEvent
import app.ThreadIntent
import ee.dogsled.android.R
import ee.dogsled.android.ask.AttachmentPreview
import ee.dogsled.android.designsystem.components.InlineFailure
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.media.rememberPhotoAttachment

@Composable
internal fun ThreadDraft(
    composer: ThreadComposer,
    draft: MessageDraft,
    title: String?,
    identity: ULong,
    dispatch: (Event) -> Unit,
) {
    key(draft.generation) {
        fun act(intent: ThreadIntent) = dispatch(Event.Thread(ThreadEvent.Act(draft.generation, intent)))
        val photo =
            rememberPhotoAttachment { type, bytes ->
                if (composer.writable && !composer.uploading) act(ThreadIntent.AttachImage(type, bytes))
            }
        val surface = MaterialTheme.colorScheme.surface
        OutlinedCard(
            Modifier.fillMaxWidth(),
            colors = CardDefaults.outlinedCardColors(containerColor = surface),
        ) {
            Box {
                TextField(
                    value = draft.text,
                    onValueChange = { act(ThreadIntent.EditDraft(it)) },
                    enabled = composer.writable,
                    label = {
                        Text(
                            title?.let { stringResource(R.string.message_recipient, it) } ?: stringResource(R.string.message),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    },
                    modifier = Modifier.fillMaxWidth(),
                    maxLines = 4,
                    colors =
                        TextFieldDefaults.colors(
                            focusedContainerColor = surface,
                            unfocusedContainerColor = surface,
                            disabledContainerColor = surface,
                            focusedIndicatorColor = MaterialTheme.colorScheme.primary,
                            unfocusedIndicatorColor = surface,
                            disabledIndicatorColor = surface,
                        ),
                )
                val commands = composer.commands
                if (commands != null) {
                    var hidden by remember(commands.query) { mutableStateOf(false) }
                    DropdownMenu(
                        expanded = !hidden && (commands.loading || commands.choices.isNotEmpty()),
                        onDismissRequest = { hidden = true },
                        properties = PopupProperties(focusable = false),
                    ) {
                        if (commands.loading) {
                            LoadingLabel(
                                stringResource(R.string.loading_commands),
                                Modifier.padding(BrandTheme.compactGap),
                            )
                        }
                        for (choice in commands.choices) {
                            DropdownMenuItem(
                                text = {
                                    Column {
                                        Text(stringResource(R.string.command_choice, choice.name))
                                        choice.description?.let { Text(it, style = MaterialTheme.typography.labelMedium) }
                                    }
                                },
                                onClick = { act(ThreadIntent.EditDraft("/${choice.name} ")) },
                            )
                        }
                    }
                }
            }
            ThreadAttachments(composer, dispatch, ::act)
            if (photo.failed) InlineFailure(title = stringResource(R.string.image_read_failed))
            Row(
                Modifier.fillMaxWidth().padding(horizontal = BrandTheme.compactGap),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                // The approved composer keeps its chips on the row of the attach and send buttons.
                Row(
                    modifier = Modifier.weight(1f).horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    composer.settings?.let { SessionSettingChips(it, identity, dispatch) }
                }
                IconButton(
                    enabled = composer.writable && !composer.uploading && !photo.busy,
                    onClick = photo.pick,
                ) { Icon(painterResource(R.drawable.symbol_attach), stringResource(R.string.attach_images)) }
                FilledIconButton(
                    enabled = composer.canSend && !photo.busy,
                    onClick = { act(ThreadIntent.Send(draft.revision)) },
                ) { Icon(painterResource(R.drawable.symbol_send), stringResource(R.string.send)) }
            }
            composer.settings?.let { SessionSettingsStatus(it, dispatch) }
        }
    }
}

@Composable
private fun ThreadAttachments(
    composer: ThreadComposer,
    dispatch: (Event) -> Unit,
    act: (ThreadIntent) -> Unit,
) {
    if (composer.uploading) LoadingLabel(stringResource(R.string.uploading_image))
    for ((index, image) in composer.images.withIndex()) {
        val label = stringResource(R.string.attached_image, index + 1)
        if (composer.previewId == image.id) {
            AttachmentPreview(composer.preview, label, dispatch)
            TextButton(onClick = { act(ThreadIntent.Preview(null)) }) { Text(stringResource(R.string.close)) }
        } else {
            TextButton(onClick = { act(ThreadIntent.Preview(image.id)) }) { Text(label) }
        }
        TextButton(
            enabled = composer.writable && !composer.uploading,
            onClick = { act(ThreadIntent.RemoveImage(image.id)) },
        ) { Text(stringResource(R.string.remove_image, index + 1)) }
    }
}
