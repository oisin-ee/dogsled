package ee.dogsled.android.hosts

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import app.CheckState
import app.DropFailure
import app.Event
import app.Freshness
import app.HomeEvent
import app.HomeView
import app.HostDetails
import app.HostMeter
import app.HostStatus
import app.LeadEvent
import app.Leftover
import app.LiveView
import app.SwitchState
import app.TeamEvent
import app.View
import ee.dogsled.android.InlineErrorNotice
import ee.dogsled.android.LiveFailure
import ee.dogsled.android.R
import ee.dogsled.android.RequestErrorNotice
import ee.dogsled.android.designsystem.components.EmptyContent
import ee.dogsled.android.designsystem.components.InlineFailure
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.failures
import ee.dogsled.android.lead.LeadFailure

@Composable
internal fun HostLoadScreen(
    home: HomeView,
    live: LiveView,
    lead: View?,
    host: HostMeter?,
    observeHost: (String?) -> Unit,
    dispatch: (Event) -> Unit,
    forget: () -> Unit,
) {
    var openBranch by rememberSaveable { mutableStateOf<Long?>(null) }
    val leftovers = home.bar.leftovers
    val branch = leftovers?.rows?.find { it.instance.toLong() == openBranch }
    LazyColumn(
        contentPadding = PaddingValues(BrandTheme.screenGutter),
        verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
    ) {
        item { FleetAutonomy(lead, home, dispatch) }
        val errors = live.failures(live.portal, live.board)
        items(errors) { LiveFailure(it, home.hosts.isNotEmpty(), dispatch) }
        if (home.hosts.isEmpty() && errors.isEmpty()) {
            item {
                if (live.board == Freshness.Current) {
                    EmptyContent(stringResource(R.string.no_hosts))
                } else {
                    LoadingContent(stringResource(R.string.loading))
                }
            }
        }
        items(home.hosts, key = { "host:${it.id}" }) { meter ->
            val expanded = host?.id == meter.id
            val details = home.hostDetails?.takeIf { expanded && it.id == meter.id }
            HostCard(meter, details, expanded, { observeHost(if (expanded) null else meter.id) }, dispatch)
        }
        if (leftovers != null) {
            item { SectionHeading(leftovers.label) }
            leftovers.unavailable?.let { unavailable -> item { InlineFailure(title = unavailable) } }
            items(leftovers.rows, key = { "branch:${it.instance}" }) { row ->
                ListItem(
                    headlineContent = { Text(row.branch, fontFamily = FontFamily.Monospace) },
                    supportingContent = {
                        Text(stringResource(R.string.lead_repository, row.label, row.detail))
                    },
                    modifier = Modifier.clickable { openBranch = row.instance.toLong() },
                )
            }
        }
        item {
            SectionHeading(stringResource(R.string.this_device))
            TextButton(onClick = forget) { Text(stringResource(R.string.forget_device)) }
        }
    }
    if (branch != null) {
        DropBranchDialog(branch, { openBranch = null }, dispatch)
    }
}

@Composable
private fun FleetAutonomy(
    lead: View?,
    home: HomeView,
    dispatch: (Event) -> Unit,
) {
    val control = lead?.fleetSwitch
    val published = home.bar.fleet
    val on = if (control == null) published?.on else control.on
    val toggle: ((Boolean) -> Unit)? =
        if (lead != null && control?.enabled == true) {
            { dispatch(Event.Lead(LeadEvent.SetAutonomy(lead.identity, null, control.generation, it))) }
        } else {
            null
        }
    val label = control?.label ?: stringResource(R.string.fleet_autonomous)
    OutlinedCard {
        ListItem(
            headlineContent = { Text(label) },
            trailingContent = {
                if (on != null) {
                    Switch(
                        checked = on,
                        enabled = toggle != null,
                        onCheckedChange = toggle,
                        modifier = Modifier.semantics { contentDescription = label },
                    )
                } else {
                    Text(stringResource(R.string.unknown))
                }
            },
        )
        val unsupported = control?.unsupported ?: published?.unsupported.orEmpty()
        Column(Modifier.padding(horizontal = BrandTheme.contentGap)) {
            if (unsupported.isNotEmpty()) Text(stringResource(R.string.autonomy_unsupported, unsupported.joinToString(", ")))
            control?.lockReason?.let { Text(it) }
            when (control?.state) {
                SwitchState.APPLYING -> LoadingLabel(stringResource(R.string.applying_autonomy))
                SwitchState.AWAITINGPUBLICATION -> LoadingLabel(stringResource(R.string.awaiting_autonomy))
                SwitchState.IDLE, null -> Unit
            }
            control?.failure?.let { LeadFailure(it, dispatch) }
        }
    }
}

