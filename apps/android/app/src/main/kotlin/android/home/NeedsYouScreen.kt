package ee.dogsled.android.home

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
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
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.onWaiting
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.designsystem.theme.waiting
import ee.dogsled.android.designsystem.theme.waitingSoft
import ee.dogsled.android.designsystem.theme.waitingText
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
    val failures = live.failures(live.portal, live.board, live.agents, live.inbox)
    val current = listOf(live.board, live.agents, live.inbox, live.portal).all { it == Freshness.Current }
    val listReady = list?.state == ListState.EMPTY || list?.state == ListState.POPULATED
    val empty = current && listReady && list?.needsBadge == NeedsBadge.Hidden && home.bar.needCount == null
    val badge = inboxBadge(home)
    LazyColumn(
        contentPadding = PaddingValues(BrandTheme.screenGutter),
        verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
    ) {
        item { InboxCounts(home, badge, empty) }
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
        if (list.needs.isEmpty()) {
            when {
                empty -> {
                    item { EmptyContent(stringResource(R.string.nothing_pending)) }
                }

                failures.isEmpty() && list.needsBadge !is NeedsBadge.Partial -> {
                    item { LoadingContent(stringResource(R.string.loading)) }
                }
            }
        }
        val sectionByLead = list.repos.flatMap { repo -> repo.rows.map { it.key to repo.label } }.toMap()
        for (card in list.needs) {
            items(card.items, key = { listOf(it.kind.name, it.host, it.pane, it.id, it.revision.toString()) }) { need ->
                NeedRow(need, card.title, sectionByLead[card.owner], { open(need) }, dispatch)
            }
        }
    }
}

@Composable
private fun InboxCounts(
    home: HomeView,
    badge: InboxBadge?,
    empty: Boolean,
) {
    val unknown = stringResource(R.string.unknown)
    Row(horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
        val count = badge?.full ?: if (empty) "0" else unknown
        CountTile(count, stringResource(R.string.needs_you), Modifier.weight(1f), waiting = badge?.positive == true)
        CountTile(home.bar.working?.toString() ?: unknown, stringResource(R.string.working), Modifier.weight(1f))
        CountTile(home.bar.idle?.toString() ?: unknown, stringResource(R.string.idle), Modifier.weight(1f))
    }
}

@Composable
private fun CountTile(
    count: String,
    label: String,
    modifier: Modifier,
    waiting: Boolean = false,
) {
    Surface(
        modifier = modifier,
        shape = MaterialTheme.shapes.medium,
        color = if (waiting) BrandTheme.waiting else MaterialTheme.colorScheme.surface,
        contentColor = if (waiting) BrandTheme.onWaiting else MaterialTheme.colorScheme.onSurface,
    ) {
        Column(Modifier.padding(BrandTheme.contentGap)) {
            Text(count, style = MaterialTheme.typography.titleLarge)
            Text(label, style = MaterialTheme.typography.labelMedium)
        }
    }
}

@Composable
private fun NeedRow(
    need: NeedItem,
    lead: String,
    repository: String?,
    open: () -> Unit,
    dispatch: (Event) -> Unit,
) {
    val dismiss = need.dismiss
    val (icon, label) = kindPresentation(need.kind)
    OutlinedCard {
        ListItem(
            modifier = Modifier.clickable(onClick = open),
            leadingContent = {
                Surface(shape = MaterialTheme.shapes.small, color = BrandTheme.waitingSoft, contentColor = BrandTheme.waitingText) {
                    Icon(painterResource(icon), stringResource(label), Modifier.padding(BrandTheme.compactGap).size(20.dp))
                }
            },
            headlineContent = { Text(need.title, style = MaterialTheme.typography.titleMedium) },
            supportingContent = {
                Text(
                    if (repository == null) lead else stringResource(R.string.lead_repository, lead, repository),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            },
            trailingContent = { Text(need.age, style = MaterialTheme.typography.labelSmall) },
        )
        if (dismiss != null) {
            Column(Modifier.padding(horizontal = BrandTheme.contentGap)) {
                DismissNeedButton(dismiss, dispatch)
                DismissNeedFailure(dismiss, dispatch)
            }
        }
    }
}

@Composable
private fun liveLabel(status: LiveStatus): String =
    when (status) {
        LiveStatus.Connecting -> stringResource(R.string.connecting)
        LiveStatus.Live -> stringResource(R.string.live)
        LiveStatus.Paused -> stringResource(R.string.paused)
        is LiveStatus.Delayed -> stringResource(R.string.delayed_hosts, status.value.joinToString(", "))
    }

internal data class InboxBadge(
    val short: String,
    val full: String,
    val positive: Boolean,
)

@Composable
internal fun inboxBadge(home: HomeView): InboxBadge? =
    when (val badge = home.list?.needsBadge) {
        NeedsBadge.Hidden, null -> {
            home.bar.needCount?.let { exactBadge(it) }
        }

        NeedsBadge.Unknown -> {
            val unknown = stringResource(R.string.unknown)
            InboxBadge(unknown, unknown, positive = false)
        }

        is NeedsBadge.Exact -> {
            exactBadge(badge.value)
        }

        is NeedsBadge.Partial -> {
            val label = badge.value?.let { stringResource(R.string.partial_count, it.toLong()) } ?: stringResource(R.string.partial)
            InboxBadge("!", label, positive = (badge.value ?: 0u) > 0u)
        }
    }

@Composable
private fun exactBadge(value: UInt): InboxBadge {
    val count = value.toString()
    return InboxBadge(if (value > 99u) stringResource(R.string.badge_overflow) else count, count, positive = value > 0u)
}

private fun kindPresentation(kind: NeedKind): Pair<Int, Int> =
    when (kind) {
        NeedKind.ASK -> R.drawable.symbol_ask to R.string.ask
        NeedKind.BLOCKED -> R.drawable.symbol_blocked to R.string.blocked
        NeedKind.PROMPT -> R.drawable.symbol_prompt to R.string.prompt
        NeedKind.IDLE -> R.drawable.symbol_idle to R.string.idle
    }
