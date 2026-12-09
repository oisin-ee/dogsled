package ee.dogsled.android.home

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.Event
import app.Freshness
import app.HomeView
import app.ListState
import app.LiveStatus
import app.LiveView
import app.NeedItem
import app.NeedKind
import app.NeedsBadge
import ee.dogsled.android.LiveFailure
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.EmptyContent
import ee.dogsled.android.designsystem.components.InlineFailure
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.failures
import ee.dogsled.android.inbox.DismissNeedButton
import ee.dogsled.android.inbox.DismissNeedFailure
import ee.dogsled.android.view

@Composable
internal fun NeedsYouScreen(
    home: HomeView,
    live: LiveView,
    open: (NeedItem) -> Unit,
    dispatch: (Event) -> Unit,
) {
    val list = home.list
    HomeObservation(listVisible = true, detailHost = null, showsAge = !list?.needs.isNullOrEmpty(), dispatch = dispatch)
    val count = list?.needsBadge?.let { badgeLabel(it) }
    val reportedCount = home.bar.needCount
    val failures = live.failures(live.portal, live.board, live.agents, live.inbox)
    LazyColumn(
        contentPadding = PaddingValues(BrandTheme.screenGutter),
        verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
    ) {
        item {
            ProvideTextStyle(MaterialTheme.typography.labelLarge) {
                val live = liveLabel(home.bar.live)
                if (home.bar.live == LiveStatus.Connecting) LoadingLabel(live) else Text(live)
            }
        }
        items(failures) { LiveFailure(it, !list?.needs.isNullOrEmpty(), dispatch) }
        if (list == null) {
            if (failures.isEmpty()) item { LoadingContent(stringResource(R.string.loading)) }
            return@LazyColumn
        }
        items(list.notices.filterNot { notice -> failures.any { it.view().title == notice.text } }) { notice ->
            if (notice.alert) InlineFailure(title = notice.text) else Text(notice.text)
        }
        val badge = list.needsBadge
        if (count != null || reportedCount != null) {
            item { SectionHeading(stringResource(R.string.needs_count, count ?: reportedCount.toString())) }
        }
        if (list.needs.isEmpty()) {
            val current = listOf(live.board, live.agents, live.inbox, live.portal).all { it == Freshness.Current }
            val listReady = list.state == ListState.EMPTY || list.state == ListState.POPULATED
            when {
                listReady && current && badge == NeedsBadge.Hidden && reportedCount == null -> {
                    item { EmptyContent(stringResource(R.string.nothing_pending)) }
                }

                failures.isEmpty() && badge !is NeedsBadge.Partial -> {
                    item { LoadingContent(stringResource(R.string.loading)) }
                }
            }
        }
        for (card in list.needs) {
            items(card.items, key = { listOf(it.kind.name, it.host, it.pane, it.id, it.revision.toString()) }) { need ->
                NeedRow(need, card.title, { open(need) }, dispatch)
            }
        }
        if (list.repos.any { it.rows.isNotEmpty() }) item { SectionHeading(stringResource(R.string.message_agent)) }
        for (repo in list.repos) {
            if (repo.rows.isNotEmpty()) item { Text(repo.label, style = MaterialTheme.typography.labelLarge) }
            items(repo.rows) { row ->
                ListItem(
                    headlineContent = { Text(row.title) },
                    supportingContent = { Text(row.secondary) },
                    modifier = Modifier.clickable { dispatch(Event.Select(row.key)) },
                )
            }
        }
    }
}

@Composable
private fun NeedRow(
    need: NeedItem,
    lead: String,
    open: () -> Unit,
    dispatch: (Event) -> Unit,
) {
    val dismiss = need.dismiss
    ListItem(
        modifier = Modifier.clickable(onClick = open),
        overlineContent = { Text(stringResource(R.string.kind_age, stringResource(kindLabel(need.kind)), need.age)) },
        headlineContent = { Text(need.title) },
        supportingContent = { Text(stringResource(R.string.lead_host, lead, need.host)) },
        trailingContent = if (dismiss != null) ({ DismissNeedButton(dismiss, dispatch) }) else null,
    )
    DismissNeedFailure(dismiss, dispatch)
}

@Composable
private fun liveLabel(status: LiveStatus): String =
    when (status) {
        LiveStatus.Connecting -> stringResource(R.string.connecting)
        LiveStatus.Live -> stringResource(R.string.live)
        LiveStatus.Paused -> stringResource(R.string.paused)
        is LiveStatus.Delayed -> stringResource(R.string.delayed_hosts, status.value.joinToString(", "))
    }

@Composable
private fun badgeLabel(badge: NeedsBadge): String? =
    when (badge) {
        NeedsBadge.Hidden -> {
            null
        }

        NeedsBadge.Unknown -> {
            stringResource(R.string.unknown)
        }

        is NeedsBadge.Exact -> {
            badge.value.toString()
        }

        is NeedsBadge.Partial -> {
            badge.value?.let { stringResource(R.string.partial_count, it.toLong()) } ?: stringResource(R.string.partial)
        }
    }

private fun kindLabel(kind: NeedKind): Int =
    when (kind) {
        NeedKind.ASK -> R.string.ask
        NeedKind.QUESTION -> R.string.question
        NeedKind.REVIEW -> R.string.plan_review
        NeedKind.BLOCKED -> R.string.blocked
        NeedKind.PROMPT -> R.string.prompt
        NeedKind.IDLE -> R.string.idle
    }
