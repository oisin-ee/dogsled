package ee.dogsled.android.message

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.AgentKey
import app.Anchor
import app.Event
import app.HistoryPage
import app.HistoryRow
import app.HomeEvent
import app.Record
import app.ThreadEvent
import app.ThreadIntent
import app.ThreadView
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.screenGutter
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first

@Composable
internal fun ThreadTimeline(
    thread: ThreadView?,
    homeIdentity: ULong?,
    modifier: Modifier,
    dispatch: (Event) -> Unit,
    footer: LazyListScope.() -> Unit,
) {
    val page = thread?.history
    val detail = thread?.historyDetail
    val state = rememberLazyListState()
    val owner = LocalLifecycleOwner.current
    val nowMs by produceState(System.currentTimeMillis(), owner) {
        owner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                value = System.currentTimeMillis()
                delay(60_000)
            }
        }
    }
    val latest = page != null && page.newer == null
    var jumpToLatest by remember { mutableStateOf(false) }
    var requestedWork by remember(page?.generation, page?.earlier, page?.newer) { mutableStateOf<Anchor?>(null) }
    var work by remember(page?.generation, requestedWork?.id) { mutableStateOf<HistoryPage?>(null) }
    var loadingRecord by remember(page?.generation, page?.earlier, page?.newer) { mutableStateOf<Record?>(null) }
    val bodies = remember(page?.generation, page?.earlier, page?.newer) { mutableStateMapOf<String, Record>() }
    val receipt =
        page?.rows?.firstNotNullOfOrNull { row ->
            val record = (row as? HistoryRow.Message)?.value ?: return@firstNotNullOfOrNull null
            (bodies[record.id] ?: record).readEdge
        }
    val focused = LocalWindowInfo.current.isWindowFocused
    LaunchedEffect(homeIdentity, receipt, focused, owner) {
        if (homeIdentity == null || receipt == null || !focused) return@LaunchedEffect
        owner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            snapshotFlow {
                val layout = state.layoutInfo
                layout.visibleItemsInfo.any { item ->
                    val visible = item.offset < layout.viewportEndOffset && item.offset + item.size > layout.viewportStartOffset
                    item.key == "history:${receipt.id}" && visible
                }
            }.first { it }
            dispatch(Event.Home(HomeEvent.VisibleReply(homeIdentity, AgentKey(receipt.host, receipt.pane), receipt.session, receipt.id)))
        }
    }

    fun act(intent: ThreadIntent) {
        thread?.let { dispatch(Event.Thread(ThreadEvent.Act(it.generation, intent))) }
    }

    LaunchedEffect(jumpToLatest, latest) {
        if (jumpToLatest && latest) {
            state.requestScrollToItem(0)
            jumpToLatest = false
        }
    }
    LaunchedEffect(detail, requestedWork) {
        if (detail != null && detail.anchor == requestedWork) work = detail.page
    }
    LaunchedEffect(detail, loadingRecord) {
        val record = loadingRecord ?: return@LaunchedEffect
        if (detail == null || detail.anchor != record.continuation) return@LaunchedEffect
        val part = detail.page.rows.firstNotNullOfOrNull { (it as? HistoryRow.Message)?.value?.takeIf { it.id == record.id } }
        val joined = part?.let { record.appendPart(it) }
        loadingRecord = joined?.takeIf { it.continuation != null }
        if (joined != null) {
            val next = joined.continuation
            if (next == null) {
                bodies[record.id] = joined
            } else {
                act(ThreadIntent.Page(next))
            }
        }
    }

    fun showWork(anchor: Anchor) {
        loadingRecord = null
        requestedWork = anchor
        act(ThreadIntent.Page(anchor))
    }

    fun showRest(
        record: Record,
        inWork: Boolean,
    ) {
        val anchor = record.continuation ?: return
        if (!inWork) requestedWork = null
        loadingRecord = record
        act(ThreadIntent.Page(anchor))
    }

    LazyColumn(
        modifier = modifier,
        state = state,
        reverseLayout = true,
        contentPadding = PaddingValues(start = BrandTheme.screenGutter, top = BrandTheme.screenGutter, end = BrandTheme.screenGutter),
        verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap, Alignment.Bottom),
    ) {
        // Keep a permanent bottom key. Compose retains it while following the tail,
        // and retains the reader's visible row key if they scroll into the history.
        item(key = "thread-tail") { Spacer(Modifier) }
        footer()
        if (page?.newer == null) {
            thread?.liveEdge?.let { edge ->
                items(edge.calls.asReversed(), key = { "call:${it.id}" }) { LiveCall(it.name) }
                edge.reasoning?.let { text -> item(key = "live-thought") { LiveThought(text) } }
            }
        }
        if (page != null) {
            if (page.newer != null) {
                item(key = "latest") {
                    TextButton(onClick = {
                        loadingRecord = null
                        jumpToLatest = true
                        act(ThreadIntent.Latest)
                    }) { Text(stringResource(R.string.thread_latest)) }
                }
            }
            for (row in page.rows.asReversed()) {
                when (row) {
                    is HistoryRow.Message -> {
                        val original = row.value
                        item(key = "history:${original.id}") {
                            val record = bodies[original.id] ?: original
                            ThreadRecord(record, nowMs, loadingRecord?.id) { showRest(record, inWork = false) }
                        }
                    }

                    is HistoryRow.Work -> {
                        val fold = row.value
                        val expanded = requestedWork?.id == fold.first
                        val workPage = work
                        if (expanded && workPage != null) {
                            foldedRows(fold.first, workPage, ::showWork) { original ->
                                val record = bodies[original.id] ?: original
                                ThreadRecord(record, nowMs, loadingRecord?.id) { showRest(record, inWork = true) }
                            }
                        }
                        item(key = "history:${fold.first}") {
                            WorkFold(fold, expanded) {
                                if (expanded) {
                                    loadingRecord = null
                                    requestedWork = null
                                } else {
                                    showWork(fold.expand)
                                }
                            }
                        }
                    }
                }
            }
            if (page.empty) item(key = "history-empty") { Text(stringResource(R.string.thread_empty)) }
            val earlier = page.earlier
            if (earlier != null) {
                item(key = "earlier") {
                    TextButton(onClick = {
                        loadingRecord = null
                        act(ThreadIntent.Page(earlier))
                    }) { Text(stringResource(R.string.thread_earlier, page.earlierRecords.toLong())) }
                }
            } else if (page.startTruncated) {
                item(key = "history-truncated") { Text(stringResource(R.string.thread_truncated)) }
            }
        }
        thread?.header?.state?.let { label -> item(key = "thread-state") { Text(label) } }
    }
}

