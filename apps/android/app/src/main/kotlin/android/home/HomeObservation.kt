package ee.dogsled.android.home

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.AgentKey
import app.Event
import app.HomeEvent
import app.LeadDemand
import app.LeadEvent
import app.Panel
import app.TeamEvent
import app.TeamRegion
import app.ThreadEvent
import app.ThreadRegion
import kotlinx.coroutines.delay

@Composable
internal fun HomeObservation(
    listVisible: Boolean,
    detailHost: String?,
    showsAge: Boolean,
    thread: AgentKey?,
    panel: Panel,
    lead: LeadDemand,
    dispatch: (Event) -> Unit,
) {
    LifecycleStartEffect(listVisible, detailHost) {
        dispatch(Event.Home(HomeEvent.Observe(listVisible, detailHost)))
        onStopOrDispose { dispatch(Event.Home(HomeEvent.Observe(false, null))) }
    }
    val team = thread?.let { TeamRegion.Detail(it, panel) } ?: TeamRegion.Hidden
    LifecycleStartEffect(team) {
        dispatch(Event.Team(TeamEvent.Observe(team)))
        onStopOrDispose { dispatch(Event.Team(TeamEvent.Observe(TeamRegion.Hidden))) }
    }
    val regions =
        if (thread != null && panel == Panel.CHAT) {
            listOf(ThreadRegion.HEADER, ThreadRegion.HISTORY, ThreadRegion.NOW, ThreadRegion.COMPOSER)
        } else {
            listOf(ThreadRegion.HEADER)
        }
    LifecycleStartEffect(thread, regions) {
        dispatch(Event.Thread(ThreadEvent.Observe(thread, if (thread == null) emptyList() else regions)))
        onStopOrDispose { dispatch(Event.Thread(ThreadEvent.Observe(null, emptyList()))) }
    }
    LifecycleStartEffect(lead) {
        dispatch(Event.Lead(LeadEvent.Observe(lead)))
        onStopOrDispose { dispatch(Event.Lead(LeadEvent.Observe(LeadDemand(false, null, null, false, false)))) }
    }
    if (showsAge) {
        val owner = LocalLifecycleOwner.current
        LaunchedEffect(owner) {
            owner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
                while (true) {
                    dispatch(Event.Home(HomeEvent.Clock(System.currentTimeMillis().toULong())))
                    delay(1_000)
                }
            }
        }
    }
}
