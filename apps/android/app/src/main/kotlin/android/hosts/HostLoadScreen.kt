package ee.dogsled.android.hosts

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import app.AgentKey
import app.CheckState
import app.DropFailure
import app.Event
import app.Freshness
import app.HomeEvent
import app.HomeView
import app.HostCheck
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
import ee.dogsled.android.lead.StartStatus
import java.security.SecureRandom

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun HostLoadScreen(
    home: HomeView,
    live: LiveView,
    lead: View?,
    host: HostMeter?,
    observeHost: (String?) -> Unit,
    select: (AgentKey) -> Unit,
    dispatch: (Event) -> Unit,
    forget: () -> Unit,
) {
    var openBranch by rememberSaveable { mutableStateOf<Long?>(null) }
    var showDevice by rememberSaveable { mutableStateOf(false) }
    val hostDetails = home.hostDetails?.takeIf { it.id == host?.id }
    val device = home.device
    val leftovers = home.bar.leftovers
    val branch = leftovers?.rows?.find { it.instance.toLong() == openBranch }
    LazyColumn(
        contentPadding = PaddingValues(BrandTheme.screenGutter),
        verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
    ) {
        val capacity = home.bar.capacity
        if (capacity != null) {
            item {
                Badge(containerColor = MaterialTheme.colorScheme.surfaceContainer, contentColor = MaterialTheme.colorScheme.onSurface) {
                    Text(capacity.label, modifier = Modifier.padding(horizontal = BrandTheme.compactGap))
                }
            }
        }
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
            HostCard(meter, dispatch) { observeHost(meter.id) }
        }
        if (leftovers != null) {
            if (leftovers.rows.isNotEmpty()) {
                item { SectionHeading(stringResource(R.string.leftover_branches_count, leftovers.rows.size)) }
            }
            leftovers.unavailable?.let { unavailable -> item { InlineFailure(title = unavailable) } }
            items(leftovers.rows, key = { "branch:${it.instance}" }) { row ->
                ListItem(
                    headlineContent = { Text(row.branch, fontFamily = FontFamily.Monospace) },
                    supportingContent = {
                        Text(stringResource(R.string.lead_repository, row.label, row.detail))
                    },
                    leadingContent = { Icon(painterResource(R.drawable.symbol_branch), contentDescription = null) },
                    trailingContent = { Icon(painterResource(R.drawable.symbol_chevron), contentDescription = null) },
                    modifier = Modifier.clickable { openBranch = row.instance.toLong() },
                )
            }
        }
        item {
            ListItem(
                headlineContent = { Text(stringResource(R.string.this_device)) },
                supportingContent = {
                    val forget = stringResource(R.string.forget_device)
                    Text(device?.let { stringResource(R.string.lead_repository, it.label, forget) } ?: forget)
                },
                leadingContent = { Icon(painterResource(R.drawable.symbol_device), contentDescription = null) },
                trailingContent = { Icon(painterResource(R.drawable.symbol_chevron), contentDescription = null) },
                modifier = Modifier.clickable { showDevice = true },
            )
        }
    }
    if (host != null) {
        ModalBottomSheet(onDismissRequest = { observeHost(null) }) {
            LazyColumn(contentPadding = PaddingValues(BrandTheme.screenGutter)) {
                item { SectionHeading(host.label) }
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
                        if (hostDetails == null) LoadingLabel(stringResource(R.string.loading)) else HostDetail(hostDetails, dispatch)
                    }
                }
            }
        }
    }
    if (branch != null) {
        BranchSheet(branch, { openBranch = null }, select, dispatch)
    }
    if (showDevice) {
        AlertDialog(
            onDismissRequest = { showDevice = false },
            title = { Text(stringResource(R.string.this_device)) },
            confirmButton = {
                TextButton(onClick = {
                    showDevice = false
                    forget()
                }) { Text(stringResource(R.string.forget_device)) }
            },
            dismissButton = { TextButton(onClick = { showDevice = false }) { Text(stringResource(R.string.cancel)) } },
        )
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
            leadingContent = {
                if (on != null) {
                    Switch(
                        checked = on,
                        enabled = toggle != null,
                        onCheckedChange = toggle,
                        // The lock reason describes the switch; no sentence sits beside it.
                        modifier =
                            Modifier.semantics {
                                contentDescription = listOfNotNull(label, control?.lockReason).joinToString(". ")
                            },
                    )
                } else {
                    Text(stringResource(R.string.unknown))
                }
            },
        )
        val unsupported = control?.unsupported ?: published?.unsupported.orEmpty()
        Column(Modifier.padding(horizontal = BrandTheme.contentGap)) {
            if (unsupported.isNotEmpty()) Text(stringResource(R.string.autonomy_unsupported, unsupported.joinToString(", ")))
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
    dispatch: (Event) -> Unit,
    open: () -> Unit,
) {
    val reading = meter.reading
    OutlinedCard(
        onClick = open,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            Modifier.fillMaxWidth().padding(BrandTheme.contentGap),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap), verticalAlignment = Alignment.CenterVertically) {
                Text(meter.label, modifier = Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                if (reading != null) {
                    Text(
                        pluralStringResource(
                            R.plurals.cpu_cores,
                            reading.cores.toInt(),
                            reading.value.substringBefore('/'),
                            reading.cores.toLong(),
                        ),
                        style = MaterialTheme.typography.titleLarge,
                    )
                }
            }
            if (reading == null) {
                Text(stringResource(R.string.cpu_unknown))
            } else {
                LinearProgressIndicator(progress = { (reading.percent / 100).toFloat() }, modifier = Modifier.fillMaxWidth())
            }
            Row(
                horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    meter.facts?.countsLabel?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
                    meter.facts?.resourcesLabel?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
                    if (meter.status != HostStatus.LIVE) Text(stringResource(statusLabel(meter.status)))
                }
                meter.check?.let { HostCheckButton(meter.id, it, dispatch) }
            }
            meter.check?.let { HostCheckStatus(it.state, dispatch) }
        }
    }
}

