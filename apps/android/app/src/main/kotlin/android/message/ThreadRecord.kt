package ee.dogsled.android.message

import android.text.format.DateUtils
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import app.Fold
import app.Record
import com.mikepenz.markdown.m3.Markdown
import com.mikepenz.markdown.m3.markdownTypography
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.contentGap
import java.util.Date

@Composable
internal fun ThreadRecord(
    record: Record,
    nowMs: Long,
    loadingId: String?,
    showRest: () -> Unit,
) {
    val owner = record.role == "user" && record.delivery == null
    val tool = record.tool
    var toolOpen by rememberSaveable(record.id) { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
        if (tool == null) {
            if (owner) {
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap, Alignment.End),
                    verticalAlignment = Alignment.Top,
                ) {
                    Surface(
                        modifier = Modifier.weight(1f, fill = false),
                        shape = MaterialTheme.shapes.medium,
                        color = MaterialTheme.colorScheme.primary,
                        contentColor = MaterialTheme.colorScheme.onPrimary,
                    ) {
                        Column(
                            Modifier.padding(BrandTheme.contentGap),
                            verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
                        ) {
                            SelectionContainer { Text(record.text, style = MaterialTheme.typography.bodyMedium) }
                        }
                    }
                }
            } else {
                RecordMeta(record, nowMs)
                record.delivery?.let { Text(it, style = MaterialTheme.typography.labelMedium) }
                SelectionContainer {
                    if (record.role == "assistant") {
                        AgentMarkdown(record.text)
                    } else {
                        Text(record.text, style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }
        } else {
            Disclosure(toolOpen, onClick = { toolOpen = !toolOpen }) {
                val operation = tool.operation ?: stringResource(R.string.thread_tool_call)
                Text(
                    stringResource(R.string.thread_tool_summary, operation, tool.outcome),
                    style = MaterialTheme.typography.labelMedium,
                )
            }
            if (toolOpen) {
                RecordMeta(record, nowMs)
                if (tool.earlierLines > 0u) {
                    Text(
                        pluralStringResource(R.plurals.thread_earlier_lines, tool.earlierLines.toInt(), tool.earlierLines.toLong()),
                        style = MaterialTheme.typography.labelMedium,
                    )
                }
                SelectionContainer {
                    Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
                        for (field in tool.fields) {
                            Column {
                                Text(field.label, style = MaterialTheme.typography.labelMedium)
                                Text(field.value, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
        }
        if (record.continuation != null && (tool == null || toolOpen)) {
            TextButton(onClick = showRest, enabled = loadingId == null) {
                Text(stringResource(if (loadingId == record.id) R.string.loading else R.string.thread_show_rest))
            }
        }
    }
}

@Composable
private fun AgentMarkdown(text: String) {
    val body = MaterialTheme.typography.bodyMedium
    val platformHandler = LocalUriHandler.current
    // Agent text is untrusted. Do not send intent:, file:, or custom schemes to the platform.
    val externalLinks =
        remember(platformHandler) {
            object : UriHandler {
                override fun openUri(uri: String) {
                    when (uri.toUri().scheme?.lowercase()) {
                        "http", "https", "mailto" -> platformHandler.openUri(uri)
                    }
                }
            }
        }
    CompositionLocalProvider(LocalUriHandler provides externalLinks) {
        Markdown(
            content = text,
            modifier = Modifier.fillMaxWidth(),
            typography = markdownTypography(text = body, paragraph = body, list = body),
            error = { Text(text, modifier = it, style = body) },
        )
    }
}

@Composable
private fun RecordMeta(
    record: Record,
    nowMs: Long,
) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (record.role == "assistant") {
            Surface(shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainer) {
                Image(
                    painterResource(R.drawable.brand_momo_head),
                    contentDescription = null,
                    modifier = Modifier.size(24.dp).clip(CircleShape),
                )
            }
        }
        // The approved agent byline is one line: the name and the time. The header and the
        // composer chip name the harness and model.
        val agent = record.role == "assistant"
        Text(
            record.author,
            modifier = Modifier.weight(1f, fill = false),
            style = MaterialTheme.typography.labelLarge,
            fontWeight = FontWeight.Bold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        RecordTime(record.timeMs, record.timeMeaning, nowMs)
        if (!agent) {
            if (record.source.isNotEmpty() && record.role != "user") {
                Text(record.source, style = MaterialTheme.typography.labelMedium)
            }
            val ending =
                when (record.ending) {
                    "ask" -> R.string.thread_question
                    "blocked" -> R.string.blocked
                    "waiting" -> R.string.waiting_on_workers
                    "done" -> R.string.lead_done
                    else -> null
                }
            ending?.let { Text(stringResource(it), style = MaterialTheme.typography.labelMedium) }
        }
    }
}

@Composable
private fun RecordTime(
    timeMs: ULong?,
    meaning: String?,
    nowMs: Long,
) {
    val relative = timeMs?.let { DateUtils.getRelativeTimeSpanString(it.toLong(), nowMs, DateUtils.MINUTE_IN_MILLIS).toString() }
    val label =
        when {
            relative == null -> stringResource(R.string.thread_time_unavailable)
            meaning == null -> relative
            else -> stringResource(R.string.thread_time_description, meaning, relative)
        }
    val context = LocalContext.current
    val time =
        timeMs?.let {
            android.text.format.DateFormat
                .getTimeFormat(context)
                .format(Date(it.toLong()))
        }
    Text(
        time ?: stringResource(R.string.unknown),
        modifier = Modifier.clearAndSetSemantics { contentDescription = label },
        style = MaterialTheme.typography.labelMedium,
        fontFamily = FontFamily.Monospace,
    )
}

@Composable
internal fun WorkFold(
    fold: Fold,
    expanded: Boolean,
    toggle: () -> Unit,
) {
    Disclosure(expanded, onClick = toggle) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
            if (fold.thoughts > 0uL || fold.calls > 0uL) {
                val seconds = fold.elapsedMs?.div(1_000uL)?.toLong()
                val duration =
                    when {
                        seconds == null -> null
                        seconds < 60 -> stringResource(R.string.thread_seconds, seconds)
                        else -> stringResource(R.string.thread_minutes, seconds / 60, seconds % 60)
                    }
                val worked =
                    if (duration == null) {
                        stringResource(R.string.thread_worked)
                    } else {
                        stringResource(R.string.thread_worked_for, duration)
                    }
                Text(worked, style = MaterialTheme.typography.labelMedium)
                WorkCount(R.drawable.symbol_thought, R.plurals.thread_thoughts, fold.thoughts)
                WorkCount(R.drawable.symbol_tool_call, R.plurals.thread_tool_calls, fold.calls)
            }
            if (fold.checkIns > 0uL) {
                Text(
                    pluralStringResource(R.plurals.thread_check_ins, fold.checkIns.toInt(), fold.checkIns.toLong()),
                    style = MaterialTheme.typography.labelMedium,
                )
            }
            if (fold.laterMessages > 0uL) {
                Text(
                    pluralStringResource(R.plurals.thread_later_messages, fold.laterMessages.toInt(), fold.laterMessages.toLong()),
                    style = MaterialTheme.typography.labelMedium,
                )
            }
            if (fold.thoughts == 0uL && fold.calls == 0uL && fold.checkIns == 0uL && fold.laterMessages == 0uL) {
                Text(stringResource(R.string.thread_context), style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}

@Composable
private fun WorkCount(
    icon: Int,
    label: Int,
    count: ULong,
) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(icon), contentDescription = null, modifier = Modifier.size(16.dp))
        Text(pluralStringResource(label, count.toInt(), count.toLong()), style = MaterialTheme.typography.labelMedium)
    }
}

@Composable
private fun Disclosure(
    expanded: Boolean,
    onClick: () -> Unit,
    label: @Composable () -> Unit,
) {
    val state = stringResource(if (expanded) R.string.thread_expanded else R.string.thread_collapsed)
    Surface(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth().semantics { stateDescription = state },
        shape = MaterialTheme.shapes.medium,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(BrandTheme.compactGap),
            horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(
                painterResource(R.drawable.symbol_expand),
                contentDescription = null,
                modifier = Modifier.size(16.dp).rotate(if (expanded) 180f else 0f),
            )
            Box(Modifier.weight(1f)) { label() }
        }
    }
}

@Composable
internal fun LiveThought(text: String) {
    SelectionContainer {
        Text(
            text,
            fontStyle = FontStyle.Italic,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
internal fun LiveCall(name: String) {
    Text(
        stringResource(R.string.thread_running_call, name),
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
