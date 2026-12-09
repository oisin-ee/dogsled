package ee.dogsled.android.shell

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import app.AgentKey
import app.BoardRegion
import app.Event
import app.InboxDemand
import app.NeedItem
import app.NeedKind
import app.ViewModel
import ee.dogsled.android.R
import ee.dogsled.android.RefreshNotice
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.home.NeedsYouScreen
import ee.dogsled.android.hosts.HostLoadScreen
import ee.dogsled.android.inbox.InboxDetail
import ee.dogsled.android.message.MessageScreen

private val demandSaver = Saver<InboxDemand, ByteArray>({ it.bincodeSerialize() }, { InboxDemand.bincodeDeserialize(it) })

@Composable
internal fun PortalScreen(
    view: ViewModel,
    dispatch: (Event) -> Unit,
    forget: () -> Unit,
) {
    var hosts by rememberSaveable { mutableStateOf(false) }
    var demand by rememberSaveable(stateSaver = demandSaver) { mutableStateOf<InboxDemand>(InboxDemand.None) }
    val target = view.selection
    val home = view.home

    fun open(need: NeedItem) {
        val agent = AgentKey(need.host, need.pane)
        demand =
            when (need.kind) {
                NeedKind.ASK -> InboxDemand.Ask(need.host, need.id, need.pane)
                NeedKind.QUESTION -> InboxDemand.Question(need.host, need.id, need.pane)
                NeedKind.REVIEW -> InboxDemand.Review(need.host, need.id, need.pane)
                NeedKind.PROMPT -> InboxDemand.Lead(agent)
                NeedKind.BLOCKED, NeedKind.IDLE -> InboxDemand.None
            }
        if (demand == InboxDemand.None && agent != target) dispatch(Event.Select(agent))
    }

    fun navigate(toHosts: Boolean) {
        demand = InboxDemand.None
        if (target != null) dispatch(Event.Select(null))
        hosts = toHosts
    }
    val title =
        when {
            demand is InboxDemand.Ask -> R.string.ask
            demand is InboxDemand.Review -> R.string.plan_review
            demand is InboxDemand.Question -> R.string.question
            demand is InboxDemand.Lead -> R.string.prompt
            target != null -> R.string.message_agent
            hosts -> R.string.host_load
            else -> R.string.needs_you
        }
    val askOpen = demand is InboxDemand.Ask
    BrandScaffold(
        title = stringResource(title),
        onBack = if (demand != InboxDemand.None || target != null || hosts) ({ navigate(false) }) else null,
        actions = {
            if (askOpen) {
                TextButton(onClick = { navigate(false) }) { Text(stringResource(R.string.close)) }
            } else {
                TextButton(onClick = forget) { Text(stringResource(R.string.forget)) }
            }
        },
        destinations =
            if (askOpen) {
                null
            } else {
                (
                    {
                        item(
                            selected = !hosts,
                            onClick = { navigate(false) },
                            icon = { Icon(painterResource(android.R.drawable.ic_dialog_email), contentDescription = null) },
                            label = { Text(stringResource(R.string.needs_you)) },
                        )
                        item(
                            selected = hosts,
                            onClick = { navigate(true) },
                            icon = { Icon(painterResource(android.R.drawable.ic_menu_sort_by_size), contentDescription = null) },
                            label = { Text(stringResource(R.string.host_load)) },
                        )
                    }
                )
            },
    ) { modifier ->
        Column(modifier) {
            (view.board as? BoardRegion.Ready)?.let { RefreshNotice(it.refresh, dispatch) }
            when {
                demand != InboxDemand.None -> InboxDetail(demand, view, dispatch)
                target != null -> MessageScreen(target, view, dispatch)
                home == null -> LoadingContent(stringResource(R.string.loading), Modifier.padding(BrandTheme.screenGutter))
                hosts -> HostLoadScreen(home, view.live, dispatch)
                else -> NeedsYouScreen(home, view.live, ::open, dispatch)
            }
        }
    }
}
