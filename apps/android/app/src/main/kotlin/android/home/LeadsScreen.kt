package ee.dogsled.android.home

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import app.AgentKey
import app.Ending
import app.Event
import app.HomeView
import app.LeadRow
import app.ListState
import app.LiveView
import app.View
import ee.dogsled.android.LiveFailure
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.EmptyContent
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.running
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.designsystem.theme.waitingText
import ee.dogsled.android.failures
import ee.dogsled.android.lead.OpeningStatus
import ee.dogsled.android.lead.StartPhaseLabel

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun LeadsScreen(
    home: HomeView,
    live: LiveView,
    lead: View?,
    newLead: () -> Unit,
    observeOpening: (ULong) -> Unit,
    select: (AgentKey) -> Unit,
    dispatch: (Event) -> Unit,
) {
    var query by rememberSaveable { mutableStateOf("") }
    val list = home.list
    val repos = list?.repos.orEmpty()
    val failures = live.failures(live.portal, live.board, live.agents)
    val hasLeads = repos.any { it.rows.isNotEmpty() || it.starts.isNotEmpty() }
    val filter = query.trim()
    val hasMatches = repos.any { section ->
        section.rows.any { it.title.contains(filter, ignoreCase = true) } ||
            section.starts.any { it.title.contains(filter, ignoreCase = true) }
    }
    Column(Modifier.fillMaxSize()) {
        OutlinedTextField(
            value = query,
            onValueChange = { query = it },
            label = { Text(stringResource(R.string.filter_leads)) },
            leadingIcon = { Icon(painterResource(R.drawable.symbol_search), contentDescription = null) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth().padding(horizontal = BrandTheme.screenGutter),
        )
        LazyColumn(
            modifier = Modifier.weight(1f),
            contentPadding = PaddingValues(BrandTheme.screenGutter),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
        ) {
            items(failures) { LiveFailure(it, hasLeads, dispatch) }
            if (!hasMatches) {
                when {
                    hasLeads -> item { EmptyContent(stringResource(R.string.no_matching_leads)) }
                    list?.state == ListState.EMPTY -> item { EmptyContent(stringResource(R.string.no_leads)) }
                    failures.isEmpty() -> item { LoadingContent(stringResource(R.string.loading)) }
                }
            }
            for (repo in repos) {
                val rows = repo.rows.filter { it.title.contains(filter, ignoreCase = true) }
                val starts = repo.starts.filter { it.title.contains(filter, ignoreCase = true) }
                if (rows.isEmpty() && starts.isEmpty()) continue
                stickyHeader {
                    Surface(color = MaterialTheme.colorScheme.background) {
                        SectionHeading(
                            stringResource(R.string.tab_count, repo.label, rows.size + starts.size),
                            Modifier.fillMaxWidth().padding(vertical = BrandTheme.contentGap),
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
        ExtendedFloatingActionButton(
            text = { Text(stringResource(R.string.new_lead)) },
            icon = { Icon(painterResource(R.drawable.symbol_add), contentDescription = null) },
            onClick = newLead,
            modifier = Modifier.align(Alignment.End).padding(BrandTheme.screenGutter),
        )
    }
}

@Composable
private fun LeadListItem(
    row: LeadRow,
    select: (AgentKey) -> Unit,
) {
    ListItem(
        headlineContent = { Text(row.title, style = MaterialTheme.typography.titleMedium) },
        supportingContent = {
            Column {
                Text(row.secondary, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                row.progress?.let { progress ->
                    Text(
                        stringResource(R.string.todo_progress, progress.done.toLong(), progress.total.toLong()),
                        style = MaterialTheme.typography.labelMedium,
                    )
                }
            }
        },
        leadingContent = { LeadState(row) },
        modifier = Modifier.clickable(enabled = !row.stale) { select(row.key) },
    )
}

@Composable
private fun LeadState(row: LeadRow) {
    val status =
        when {
            row.ending == Ending.ASK -> R.string.needs_you
            row.ending == Ending.WAITING -> R.string.waiting_on_workers
            row.ending == Ending.BLOCKED -> R.string.blocked
            row.running -> R.string.working
            row.ending == Ending.DONE -> R.string.lead_done
            else -> R.string.idle
        }
    val icon =
        when (status) {
            R.string.needs_you -> R.drawable.symbol_ask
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
    Icon(painterResource(icon), stringResource(status), tint = tint)
}
