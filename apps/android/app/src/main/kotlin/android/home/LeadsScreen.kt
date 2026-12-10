package ee.dogsled.android.home

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Badge
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.AgentKey
import app.Ending
import app.Event
import app.HomeEvent
import app.HomeView
import app.LeadGrouping
import app.LeadRow
import app.ListState
import app.LiveView
import app.Refresh
import app.Unread
import app.View
import ee.dogsled.android.LiveFailure
import ee.dogsled.android.R
import ee.dogsled.android.RequestErrorNotice
import ee.dogsled.android.designsystem.components.EmptyContent
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.largeText
import ee.dogsled.android.designsystem.theme.running
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.designsystem.theme.waitingSoft
import ee.dogsled.android.designsystem.theme.waitingText
import ee.dogsled.android.failures
import ee.dogsled.android.lead.OpeningStatus
import ee.dogsled.android.lead.StartPhaseLabel

@OptIn(ExperimentalFoundationApi::class, ExperimentalMaterial3Api::class)
@Composable
internal fun LeadsScreen(
    home: HomeView,
    live: LiveView,
    lead: View?,
    query: String,
    newLead: () -> Unit,
    observeOpening: (ULong) -> Unit,
    select: (AgentKey) -> Unit,
    dispatch: (Event) -> Unit,
) {
    val list = home.list
    val grouping = list?.leads
    val repos = (grouping?.sections ?: list?.repos).orEmpty()
    val failures = live.failures(live.portal, live.board, live.agents)
    val hasLeads = repos.any { it.rows.isNotEmpty() || it.starts.isNotEmpty() }
    val filter = query.trim()
    val hasMatches =
        repos.any { section ->
            section.rows.any { it.title.contains(filter, ignoreCase = true) } ||
                section.starts.any { it.title.contains(filter, ignoreCase = true) }
        }
    val refreshState = rememberPullToRefreshState()
    val refreshing = home.refresh == Refresh.Refreshing
    PullToRefreshBox(
        isRefreshing = refreshing,
        onRefresh = { dispatch(Event.Home(HomeEvent.Refresh)) },
        modifier = Modifier.fillMaxSize(),
        state = refreshState,
        indicator = {
            val placement = Modifier.align(Alignment.TopCenter)
            if (refreshing) {
                PullToRefreshDefaults.IndicatorBox(refreshState, true, placement) {
                    LoadingLabel(stringResource(R.string.refreshing), Modifier.padding(BrandTheme.compactGap))
                }
            } else {
                PullToRefreshDefaults.Indicator(refreshState, false, placement)
            }
        },
    ) {
        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(BrandTheme.screenGutter),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
        ) {
            if (grouping != null) {
                item {
                    val choices =
                        listOf(
                            LeadGrouping.REPOSITORY to grouping.repositoryLabel,
                            LeadGrouping.STATE to grouping.stateLabel,
                            LeadGrouping.UNREAD to grouping.unreadLabel,
                        )
                    val select = { mode: LeadGrouping -> dispatch(Event.Home(HomeEvent.SetGrouping(mode))) }
                    if (BrandTheme.largeText) {
                        // At the largest text sizes the choices wrap as chips, so each label stays whole.
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
                            for ((mode, label) in choices) {
                                FilterChip(
                                    selected = grouping.selected == mode,
                                    onClick = { select(mode) },
                                    label = { Text(label) },
                                )
                            }
                        }
                    } else {
                        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                            for ((index, choice) in choices.withIndex()) {
                                val (mode, label) = choice
                                SegmentedButton(
                                    selected = grouping.selected == mode,
                                    onClick = { select(mode) },
                                    shape = SegmentedButtonDefaults.itemShape(index, choices.size),
                                    icon = {},
                                ) { Text(label) }
                            }
                        }
                    }
                }
            }
            val refresh = home.refresh
            if (refresh is Refresh.Failed) item { RequestErrorNotice(refresh.value, dispatch) }
            items(failures) { LiveFailure(it, hasLeads, dispatch) }
            if (!hasMatches) {
                when {
                    hasLeads -> {
                        item { EmptyContent(stringResource(R.string.no_matching_leads)) }
                    }

                    grouping?.selected == LeadGrouping.UNREAD && grouping.unreadCount == 0u -> {
                        item { EmptyContent(stringResource(R.string.no_unread_leads)) }
                    }

                    list?.state == ListState.EMPTY -> {
                        item { EmptyContent(stringResource(R.string.no_leads)) }
                    }

                    failures.isEmpty() -> {
                        item { LoadingContent(stringResource(R.string.loading)) }
                    }
                }
            }
            for (repo in repos) {
                val rows = repo.rows.filter { it.title.contains(filter, ignoreCase = true) }
                val starts = repo.starts.filter { it.title.contains(filter, ignoreCase = true) }
                if (rows.isEmpty() && starts.isEmpty()) continue
                stickyHeader {
                    // The approved section label: the repository in small capitals and its count.
                    Surface(color = MaterialTheme.colorScheme.background) {
                        Text(
                            listOf(repo.label.uppercase(), (rows.size + starts.size).toString())
                                .joinToString(stringResource(R.string.thread_summary_separator)),
                            Modifier.fillMaxWidth().padding(vertical = BrandTheme.compactGap).semantics { heading() },
                            style = MaterialTheme.typography.labelLarge,
                            fontWeight = FontWeight.Bold,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                items(starts, key = { "start:${it.handle}" }) { start ->
                    val opening = lead?.opening?.takeIf { it.handle == start.handle }
                    if (lead != null && opening != null) {
                        OpeningStatus(opening, lead.identity, newLead, select, dispatch)
                    } else {
                        ListItem(
                            headlineContent = { Text(start.title, style = MaterialTheme.typography.titleMedium) },
                            supportingContent = { StartPhaseLabel(start.phase) },
                            modifier = Modifier.clickable { observeOpening(start.handle) },
                        )
                    }
                }
                items(rows, key = { "lead:${it.key.host}:${it.key.pane}" }) { row ->
                    LeadListItem(row, select)
                }
            }
        }
    }
}

