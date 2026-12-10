package ee.dogsled.android.ask

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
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
import ee.dogsled.android.designsystem.theme.waitingSoft
import ee.dogsled.android.designsystem.theme.waitingText
import ee.dogsled.android.inbox.DismissNeedFailure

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
            var jumpTo by remember(view.control) { mutableStateOf<String?>(null) }
            LaunchedEffect(view.tab, data.revision, data.outcome, data.dismissed, data.withdrawn) {
                val field = jumpTo
                jumpTo = null
                val block =
                    if (field == null || view.tab != Tab.PLAN) {
                        -1
                    } else {
                        data.blocks.indexOfFirst {
                            it is AskBlock.Question && it.field.id == field
                        }
                    }
                list.scrollToItem(block + 1) // The header is the first item.
            }
            LaunchedEffect(view.submission) {
                if (view.editor == null && view.submission is AskSubmission.Failed) list.scrollToItem(0)
            }
            Column {
                LazyColumn(
                    Modifier.weight(1f),
                    state = list,
                    contentPadding = PaddingValues(BrandTheme.screenGutter),
                    verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
                ) {
                    item {
                        Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
                            AskHeader(data, view, ::act)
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
                            askDocument(data, view, ::act, dispatch)
                        }

                        Tab.CHANGES -> {
                            askSettled(data.settled, data.revision)
                            view.diff?.let { changes(it, dispatch) }
                            if (view.diff is Diff.Failed) item { RetryAsk { act(AskIntent.Retry) } }
                        }

                        Tab.NOTES -> {
                            askQuestionIndex(data.blocks) { field ->
                                jumpTo = field
                                act(AskIntent.Tab(Tab.PLAN))
                            }
                            askNotes(data.notes, view, ::act, dispatch)
                        }
                    }
                    if (view.writable || data.general.isNotBlank()) item { AskGeneralNote(data, view.writable, ::act) }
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
private fun AskHeader(
    data: AskData,
    view: AskView,
    act: (AskIntent) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
        ) {
            view.lead?.let { lead ->
                Row(
                    horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Image(painterResource(R.drawable.brand_momo_head), contentDescription = null, modifier = Modifier.size(24.dp))
                    Text(lead, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            if (data.outcome == null && !data.withdrawn && !data.dismissed && (view.writable || view.dismiss != null)) {
                Surface(shape = MaterialTheme.shapes.small, color = BrandTheme.waitingSoft, contentColor = BrandTheme.waitingText) {
                    Text(
                        stringResource(R.string.needs_you),
                        modifier = Modifier.padding(horizontal = BrandTheme.compactGap, vertical = 4.dp),
                        style = MaterialTheme.typography.labelMedium,
                    )
                }
            }
        }
        SectionHeading(data.title)
        val metadata =
            if (data.path != null) {
                val open = (data.total.toLong() - data.answered.toLong()).coerceAtLeast(0L)
                listOfNotNull(
                    stringResource(R.string.revision_number, data.revision.toLong()),
                    if (open > 0) pluralStringResource(R.plurals.ask_open_questions, open.toInt(), open) else null,
                    view.repository,
                )
            } else {
                listOfNotNull(
                    pluralStringResource(R.plurals.ask_questions, data.total.toInt(), data.total.toLong()),
                    view.repository,
                )
            }
        Text(metadata.joinToString(" · "), style = MaterialTheme.typography.labelLarge)
        data.path?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
        data.description?.let { Text(it) }
        if (data.path != null) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
                val tabs = if (data.hasPrevious) listOf(Tab.PLAN, Tab.CHANGES, Tab.NOTES) else listOf(Tab.PLAN, Tab.NOTES)
                for (tab in tabs) {
                    FilterChip(
                        selected = view.tab == tab,
                        onClick = { act(AskIntent.Tab(tab)) },
                        label = {
                            Text(
                                when (tab) {
                                    Tab.PLAN -> stringResource(R.string.ask_document)
                                    Tab.CHANGES -> stringResource(R.string.changes)
                                    Tab.NOTES -> stringResource(R.string.notes_count, data.notes.size)
                                },
                            )
                        },
                    )
                }
            }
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
