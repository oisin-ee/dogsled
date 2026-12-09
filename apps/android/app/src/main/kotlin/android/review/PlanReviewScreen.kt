package ee.dogsled.android.review

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.res.stringResource
import app.Actions
import app.Event
import app.Outcome
import app.ReviewEvent
import app.ReviewIntent
import app.ReviewView
import app.Status
import app.Tab
import ee.dogsled.android.LiveFailure
import ee.dogsled.android.R
import ee.dogsled.android.SubmissionStatus
import ee.dogsled.android.designsystem.components.InlineFailure
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.inbox.DismissNeedButton
import ee.dogsled.android.inbox.DismissNeedFailure

@Composable
internal fun PlanReviewScreen(
    review: ReviewView,
    dispatch: (Event) -> Unit,
) {
    // Control identifies the displayed document generation (including revision). Never look up a newer control in a callback.
    fun act(intent: ReviewIntent) = dispatch(Event.Review(ReviewEvent.Act(review.control, intent)))
    val pending = review.status == Status.EDITABLE || review.status == Status.STALE
    val actions = review.actions
    Column {
        LazyColumn(
            Modifier.weight(1f),
            contentPadding = PaddingValues(BrandTheme.screenGutter),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
        ) {
            review.title?.let { item { SectionHeading(it) } }
            item {
                val revision = review.revision?.let { stringResource(R.string.revision_number, it.toLong()) }
                Text(listOfNotNull(revision, review.lead, review.role, review.repository).joinToString(" · "))
            }
            review.notice?.let { item { if (review.status == Status.LOADING) LoadingContent(it) else Text(it) } }
            review.readError?.let { item { LiveFailure(it, review.revision != null, dispatch) } }
            if (pending) {
                item {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
                        val tabs = if (review.hasPrevious) listOf(Tab.PLAN, Tab.CHANGES, Tab.NOTES) else listOf(Tab.PLAN, Tab.NOTES)
                        for (tab in tabs) {
                            FilterChip(selected = review.tab == tab, onClick = { act(ReviewIntent.Tab(tab)) }, label = {
                                Text(
                                    when (tab) {
                                        Tab.PLAN -> stringResource(R.string.plan)
                                        Tab.CHANGES -> stringResource(R.string.changes)
                                        Tab.NOTES -> stringResource(R.string.notes_count, review.notes.size)
                                    },
                                )
                            })
                        }
                    }
                }
            }
            when (review.tab) {
                Tab.PLAN ->
                    review.source?.let { source ->
                        item {
                            key(review.control, review.revision) { PlanText(source, Actions.ANNOTATE in actions, ::act) }
                        }
                    }
                Tab.CHANGES -> review.diff?.let { changes(it, dispatch) }
                Tab.NOTES -> reviewNotes(review, ::act, dispatch)
            }
            review.outcome?.let { outcome ->
                item {
                    when (outcome) {
                        is Outcome.Approved -> {
                            SectionHeading(stringResource(R.string.approved))
                            outcome.value?.let { Text(it) }
                        }
                        is Outcome.ChangesRequested -> {
                            SectionHeading(stringResource(R.string.changes_requested))
                            Text(outcome.value)
                        }
                        Outcome.NotRecorded -> Text(stringResource(R.string.no_outcome))
                    }
                }
            }
            if (review.editor == null) {
                item {
                    ReviewFeedback(
                        review.feedbackMessage,
                        dispatchRetry = if (Actions.RETRY in actions) ({ act(ReviewIntent.Retry) }) else null,
                    )
                }
                item {
                    SubmissionStatus(review.write, dispatch)
                    DismissNeedFailure(review.dismiss, dispatch)
                }
            }
        }
        if (pending && review.editor == null) {
            Column(Modifier.fillMaxWidth().padding(horizontal = BrandTheme.screenGutter)) {
                review.general?.let { general ->
                    val editable = Actions.EDITGENERAL in actions
                    var focused by remember(review.control) { mutableStateOf(false) }
                    OutlinedTextField(
                        value = general,
                        onValueChange = { act(ReviewIntent.EditGeneral(it)) },
                        enabled = editable,
                        label = { Text(stringResource(R.string.general_note)) },
                        maxLines = 3,
                        modifier =
                            Modifier.fillMaxWidth().onFocusChanged {
                                if (focused && !it.isFocused && editable) act(ReviewIntent.BlurGeneral)
                                focused = it.isFocused
                            },
                    )
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
                    OutlinedButton(enabled = Actions.REQUESTCHANGES in actions, onClick = { act(ReviewIntent.RequestChanges) }) {
                        Text(stringResource(R.string.request_changes))
                    }
                    review.dismiss?.let { DismissNeedButton(it, dispatch) }
                    Button(enabled = Actions.APPROVE in actions, onClick = { act(ReviewIntent.Approve(null)) }) {
                        Text(stringResource(R.string.approve_plan))
                    }
                }
            }
        }
    }
    review.editor?.let { editor ->
        key(review.control, editor.instance) { NoteEditor(editor, review, ::act, dispatch) }
    }
}

@Composable
internal fun ReviewFeedback(
    message: String?,
    dispatchRetry: (() -> Unit)?,
) {
    // The core owns the words for a refused, unconfirmed or invalid change.
    message?.let { InlineFailure(title = it) }
    if (dispatchRetry != null) TextButton(onClick = dispatchRetry) { Text(stringResource(R.string.retry)) }
}