@Composable
private fun LeadListItem(
    row: LeadRow,
    select: (AgentKey) -> Unit,
) {
    val status =
        when {
            row.ending == Ending.ASK -> R.string.needs_you
            row.ending == Ending.WAITING -> R.string.waiting_on_workers
            row.ending == Ending.BLOCKED -> R.string.blocked
            row.running -> R.string.working
            row.ending == Ending.DONE -> R.string.lead_done
            else -> R.string.idle
        }
    val state = stringResource(status)
    ListItem(
        // The approved row is one title line and one summary line.
        headlineContent = { Text(row.title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = {
            val summary = row.secondary.takeUnless { it.isBlank() || it == state }
            Text(
                if (summary == null) state else stringResource(R.string.lead_repository, state, summary),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        },
        leadingContent = { LeadStateIcon(status) },
        trailingContent = {
            val progress = row.progress
            when {
                row.reply?.unread == Unread.UNREAD -> {
                    val unread = stringResource(R.string.unread)
                    Badge(Modifier.semantics { contentDescription = unread }, containerColor = MaterialTheme.colorScheme.primary)
                }
                progress != null ->
                    Text(
                        stringResource(R.string.lead_progress_fraction, progress.done.toLong(), progress.total.toLong()),
                        fontFamily = FontFamily.Monospace,
                        style = MaterialTheme.typography.labelMedium,
                    )
            }
        },
        modifier = Modifier.clickable(enabled = !row.stale) { select(row.key) },
    )
}

@Composable
private fun LeadStateIcon(status: Int) {
    val icon =
        when (status) {
            R.string.needs_you -> R.drawable.symbol_bell
            R.string.waiting_on_workers -> R.drawable.symbol_leads
            R.string.blocked -> R.drawable.symbol_blocked
            R.string.working -> R.drawable.symbol_working
            R.string.lead_done -> R.drawable.symbol_done
            else -> R.drawable.symbol_idle
        }
    val tint =
        when (status) {
            R.string.needs_you -> BrandTheme.waitingText
            R.string.working -> BrandTheme.running
            else -> MaterialTheme.colorScheme.onSurfaceVariant
        }
    val tile = if (status == R.string.needs_you) BrandTheme.waitingSoft else MaterialTheme.colorScheme.surfaceContainer
    Surface(shape = MaterialTheme.shapes.small, color = tile) {
        Icon(painterResource(icon), contentDescription = null, modifier = Modifier.size(36.dp).padding(8.dp), tint = tint)
    }
}