@Composable
private fun HostCard(
    meter: HostMeter,
    details: HostDetails?,
    expanded: Boolean,
    toggle: () -> Unit,
    dispatch: (Event) -> Unit,
) {
    val reading = meter.reading
    OutlinedCard {
        ListItem(
            modifier = Modifier.clickable(
                onClickLabel = stringResource(if (expanded) R.string.hide_host_details else R.string.show_host_details),
                onClick = toggle,
            ),
            headlineContent = { Text(meter.label, style = MaterialTheme.typography.titleMedium) },
            supportingContent = {
                Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
                    if (reading == null) {
                        Text(stringResource(R.string.cpu_unknown))
                    } else {
                        Text(stringResource(R.string.cpu_cores, reading.value.substringBefore('/'), reading.cores.toLong()))
                        LinearProgressIndicator(
                            progress = { (reading.percent / 100).toFloat() },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    Text(stringResource(statusLabel(meter.status)))
                }
            },
        )
        if (expanded) {
            Column(
                Modifier.padding(start = BrandTheme.contentGap, end = BrandTheme.contentGap, bottom = BrandTheme.contentGap),
                verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
            ) {
                if (details == null) LoadingLabel(stringResource(R.string.loading)) else HostDetail(details, dispatch)
            }
        }
    }
}

@Composable
private fun HostDetail(
    info: HostDetails,
    dispatch: (Event) -> Unit,
) {
    Text(info.state)
    info.sampled?.let { Text(stringResource(R.string.last_update, it)) }
    info.nextCheck?.let { Text(stringResource(R.string.next_check, it)) }
    info.staleWarning?.let { Text(it) }
    info.details.forEach { Text(it) }
    info.check?.let { check ->
        Button(enabled = check.enabled, onClick = { dispatch(Event.Home(HomeEvent.CheckHost(info.id))) }) {
            if (check.state == CheckState.Requesting) {
                LoadingLabel(stringResource(R.string.requesting))
            } else {
                Text(stringResource(R.string.check_now))
            }
        }
        when (val state = check.state) {
            CheckState.Idle, CheckState.Requesting -> Unit
            CheckState.Requested -> Text(stringResource(R.string.check_requested))
            is CheckState.Failed -> RequestErrorNotice(state.value, dispatch)
        }
    }
}

@Composable
private fun DropBranchDialog(
    row: Leftover,
    close: () -> Unit,
    dispatch: (Event) -> Unit,
) {
    AlertDialog(
        onDismissRequest = close,
        title = { Text(stringResource(R.string.drop_branch)) },
        text = {
            Column(
                Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
            ) {
                Text(row.branch, fontFamily = FontFamily.Monospace)
                Text(row.repository)
                Text(row.detail)
                if (row.dropping) LoadingLabel(stringResource(R.string.dropping_branch)) else row.status?.let { Text(it) }
                when (val failure = row.failure) {
                    is DropFailure.Common -> RequestErrorNotice(failure.value, dispatch)
                    is DropFailure.Conflict -> InlineErrorNotice(failure.value, dispatch)
                    null -> Unit
                }
            }
        },
        dismissButton = { TextButton(onClick = close) { Text(stringResource(R.string.close)) } },
        confirmButton = {
            TextButton(
                enabled = row.canDrop && !row.dropping,
                colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error),
                onClick = { dispatch(Event.Team(TeamEvent.DropLeftover(row.instance))) },
            ) { Text(stringResource(R.string.drop)) }
        },
    )
}

private fun statusLabel(status: HostStatus): Int =
    when (status) {
        HostStatus.LIVE -> R.string.live
        HostStatus.DELAYED -> R.string.delayed
        HostStatus.PAUSED -> R.string.paused
    }
