package ee.dogsled.android.shell

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import app.AgentKey
import app.AskDocument
import app.BoardRegion
import app.Event
import app.InboxDemand
import app.LeadDemand
import app.LeadEvent
import app.NeedItem
import app.NeedKind
import app.NeedsBadge
import app.Panel
import app.TeamView
import app.ViewModel
import ee.dogsled.android.R
import ee.dogsled.android.RefreshNotice
import ee.dogsled.android.ask.AskMenu
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.OwnerAvatar
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.onWaiting
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.designsystem.theme.waiting
import ee.dogsled.android.home.HomeObservation
import ee.dogsled.android.home.InboxBadge
import ee.dogsled.android.home.LeadsScreen
import ee.dogsled.android.home.NeedsYouScreen
import ee.dogsled.android.home.inboxBadge
import ee.dogsled.android.hosts.HostLoadScreen
import ee.dogsled.android.inbox.InboxDetail
import ee.dogsled.android.lead.NewLeadScreen
import ee.dogsled.android.message.LeadThread
import ee.dogsled.android.message.NeedsYouLabel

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
    var panel by rememberSaveable { mutableStateOf(Panel.CHAT) }
    var returnToThread by rememberSaveable { mutableStateOf<ByteArray?>(null) }
    var newLead by rememberSaveable { mutableStateOf(false) }
    var opening by rememberSaveable { mutableStateOf<Long?>(null) }
    var detailHost by rememberSaveable { mutableStateOf<String?>(null) }
    var searching by rememberSaveable(destination) { mutableStateOf(false) }
    var query by rememberSaveable(destination) { mutableStateOf("") }
    val home = view.home
    val lead = view.lead
    val target = view.selection
    val thread = target?.takeIf { demand == InboxDemand.None && !newLead }
    val header = view.thread?.takeIf { it.target == thread }?.header
    val list = home?.list
    val owner = (view.team as? TeamView.Detail)?.owner?.address ?: thread
    val repo = list?.repos?.firstOrNull { section -> section.rows.any { it.key == owner } }
    val needs =
        list?.needs?.firstOrNull { it.owner == owner }?.items.orEmpty().filter {
            thread != null && (owner == thread || (it.host == thread.host && it.pane == thread.pane))
        }
    val ask = needs.firstOrNull { it.kind == NeedKind.ASK }
    val needsYou = needs.isNotEmpty()

    fun select(agent: AgentKey) {
        panel = Panel.CHAT
        dispatch(Event.Select(agent))
    }

    fun openAsk(
        ask: InboxDemand.Ask,
        fromThread: AgentKey?,
    ) {
        returnToThread = fromThread?.bincodeSerialize()
        demand = ask
    }

    fun open(need: NeedItem) {
        val agent = AgentKey(need.host, need.pane)
        when (need.kind) {
            NeedKind.ASK -> openAsk(InboxDemand.Ask(need.host, need.id, need.pane), null)
            NeedKind.PROMPT -> demand = InboxDemand.Lead(agent)
            NeedKind.BLOCKED, NeedKind.IDLE -> select(agent)
        }
    }

    fun navigate(next: Destination) {
        demand = InboxDemand.None
        newLead = false
        detailHost = null
        returnToThread = null
        if (target != null) dispatch(Event.Select(null))
        destination = next
    }

    fun closeDetail() {
        val back = returnToThread?.let { AgentKey.bincodeDeserialize(it) }
        if (back == null) {
            navigate(destination)
        } else {
            returnToThread = null
            demand = InboxDemand.None
            if (target != back) dispatch(Event.Select(back))
        }
    }

    fun openComposer() {
        newLead = true
    }

    val snackbar = remember { SnackbarHostState() }
    val ready = lead?.ready?.firstOrNull()
    val readyMessage = ready?.let { stringResource(R.string.lead_ready, it.title) }
    LaunchedEffect(lead?.identity, ready?.handle, newLead) {
        if (!newLead && lead != null && ready != null && readyMessage != null) {
            snackbar.showSnackbar(readyMessage)
            dispatch(Event.Lead(LeadEvent.ReadyNotified(lead.identity, listOf(ready.handle))))
        }
    }

    val askDemand = demand as? InboxDemand.Ask
    val askOpen = askDemand != null
    val activeAsk =
        askDemand?.let { route ->
            view.ask?.takeIf { it.control.key.host == route.host && it.control.key.id == route.id }
        }
    val askData = (activeAsk?.document as? AskDocument.Ready)?.data
    val askAge =
        askDemand?.let { route ->
            list
                ?.needs
                ?.asSequence()
                ?.flatMap { it.items.asSequence() }
                ?.firstOrNull {
                    it.kind == NeedKind.ASK && it.host == route.host && it.id == route.id
                }?.age
        }
    val detailOpen = demand != InboxDemand.None || thread != null || newLead
    val fleetVisible = !detailOpen && destination == Destination.FLEET
    val leadsVisible = !detailOpen && destination == Destination.LEADS
    val host = home?.hosts?.find { it.id == detailHost }
    HomeObservation(
        listVisible = askOpen || thread != null || (!detailOpen && !fleetVisible),
        detailHost = host?.id?.takeIf { fleetVisible },
        showsAge = askOpen || thread != null || (fleetVisible && host != null) || (!detailOpen && destination == Destination.INBOX),
        thread = thread,
        panel = panel,
        lead = LeadDemand(newLead, opening?.toULong()?.takeIf { leadsVisible }, null, fleetVisible, false),
        dispatch = dispatch,
    )
    if (newLead) {
        NewLeadScreen(
            lead = lead,
            close = { newLead = false },
            started = {
                opening = it.toLong()
                destination = Destination.LEADS
                newLead = false
            },
            dispatch = dispatch,
        )
        return
    }
    val title =
        when {
            askOpen && askData?.path != null -> activeAsk?.lead ?: askData.title
            askOpen && askData != null -> stringResource(R.string.thread_question)
            askOpen -> stringResource(R.string.ask)
            demand is InboxDemand.Lead -> stringResource(R.string.prompt)
            thread != null -> header?.title ?: thread.pane
            else -> stringResource(destination.title)
        }
    val total = header?.todos
    val completed = header?.completed
    val todos =
        when {
            total == null -> null
            completed == null -> stringResource(R.string.todo_total, total.toLong())
            else -> stringResource(R.string.todo_progress, completed.toLong(), total.toLong())
        }
    val subtitle =
        when {
            askData?.path != null ->
                listOfNotNull(
                    stringResource(R.string.plan_review),
                    stringResource(R.string.revision_number, askData.revision.toLong()),
                    askAge,
                ).joinToString(stringResource(R.string.thread_summary_separator))
            repo != null && todos != null -> stringResource(R.string.lead_repository, repo.label, todos)
            else -> repo?.label ?: todos
        }
    // A badge only for something to see: a count above zero, or an unknown or partial count. The
    // core's Hidden means no card, so the destination shows no "0".
    val uncertain = home?.list?.needsBadge.let { it is NeedsBadge.Unknown || it is NeedsBadge.Partial }
    val badge = home?.let { inboxBadge(it) }?.takeIf { it.positive || uncertain }
    val onBack: (() -> Unit)? =
        when {
            detailOpen -> ::closeDetail
            destination != Destination.INBOX -> ({ navigate(Destination.INBOX) })
            else -> null
        }
    BrandScaffold(
        title = title,
        onBack = onBack,
        largeTitle = !detailOpen,
        subtitle = subtitle,
        snackbar = snackbar,
        actions = {
            if (needsYou) NeedsYouLabel()
            if (activeAsk != null && askData != null) AskMenu(activeAsk, askData, dispatch)
            if (!detailOpen) {
                if (destination != Destination.FLEET) {
                    IconButton(onClick = {
                        searching = !searching
                        if (!searching) query = ""
                    }) {
                        val label = stringResource(if (searching) R.string.close_search else R.string.search)
                        Icon(painterResource(R.drawable.symbol_search), label)
                    }
                }
                OwnerAvatar(Modifier.padding(end = BrandTheme.screenGutter))
            }
        },
        floatingAction = {
            if (!detailOpen) {
                FloatingActionButton(
                    onClick = ::openComposer,
                    shape = CircleShape,
                    containerColor = MaterialTheme.colorScheme.primary,
                    contentColor = MaterialTheme.colorScheme.onPrimary,
                ) {
                    Icon(painterResource(R.drawable.symbol_add), stringResource(R.string.new_lead))
                }
            }
        },
        destinations =
            if (detailOpen) null else ({ portalDestinations(destination, badge, ::navigate) }),
    ) { modifier ->
        Column(modifier) {
            (view.board as? BoardRegion.Ready)?.let { RefreshNotice(it.refresh, dispatch) }
            if (!detailOpen && searching && destination != Destination.FLEET) {
                val focus = remember { FocusRequester() }
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    label = { Text(stringResource(R.string.search)) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = BrandTheme.screenGutter).focusRequester(focus),
                )
                LaunchedEffect(focus) { focus.requestFocus() }
            }
            when {
                demand != InboxDemand.None -> {
                    InboxDetail(demand, view, askAge, dispatch)
                }

                thread != null -> {
                    LeadThread(
                        target = thread,
                        panel = panel,
                        view = view,
                        pendingAsk = ask,
                        selectPanel = { panel = it },
                        selectMember = ::select,
                        answer = { openAsk(InboxDemand.Ask(it.host, it.id, it.pane), thread) },
                        openPlan = { openAsk(InboxDemand.Ask(it.host, it.id, null), thread) },
                        dispatch = dispatch,
                    )
                }

                home == null -> {
                    LoadingContent(stringResource(R.string.loading), Modifier.padding(BrandTheme.screenGutter))
                }

                else -> {
                    when (destination) {
                        Destination.INBOX -> NeedsYouScreen(home, view.live, query, ::open, dispatch)
                        Destination.LEADS -> {
                            LeadsScreen(
                                home,
                                view.live,
                                lead,
                                query,
                                ::openComposer,
                                { opening = it.toLong() },
                                ::select,
                                dispatch,
                            )
                        }

                        Destination.FLEET -> {
                            HostLoadScreen(home, view.live, lead, host, { detailHost = it }, dispatch, forget)
                        }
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
