package ee.dogsled.android.home

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.Surface
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import app.Event
import app.Freshness
import app.HomeView
import app.InboxEvent
import app.ListState
import app.LiveStatus
import app.LiveView
import app.NeedItem
import app.NeedKind
import app.NeedPreviewKind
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
import ee.dogsled.android.designsystem.theme.largeText
import ee.dogsled.android.designsystem.theme.onWaiting
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.designsystem.theme.waiting
import ee.dogsled.android.designsystem.theme.waitingSoft
import ee.dogsled.android.designsystem.theme.waitingText
import ee.dogsled.android.failures
import ee.dogsled.android.inbox.DismissNeedButton
import ee.dogsled.android.inbox.DismissNeedFailure
import ee.dogsled.android.view
import kotlinx.coroutines.launch

@Composable
internal fun NeedsYouScreen(
    home: HomeView,
    live: LiveView,
    query: String,
    open: (NeedItem) -> Unit,
    dispatch: (Event) -> Unit,
) {
    val list = home.list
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
        if (home.bar.live != LiveStatus.Live) {
            item {
                ProvideTextStyle(MaterialTheme.typography.labelLarge) {
                    val live = liveLabel(home.bar.live)
                    if (home.bar.live == LiveStatus.Connecting) LoadingLabel(live) else Text(live)
                }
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
        val filter = query.trim()
        var matches = 0
        for (card in list.needs) {
            val repository = sectionByLead[card.owner]
            val needs =
                card.items.filter {
                    it.title.contains(filter, ignoreCase = true) ||
                        card.title.contains(filter, ignoreCase = true) ||
                        repository?.contains(filter, ignoreCase = true) == true
                }
            matches += needs.size
            items(needs, key = { listOf(it.kind.name, it.host, it.pane, it.id, it.revision.toString()).joinToString("\u0000") }) { need ->
                NeedRow(need, card.title, { open(need) }, dispatch)
            }
        }
        if (filter.isNotEmpty() && matches == 0 && list.needs.isNotEmpty()) {
            item { EmptyContent(stringResource(R.string.no_matching_asks)) }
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
    // Three equal tiles; a tile whose label cannot fit at a large text size moves to a new row
    // instead of breaking the word.
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
        verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
        // At the largest text sizes each tile takes its own row, as on iOS.
        maxItemsInEachRow = if (BrandTheme.largeText) 1 else 3,
    ) {
        val count = badge?.full ?: if (empty) "0" else unknown
        CountTile(count, stringResource(R.string.inbox_need_you), Modifier.weight(1f), waiting = badge?.positive == true)
        CountTile(home.bar.working?.toString() ?: unknown, stringResource(R.string.inbox_working), Modifier.weight(1f))
        CountTile(home.bar.idle?.toString() ?: unknown, stringResource(R.string.inbox_idle), Modifier.weight(1f))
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

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun NeedRow(
    need: NeedItem,
    lead: String,
    open: () -> Unit,
    dispatch: (Event) -> Unit,
) {
    val dismiss = need.dismiss
    if (dismiss?.allowed == true) {
        val state = rememberSwipeToDismissBoxState()
        val scope = rememberCoroutineScope()
        SwipeToDismissBox(
            state = state,
            enableDismissFromStartToEnd = false,
            onDismiss = { value ->
                if (value == SwipeToDismissBoxValue.EndToStart) dispatch(Event.Inbox(InboxEvent.Dismiss(dismiss.key)))
                scope.launch { state.reset() }
            },
            backgroundContent = {
                Surface(shape = MaterialTheme.shapes.medium, color = BrandTheme.waitingSoft, contentColor = BrandTheme.waitingText) {
                    Box(Modifier.fillMaxSize().padding(BrandTheme.contentGap), contentAlignment = Alignment.CenterEnd) {
                        Text(stringResource(R.string.dismiss_need))
                    }
                }
            },
        ) { NeedCardContent(need, lead, open, dispatch) }
    } else {
        NeedCardContent(need, lead, open, dispatch)
    }
}

@Composable
private fun NeedCardContent(
    need: NeedItem,
    lead: String,
    open: () -> Unit,
    dispatch: (Event) -> Unit,
) {
    val dismiss = need.dismiss
    val preview = need.preview
    val (icon, label) = need.presentation()
    val dismissLabel = stringResource(R.string.dismiss_need)
    val dismissAction =
        if (dismiss?.allowed == true) {
            Modifier.semantics {
                customActions =
                    listOf(
                        CustomAccessibilityAction(dismissLabel) {
                            dispatch(Event.Inbox(InboxEvent.Dismiss(dismiss.key)))
                            true
                        },
                    )
            }
        } else {
            Modifier
        }
    OutlinedCard {
        ListItem(
            modifier = dismissAction.clickable(onClick = open),
            leadingContent = {
                Surface(shape = MaterialTheme.shapes.small, color = BrandTheme.waitingSoft, contentColor = BrandTheme.waitingText) {
                    Icon(painterResource(icon), stringResource(label), Modifier.padding(BrandTheme.compactGap).size(20.dp))
                }
            },
            headlineContent = { Text(need.title, style = MaterialTheme.typography.titleMedium) },
            supportingContent = {
                val metadata =
                    listOfNotNull(
                        preview?.lead ?: lead,
                        stringResource(label),
                        if (preview?.kind == NeedPreviewKind.PLANREVIEW) {
                            stringResource(R.string.revision_number, need.revision.toLong())
                        } else {
                            null
                        },
                        preview?.questions?.takeIf { it > 0uL }?.let {
                            pluralStringResource(R.plurals.ask_questions, it.coerceAtMost(Int.MAX_VALUE.toULong()).toInt(), it.toLong())
                        },
                    )
                Text(
                    metadata.joinToString(stringResource(R.string.thread_summary_separator)),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            },
            // The approved age is compact ("4m"), as on the web.
            trailingContent = {
                Text(
                    need.age.filterNot { it.isWhitespace() },
                    style = MaterialTheme.typography.labelSmall,
                    fontFamily = FontFamily.Monospace,
                )
            },
        )
        if (preview?.inlineOnPhone == true || dismiss != null) {
            Column(Modifier.padding(horizontal = BrandTheme.contentGap)) {
                if (preview?.inlineOnPhone == true) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (dismiss != null) DismissNeedButton(dismiss, dispatch)
                        Button(onClick = open, modifier = Modifier.weight(1f, fill = false)) { Text(preview.primaryAction) }
                    }
                } else if (dismiss != null && need.kind != NeedKind.ASK) {
                    DismissNeedButton(dismiss, dispatch)
                }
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

internal fun NeedItem.presentation(): Pair<Int, Int> =
    when (kind) {
        NeedKind.ASK ->
            when (preview?.kind) {
                NeedPreviewKind.PLANREVIEW -> R.drawable.symbol_note to R.string.plan_review
                NeedPreviewKind.QUESTIONS -> R.drawable.symbol_ask to R.string.thread_question
                else -> R.drawable.symbol_ask to R.string.ask
            }
        NeedKind.BLOCKED -> R.drawable.symbol_blocked to R.string.blocked
        NeedKind.PROMPT -> R.drawable.symbol_prompt to R.string.prompt
        NeedKind.IDLE -> R.drawable.symbol_idle to R.string.idle
    }
