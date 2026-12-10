package ee.dogsled.android.inbox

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
import app.ViewModel
import ee.dogsled.android.LiveFailure
import ee.dogsled.android.R
import ee.dogsled.android.ask.AskScreen
import ee.dogsled.android.designsystem.components.EmptyContent
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.failures

@Composable
internal fun InboxDetail(
    demand: InboxDemand,
    view: ViewModel,
    askAge: String?,
    dispatch: (Event) -> Unit,
) {
    val agent =
        when (demand) {
            is InboxDemand.Lead -> demand.value
            is InboxDemand.Ask -> demand.pane?.let { AgentKey(demand.host, it) }
            else -> return // Only Needs you item routes reach this screen.
        }
    val selected by rememberUpdatedState(view.selection)
    LifecycleStartEffect(demand) {
        if (agent != null && selected != agent) dispatch(Event.Select(agent))
        dispatch(Event.Inbox(InboxEvent.Observe(demand)))
        onStopOrDispose { dispatch(Event.Inbox(InboxEvent.Observe(InboxDemand.None))) }
    }
    val inbox = view.inbox
    val prompt = inbox?.prompt?.takeIf { it.target == agent }
    val ask =
        view.ask?.takeIf { ask ->
            when (demand) {
                is InboxDemand.Ask -> ask.control.key.host == demand.host && (agent == null || ask.pane == agent.pane)
                is InboxDemand.Lead -> ask.control.key.host == agent?.host && ask.pane == agent?.pane
                else -> false
            }
        }
    key(demand) {
        when {
            inbox == null || (agent != null && view.selection != agent) -> {
                LoadingContent(stringResource(R.string.loading))
            }

            demand is InboxDemand.Ask && ask != null && ask.control.key.id == demand.id -> {
                AskScreen(ask, askAge, dispatch)
            }

            demand is InboxDemand.Lead && ask != null -> {
                AskScreen(ask, askAge, dispatch)
            }

            demand is InboxDemand.Lead && prompt != null -> {
                PromptScreen(prompt, inbox.generation, dispatch)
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