private fun LazyListScope.foldedRows(
    foldId: String,
    page: HistoryPage,
    show: (Anchor) -> Unit,
    record: @Composable (Record) -> Unit,
) {
    page.newer?.let { anchor ->
        item(key = "more-work:$foldId") {
            TextButton(onClick = { show(anchor) }) { Text(stringResource(R.string.thread_more_work)) }
        }
    }
    for (row in page.rows.asReversed()) {
        if (row is HistoryRow.Message) item(key = "work-record:${row.value.id}") { record(row.value) }
    }
    page.earlier?.let { anchor ->
        item(key = "earlier-work:$foldId") {
            TextButton(onClick = { show(anchor) }) { Text(stringResource(R.string.thread_earlier_work)) }
        }
    }
}

/** Join the same display fields as the web transcript. Only a matching core anchor may supply a part. */
private fun Record.appendPart(part: Record): Record? {
    val tool = tool
    val extra = part.tool
    val joinedTool =
        if (tool != null && extra != null) {
            val fields = tool.fields.toMutableList()
            for (field in extra.fields) {
                if (field.continued) {
                    val previous = fields.lastOrNull() ?: return null
                    fields[fields.lastIndex] = previous.copy(value = previous.value + field.value)
                } else {
                    fields.add(field)
                }
            }
            val operation = extra.operation?.let { tool.operation.orEmpty() + it } ?: tool.operation
            tool.copy(operation = operation, fields = fields)
        } else {
            tool
        }
    return copy(
        author = author + part.author,
        source = source + part.source,
        text = text + part.text,
        tool = joinedTool,
        readEdge = part.readEdge,
        continuation = part.continuation,
    )
}
