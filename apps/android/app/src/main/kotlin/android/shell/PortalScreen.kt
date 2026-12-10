package ee.dogsled.android.shell

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import app.AgentKey
import app.BoardRegion
import app.Event
import app.InboxDemand
import app.NeedItem
import app.NeedKind
import app.NeedsBadge
import app.ViewModel
import ee.dogsled.android.R
import ee.dogsled.android.RefreshNotice
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.onWaiting
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.designsystem.theme.waiting
import ee.dogsled.android.home.InboxBadge
import ee.dogsled.android.home.LeadsScreen
import ee.dogsled.android.home.NeedsYouScreen
import ee.dogsled.android.home.inboxBadge
import ee.dogsled.android.hosts.HostLoadScreen
import ee.dogsled.android.inbox.InboxDetail
import ee.dogsled.android.message.MessageScreen

private val demandSaver = Saver<InboxDemand, ByteArray>({ it.bincodeSerialize() }, { InboxDemand.bincodeDeserialize(it) })

private enum class Destination(
    val title: Int,
    val icon: Int,
) {
    INBOX(R.string.inbox, R.drawable.symbol_inbox),
    LEADS(R.string.leads, R.drawable.symbol_leads),
    FLEET(R.string.fleet, R.drawable.symbol_fleet),
}

@Composable
internal fun PortalScreen(
    view: ViewModel,
    dispatch: (Event) -> Unit,
    forget: () -> Unit,
) {
    var destination by rememberSaveable { mutableStateOf(Destination.INBOX) }
    var demand by rememberSaveable(stateSaver = demandSaver) { mutableStateOf<InboxDemand>(InboxDemand.None) }
    val target = view.selection
    val home = view.home

    fun open(need: NeedItem) {
        val agent = AgentKey(need.host, need.pane)
        demand =
            when (need.kind) {
                NeedKind.ASK -> InboxDemand.Ask(need.host, need.id, need.pane)
                NeedKind.PROMPT -> InboxDemand.Lead(agent)
                NeedKind.BLOCKED, NeedKind.IDLE -> InboxDemand.None
            }
        if (demand == InboxDemand.None && agent != target) dispatch(Event.Select(agent))
    }

    fun navigate(next: Destination) {
        demand = InboxDemand.None
        if (target != null) dispatch(Event.Select(null))
        destination = next
    }

    val title =
        when {
            demand is InboxDemand.Ask -> R.string.ask
            demand is InboxDemand.Lead -> R.string.prompt
            target != null -> R.string.message_agent
            else -> destination.title
        }
    val askOpen = demand is InboxDemand.Ask
    val detailOpen = demand != InboxDemand.None || target != null
    // A badge only for something to see: a count above zero, or an unknown or partial count. The
    // core's Hidden means no card, so the destination shows no "0".
    val uncertain = home?.list?.needsBadge.let { it is NeedsBadge.Unknown || it is NeedsBadge.Partial }
    val badge = home?.let { inboxBadge(it) }?.takeIf { it.positive || uncertain }
    val onBack: (() -> Unit)? =
        when {
            detailOpen -> ({ navigate(destination) })
            destination != Destination.INBOX -> ({ navigate(Destination.INBOX) })
            else -> null
        }
    BrandScaffold(
        title = stringResource(title),
        onBack = onBack,
        largeTitle = !detailOpen && destination == Destination.INBOX,
        actions = {
            if (askOpen) {
                TextButton(onClick = { navigate(Destination.INBOX) }) {
                    if (badge == null) {
                        Text(stringResource(R.string.inbox))
                    } else {
                        val label = stringResource(R.string.inbox_count, badge.full)
                        Text(
                            stringResource(R.string.inbox_count, badge.short),
                            modifier = Modifier.clearAndSetSemantics { contentDescription = label },
                        )
                    }
                }
            }
        },
        destinations =
            if (askOpen) {
                null
            } else {
                ({ portalDestinations(destination, badge, ::navigate) })
            },
    ) { modifier ->
        Column(modifier) {
            (view.board as? BoardRegion.Ready)?.let { RefreshNotice(it.refresh, dispatch) }
            when {
                demand != InboxDemand.None -> {
                    InboxDetail(demand, view, dispatch)
                }

                target != null -> {
                    MessageScreen(target, view, dispatch)
                }

                home == null -> {
                    LoadingContent(stringResource(R.string.loading), Modifier.padding(BrandTheme.screenGutter))
                }

                else -> {
                    when (destination) {
                        Destination.INBOX -> NeedsYouScreen(home, view.live, ::open, dispatch)
                        Destination.LEADS -> LeadsScreen(home, view.live, dispatch)
                        Destination.FLEET -> HostLoadScreen(home, view.live, dispatch, forget)
                    }
                }
            }
        }
    }
}

private fun NavigationSuiteScope.portalDestinations(
    selected: Destination,
    badge: InboxBadge?,
    navigate: (Destination) -> Unit,
) {
    for (destination in Destination.entries) {
        item(
            selected = selected == destination,
            onClick = { navigate(destination) },
            icon = {
                if (destination == Destination.INBOX && badge != null) {
                    BadgedBox(
                        badge = {
                            val label = stringResource(R.string.needs_you_count, badge.full)
                            val colors = MaterialTheme.colorScheme
                            Badge(
                                modifier = Modifier.clearAndSetSemantics { contentDescription = label },
                                containerColor = if (badge.positive) BrandTheme.waiting else colors.surfaceVariant,
                                contentColor = if (badge.positive) BrandTheme.onWaiting else colors.onSurfaceVariant,
                            ) { Text(badge.short) }
                        },
                    ) {
                        Icon(painterResource(destination.icon), contentDescription = null)
                    }
                } else {
                    Icon(painterResource(destination.icon), contentDescription = null)
                }
            },
            label = { Text(stringResource(destination.title)) },
        )
    }
}
