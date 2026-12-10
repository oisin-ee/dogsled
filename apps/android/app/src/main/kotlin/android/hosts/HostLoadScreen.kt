package ee.dogsled.android.hosts

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.CheckState
import app.Event
import app.Freshness
import app.HomeEvent
import app.HomeView
import app.HostDetails
import app.HostStatus
import app.LiveView
import ee.dogsled.android.LiveFailure
import ee.dogsled.android.R
import ee.dogsled.android.RequestErrorNotice
import ee.dogsled.android.designsystem.components.EmptyContent
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.failures
import ee.dogsled.android.home.HomeObservation

@Composable
internal fun HostLoadScreen(
    home: HomeView,
    live: LiveView,
    dispatch: (Event) -> Unit,
    forget: () -> Unit,
) {
    var openId by rememberSaveable { mutableStateOf<String?>(null) }
    val host = home.hosts.find { it.id == openId }
    HomeObservation(listVisible = false, detailHost = host?.id, showsAge = host != null, dispatch = dispatch)
    LazyColumn(
        contentPadding = PaddingValues(BrandTheme.screenGutter),
        verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
    ) {
        val errors = live.failures(live.portal, live.board)
        items(errors) { LiveFailure(it, home.hosts.isNotEmpty(), dispatch) }
        item { SectionHeading(stringResource(R.string.host_load)) }
        if (home.hosts.isEmpty() && errors.isEmpty()) {
            item {
                if (live.board == Freshness.Current) {
                    EmptyContent(stringResource(R.string.no_hosts))
                } else {
                    LoadingContent(stringResource(R.string.loading))
                }
            }
        }
        items(home.hosts, key = { it.id }) { meter ->
            val reading = meter.reading
            ListItem(
                modifier = Modifier.clickable { openId = meter.id },
                headlineContent = { Text(meter.label) },
                overlineContent = { Text(stringResource(statusLabel(meter.status))) },
                supportingContent = {
                    if (reading == null) {
                        Text(stringResource(R.string.cpu_unknown))
                    } else {
                        Column {
                            Text(stringResource(R.string.cpu_reading, reading.value))
                            LinearProgressIndicator(progress = { (reading.percent / 100).toFloat() })
                        }
                    }
                },
            )
        }
        item {
            SectionHeading(stringResource(R.string.this_device))
            TextButton(onClick = forget) { Text(stringResource(R.string.forget_device)) }
        }
    }
    if (host != null) {
        val info = home.hostDetails?.takeIf { it.id == host.id }
        val dismiss = { openId = null }
        AlertDialog(
            onDismissRequest = dismiss,
            title = { Text(host.label) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
                    if (info == null) LoadingContent(stringResource(R.string.loading)) else HostDetail(info, dispatch)
                }
            },
            confirmButton = { TextButton(onClick = dismiss) { Text(stringResource(R.string.close)) } },
        )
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

private fun statusLabel(status: HostStatus): Int =
    when (status) {
        HostStatus.LIVE -> R.string.live
        HostStatus.DELAYED -> R.string.delayed
        HostStatus.PAUSED -> R.string.paused
    }
