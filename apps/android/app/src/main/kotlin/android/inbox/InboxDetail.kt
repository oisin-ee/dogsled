package ee.dogsled.android.inbox

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleStartEffect
import app.AgentKey
import app.Event
import app.Freshness
import app.InboxDemand
import app.InboxEvent
import app.RequestError
import app.ReviewEvent
import app.ViewModel
import ee.dogsled.android.LiveFailure
import ee.dogsled.android.R
import ee.dogsled.android.ask.AskScreen
import ee.dogsled.android.designsystem.components.EmptyContent
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.failures
import ee.dogsled.android.review.PlanReviewScreen

@Composable
internal fun InboxDetail(
    demand: InboxDemand,
    view: ViewModel,
    dispatch: (Event) -> Unit,
) {
    val agent =
        when (demand) {
            is InboxDemand.Lead -> demand.value
            is InboxDemand.Ask -> AgentKey(demand.host, requireNotNull(demand.pane))
            is InboxDemand.Question -> AgentKey(demand.host, requireNotNull(demand.pane))
            is InboxDemand.Review -> AgentKey(demand.host, requireNotNull(demand.pane))
            else -> return // Only Needs you item routes reach this screen.
        }
    val selected by rememberUpdatedState(view.selection)
    LifecycleStartEffect(demand) {
        if (selected != agent) dispatch(Event.Select(agent))
        dispatch(Event.Inbox(InboxEvent.Observe(demand)))
        onStopOrDispose { dispatch(Event.Inbox(InboxEvent.Observe(InboxDemand.None))) }
    }
    val inbox = view.inbox
    val question = inbox?.question?.takeIf { it.host == agent.host && it.pane == agent.pane }
    val questionId = question?.form?.question?.id
    val prompt = inbox?.prompt?.takeIf { it.target == agent }
    val review = view.review?.takeIf { !it.recorded && it.control.key.host == agent.host && it.pane == agent.pane }
    val ask = view.ask?.takeIf { it.control.key.host == agent.host && it.pane == agent.pane }
    val listError =
        view.reviewListError?.takeIf {
            it.host == agent.host && demand !is InboxDemand.Question && demand !is InboxDemand.Ask && ask == null
        }
    key(demand) {
        if (listError != null) {
            Column(Modifier.padding(BrandTheme.screenGutter)) {
                LiveFailure(listError.error, prompt != null || review?.revision != null, dispatch)
                TextButton(onClick = { dispatch(Event.Review(ReviewEvent.RetryList(listError.host, listError.request))) }) {
                    Text(stringResource(R.string.retry))
                }
            }
        }
        when {
            inbox == null || view.selection != agent -> {
                LoadingContent(stringResource(R.string.loading))
            }

            demand is InboxDemand.Ask && ask != null && ask.control.key.id == demand.id -> {
                AskScreen(ask, dispatch)
            }

            demand is InboxDemand.Lead && ask != null -> {
                AskScreen(ask, dispatch)
            }

            demand is InboxDemand.Question && question != null && (question.id == demand.id || questionId == demand.id) -> {
                QuestionScreen(question, inbox.generation, inbox.attachments, dispatch)
            }

            demand is InboxDemand.Lead && review != null -> {
                PlanReviewScreen(review, dispatch)
            }

            demand is InboxDemand.Lead && question != null -> {
                QuestionScreen(question, inbox.generation, inbox.attachments, dispatch)
            }

            demand is InboxDemand.Lead && prompt != null -> {
                PromptScreen(prompt, inbox.generation, dispatch)
            }

            demand is InboxDemand.Review && review != null && review.control.key.id == demand.id -> {
                PlanReviewScreen(review, dispatch)
            }

            listError != null -> {
                Unit
            }

            else -> {
                val live = view.live
                val failures = live.failures(live.portal, live.board, live.agents, live.inbox)
                when {
                    failures.isNotEmpty() -> failures.forEach { LiveFailure(it, false, dispatch) }
                    live.agents != Freshness.Current || live.inbox != Freshness.Current -> LoadingContent(stringResource(R.string.loading))
                    else -> EmptyContent(stringResource(R.string.no_pending_detail), Modifier.padding(BrandTheme.screenGutter))
                }
            }
        }
    }
}

@Composable
internal fun InboxReadFailure(
    error: RequestError,
    retained: Boolean,
    generation: ULong,
    dispatch: (Event) -> Unit,
) {
    LiveFailure(error, retained, dispatch)
    TextButton(onClick = { dispatch(Event.Inbox(InboxEvent.Retry(generation))) }) { Text(stringResource(R.string.retry)) }
}
