package ee.dogsled.android.inbox

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.AttachmentView
import app.Event
import app.InboxEvent
import app.QuestionDetail
import app.QuestionStatus
import app.Submission
import ee.dogsled.android.R
import ee.dogsled.android.SubmissionStatus
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.screenGutter

@Composable
internal fun QuestionScreen(
    detail: QuestionDetail,
    generation: ULong,
    attachments: List<AttachmentView>,
    dispatch: (Event) -> Unit,
) {
    val form = detail.form
    val writable = form != null && form.writable && form.write != Submission.Pending

    fun send(event: InboxEvent) = dispatch(Event.Inbox(event))
    Column {
        LazyColumn(
            Modifier.weight(1f),
            contentPadding = PaddingValues(BrandTheme.screenGutter),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
        ) {
            item {
                when (val status = detail.status) {
                    is QuestionStatus.Failed -> InboxReadFailure(status.value, form != null, generation, dispatch)
                    is QuestionStatus.Absent -> Text(status.value)
                    is QuestionStatus.Delayed -> Text(status.value)
                    QuestionStatus.Loading -> LoadingContent(stringResource(R.string.loading))
                    QuestionStatus.Ready -> Unit
                }
            }
            if (form == null) return@LazyColumn
            item { SectionHeading(form.title) }
            form.age?.let { item { Text(it, style = MaterialTheme.typography.labelLarge) } }
            form.description?.let { item { Text(it) } }
            items(form.fields, key = { it.id }) { field -> QuestionField(field, form.question, writable, attachments, dispatch) }
            item {
                OutlinedTextField(
                    value = form.reason,
                    onValueChange = { send(InboxEvent.EditReason(form.question, it)) },
                    enabled = writable,
                    label = { Text(stringResource(R.string.reject_reason)) },
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            item {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
                    OutlinedButton(onClick = { send(InboxEvent.Reject(form.question, generation)) }, enabled = writable) {
                        Text(stringResource(R.string.reject_questions))
                    }
                    form.dismiss?.let { DismissNeedButton(it, dispatch) }
                }
                DismissNeedFailure(form.dismiss, dispatch)
            }
            form.stale?.let { item { Text(it) } }
            item { SubmissionStatus(form.write, dispatch) }
        }
        if (form != null) {
            FlowRow(
                Modifier.fillMaxWidth().padding(horizontal = BrandTheme.screenGutter),
                horizontalArrangement = Arrangement.SpaceBetween,
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                Text(stringResource(R.string.answer_count, form.answered.toLong(), form.total.toLong()))
                Button(onClick = { send(InboxEvent.Submit(form.question, generation)) }, enabled = writable) {
                    Text(stringResource(R.string.submit_answers))
                }
            }
        }
    }
}