@Composable
private fun HostDetail(
    info: HostDetails,
    dispatch: (Event) -> Unit,
) {
    Text(info.state)
    info.sampled?.let { Text(stringResource(R.string.host_sampled, it)) }
    info.nextCheck?.let { Text(stringResource(R.string.next_check, it)) }
    info.staleWarning?.let { Text(it) }
    info.details.forEach { Text(it) }
    info.check?.let {
        HostCheckButton(info.id, it, dispatch)
        HostCheckStatus(it.state, dispatch)
    }
}

@Composable
private fun HostCheckButton(
    id: String,
    check: HostCheck,
    dispatch: (Event) -> Unit,
) {
    TextButton(enabled = check.enabled, onClick = { dispatch(Event.Home(HomeEvent.CheckHost(id))) }) {
        if (check.state == CheckState.Requesting) {
            LoadingLabel(stringResource(R.string.requesting))
        } else {
            Text(stringResource(R.string.check_now))
        }
    }
}

@Composable
private fun HostCheckStatus(
    state: CheckState,
    dispatch: (Event) -> Unit,
) {
    when (state) {
        CheckState.Idle, CheckState.Requesting -> Unit
        CheckState.Requested -> Text(stringResource(R.string.check_requested))
        is CheckState.Failed -> RequestErrorNotice(state.value, dispatch)
    }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalUnsignedTypes::class)
@Composable
private fun BranchSheet(
    row: Leftover,
    close: () -> Unit,
    select: (AgentKey) -> Unit,
    dispatch: (Event) -> Unit,
) {
    var confirmDrop by rememberSaveable(row.instance.toLong()) { mutableStateOf(false) }
    ModalBottomSheet(onDismissRequest = close) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(BrandTheme.screenGutter),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
        ) {
            Text(row.branch, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.titleMedium)
            Text(stringResource(R.string.lead_repository, row.label, row.detail))
            if (row.dropping) LoadingLabel(stringResource(R.string.dropping_branch)) else row.status?.let { Text(it) }
            when (val failure = row.failure) {
                is DropFailure.Common -> RequestErrorNotice(failure.value, dispatch)
                is DropFailure.Conflict -> InlineErrorNotice(failure.value, dispatch)
                null -> Unit
            }
            row.land.start?.let { start ->
                StartStatus(start, select, dispatch)
            }
            Button(
                enabled = row.land.enabled,
                onClick = {
                    val nonce = ByteArray(16).also { SecureRandom().nextBytes(it) }.asUByteArray().asList()
                    dispatch(Event.Team(TeamEvent.LandLeftover(row.instance, nonce)))
                },
            ) { Text(row.land.label) }
            TextButton(
                enabled = row.canDrop && !row.dropping,
                colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error),
                onClick = { confirmDrop = true },
            ) { Text(stringResource(R.string.drop)) }
        }
    }
    if (confirmDrop) {
        AlertDialog(
            onDismissRequest = { confirmDrop = false },
            title = { Text(stringResource(R.string.drop_branch)) },
            text = { Text(row.branch, fontFamily = FontFamily.Monospace) },
            dismissButton = { TextButton(onClick = { confirmDrop = false }) { Text(stringResource(R.string.cancel)) } },
            confirmButton = {
                TextButton(
                    enabled = row.canDrop && !row.dropping,
                    colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error),
                    onClick = {
                        confirmDrop = false
                        dispatch(Event.Team(TeamEvent.DropLeftover(row.instance)))
                    },
                ) { Text(stringResource(R.string.drop)) }
            },
        )
    }
}

private fun statusLabel(status: HostStatus): Int =
    when (status) {
        HostStatus.LIVE -> R.string.live
        HostStatus.DELAYED -> R.string.delayed
        HostStatus.PAUSED -> R.string.paused
    }
