package ee.dogsled.android.ask

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.AskBlock
import app.AskData
import app.AskDocument
import app.AskEvent
import app.AskFailure
import app.AskIntent
import app.AskSubmission
import app.AskView
import app.Diff
import app.Event
import app.Refresh
import app.Submission
import app.Tab
import ee.dogsled.android.InlineErrorNotice
import ee.dogsled.android.R
import ee.dogsled.android.RefreshNotice
import ee.dogsled.android.RegionFailure
import ee.dogsled.android.RequestErrorNotice
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.inbox.DismissNeedFailure
import ee.dogsled.android.message.NeedsYouLabel

@Composable
internal fun AskScreen(
    view: AskView,
    dispatch: (Event) -> Unit,
) {
    // Echo the displayed control. Core ties its generation to the document revision.
    fun act(intent: AskIntent) = dispatch(Event.Ask(AskEvent.Act(view.control, intent)))
    when (val document = view.document) {
        AskDocument.Loading -> {
            LoadingContent(stringResource(R.string.loading), Modifier.padding(BrandTheme.screenGutter))
        }

        is AskDocument.Failed -> {
            Column(Modifier.padding(BrandTheme.screenGutter)) {
                RegionFailure(document.value, dispatch)
                RetryAsk { act(AskIntent.Retry) }
            }
        }

        is AskDocument.Ready -> {
            val data = document.data
            val list = rememberLazyListState()
            var questions by rememberSaveable(view.control.key.host, view.control.key.id, data.revision.toLong()) { mutableStateOf(false) }
            val plan = data.path != null
            LaunchedEffect(view.tab, questions, data.revision, data.outcome, data.dismissed, data.withdrawn) {
                list.scrollToItem(0)
            }
            LaunchedEffect(view.submission) {
                if (view.editor == null && view.submission is AskSubmission.Failed) list.scrollToItem(0)
            }
            Column {
                if (plan) {
                    AskSegments(view.tab, questions, data, ::act) { questions = it }
                }
                LazyColumn(
                    Modifier.weight(1f),
                    state = list,
                    contentPadding = PaddingValues(BrandTheme.screenGutter),
                    verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
                ) {
                    item {
                        Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
                            if (!plan) {
                                QuestionLead(data, view)
                            } else if (view.tab == Tab.PLAN && !questions) {
                                SectionHeading(data.title)
                                data.description?.let { Text(it) }
                            }
                            if (document.refresh != Refresh.Idle) {
                                RefreshNotice(document.refresh, dispatch)
                                if (document.refresh is Refresh.Failed) RetryAsk { act(AskIntent.Retry) }
                            }
                            if (view.editor == null && view.submission is AskSubmission.Failed) AskWriteStatus(view.submission, dispatch)
                            if (view.dismiss?.state is Submission.Failed) DismissNeedFailure(view.dismiss, dispatch)
                            if (data.outcome != null || data.withdrawn || data.dismissed) AskResult(data)
                        }
                    }
                    when (view.tab) {
                        Tab.PLAN -> {
                            val blocks =
                                when {
                                    !plan -> data.blocks
                                    questions -> data.blocks.filterIsInstance<AskBlock.Question>()
                                    else -> data.blocks.filterIsInstance<AskBlock.Prose>()
                                }
                            if (plan && questions) {
                                item { Text(stringResource(R.string.answer_count, data.answered.toLong(), data.total.toLong())) }
                            }
                            askDocument(blocks, data, view, ::act, dispatch, standalone = !plan)
                            if (plan && !questions && view.writable) {
                                item { Text(stringResource(R.string.select_passage), style = MaterialTheme.typography.bodySmall) }
                            }
                        }

                        Tab.CHANGES -> {
                            askSettled(data.settled, data.revision)
                            view.diff?.let { changes(it, dispatch) }
                            if (view.diff is Diff.Failed) item { RetryAsk { act(AskIntent.Retry) } }
                        }

                        Tab.NOTES -> {
                            askNotes(data.notes, view, ::act, dispatch)
                        }
                    }
                    if (!plan && (view.writable || data.general.isNotBlank())) item { AskGeneralNote(data, view.writable, ::act) }
                }
                AskDecisionBar(data, view, ::act, dispatch)
            }
            view.editor?.let { editor ->
                key(view.control, editor.instance) { AskNoteEditor(editor, view, ::act, dispatch) }
            }
        }
    }
}

@Composable
private fun QuestionLead(
    data: AskData,
    view: AskView,
) {
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Surface(shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainer) {
            Image(painterResource(R.drawable.brand_momo_head), contentDescription = null, modifier = Modifier.size(36.dp))
        }
        Column(Modifier.weight(1f)) {
            Text(view.lead ?: data.pane, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val metadata = listOfNotNull(view.repository, view.age)
            if (metadata.isNotEmpty()) {
                Text(
                    metadata.joinToString(stringResource(R.string.thread_summary_separator)),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        if (data.outcome == null && !data.withdrawn && !data.dismissed && (view.writable || view.dismiss != null)) NeedsYouLabel()
    }
    // A form of several questions keeps its title above them, as on the web.
    if (data.total != 1u) Text(data.title, style = MaterialTheme.typography.headlineSmall)
    data.description?.let { Text(it) }
}

@Composable
private fun AskSegments(
    tab: Tab,
    questions: Boolean,
    data: AskData,
    act: (AskIntent) -> Unit,
    showQuestions: (Boolean) -> Unit,
) {
    val labels =
        listOf(
            stringResource(R.string.ask_plan),
            stringResource(R.string.ask_questions_count, data.total.toLong()),
            stringResource(R.string.notes_count, data.notes.size),
        )
    val selected =
        when (tab) {
            Tab.PLAN -> if (questions) 1 else 0
            Tab.NOTES -> 2
            Tab.CHANGES -> null
        }
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = BrandTheme.screenGutter)) {
        for ((index, label) in labels.withIndex()) {
            SegmentedButton(
                selected = selected == index,
                onClick = {
                    showQuestions(index == 1)
                    val next = if (index == 2) Tab.NOTES else Tab.PLAN
                    if (tab != next) act(AskIntent.Tab(next))
                },
                shape = SegmentedButtonDefaults.itemShape(index, labels.size),
                icon = {},
            ) { Text(label) }
        }
    }
}

@Composable
private fun RetryAsk(retry: () -> Unit) {
    TextButton(onClick = retry) { Text(stringResource(R.string.retry)) }
}

@Composable
internal fun AskWriteStatus(
    submission: AskSubmission,
    dispatch: (Event) -> Unit,
) {
    when (submission) {
        AskSubmission.Idle -> {}

        AskSubmission.Pending -> {
            LoadingLabel(stringResource(R.string.loading))
        }

        is AskSubmission.Failed -> {
            when (val failure = submission.value) {
                is AskFailure.Common -> RequestErrorNotice(failure.value, dispatch)
                is AskFailure.Declared -> InlineErrorNotice(failure.view, dispatch)
            }
        }
    }
}
