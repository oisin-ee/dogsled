package ee.dogsled.android.inbox

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import app.Event
import app.InboxEvent
import app.PromptView
import app.Refresh
import app.Submission
import ee.dogsled.android.R
import ee.dogsled.android.SubmissionStatus
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.screenGutter

@Composable
internal fun PromptScreen(
    prompt: PromptView,
    generation: ULong,
    dispatch: (Event) -> Unit,
) {
    val target = prompt.target
    val writable = prompt.writable && prompt.keyWrite != Submission.Pending && prompt.replyWrite != Submission.Pending
    Column {
        LazyColumn(
            Modifier.weight(1f),
            contentPadding = PaddingValues(BrandTheme.screenGutter),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
        ) {
            item { SectionHeading(prompt.title) }
            item {
                when (val refresh = prompt.screenRefresh) {
                    is Refresh.Failed -> InboxReadFailure(refresh.value, prompt.screen != null, generation, dispatch)
                    Refresh.Refreshing -> LoadingContent(stringResource(R.string.loading))
                    Refresh.Idle -> Unit
                }
            }
            prompt.screenNote?.let { item { Text(it) } }
            prompt.screen?.let { item { Text(it, fontFamily = FontFamily.Monospace) } }
            item {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
                    for (key in prompt.keys) {
                        OutlinedButton(
                            enabled = writable && key.allowed,
                            onClick = { dispatch(Event.Inbox(InboxEvent.SendKey(target, key.key, generation))) },
                            modifier = Modifier.semantics { key.label?.let { contentDescription = it } },
                        ) { Text(key.text) }
                    }
                }
            }
            item { SubmissionStatus(prompt.keyWrite, dispatch) }
            item { SubmissionStatus(prompt.replyWrite, dispatch) }
        }
        Column(Modifier.fillMaxWidth().padding(horizontal = BrandTheme.screenGutter)) {
            OutlinedTextField(
                value = prompt.reply,
                onValueChange = { dispatch(Event.Inbox(InboxEvent.EditReply(target, it, generation))) },
                enabled = writable,
                label = { Text(stringResource(R.string.prompt_reply)) },
                modifier = Modifier.fillMaxWidth(),
                maxLines = 3,
            )
            Button(
                enabled = writable && prompt.reply.isNotBlank(),
                onClick = { dispatch(Event.Inbox(InboxEvent.SendReply(target, generation))) },
            ) { Text(stringResource(R.string.send)) }
        }
    }
}
