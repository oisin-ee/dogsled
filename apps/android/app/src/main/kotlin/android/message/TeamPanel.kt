package ee.dogsled.android.message

import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Badge
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import app.AgentKey
import app.AskKey
import app.Body
import app.Event
import app.FileStatus
import app.MemberRole
import app.Panel
import app.Pip
import app.TeamEvent
import app.TeamView
import app.TodoLine
import ee.dogsled.android.LiveFailure
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.InlineFailure
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.running
import ee.dogsled.android.designsystem.theme.screenGutter

@Composable
internal fun TeamPanel(
    panel: Panel,
    detail: TeamView.Detail?,
    selectMember: (AgentKey) -> Unit,
    openPlan: (AskKey) -> Unit,
    dispatch: (Event) -> Unit,
) {
    val body = detail?.body
    LazyColumn(
        contentPadding = PaddingValues(BrandTheme.screenGutter),
        verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
    ) {
        detail?.statusOnly?.let { item { Text(it) } }
        when {
            panel == Panel.TODOS && body is Body.Todos -> {
                val todos = body.value
                todos.notice?.let { item { Text(it) } }
                val total = todos.total
                val completed = todos.completed
                if (total != null && completed != null) {
                    val left = (total - minOf(total, completed)).toLong()
                    item { SectionHeading(pluralStringResource(R.plurals.todos_left, left.toInt(), left)) }
                }
                for (section in todos.sections) {
                    item { SectionHeading(stringResource(R.string.tab_count, section.label, section.count.toLong())) }
                    items(section.rows) { row ->
                        TodoItem(row.line)
                        row.children.forEach { TodoItem(it, Modifier.padding(start = BrandTheme.contentGap)) }
                    }
                }
            }

            panel == Panel.TEAM && body is Body.Team -> {
                val team = body.value
                team.notice?.let { item { Text(it) } }
                for (group in team.groups) {
                    item { SectionHeading(stringResource(R.string.tab_count, group.label, group.rows.size.toLong())) }
                    items(group.rows) { row ->
                        val address = row.address
                        ListItem(
                            headlineContent = { Text(row.name, style = MaterialTheme.typography.titleMedium) },
                            supportingContent = {
                                Column {
                                    Text(row.kind)
                                    row.branch?.let { Text(it, fontFamily = FontFamily.Monospace) }
                                    row.activity?.let { Text(it) }
                                }
                            },
                            leadingContent = {
                                val artwork =
                                    when (row.role) {
                                        MemberRole.WRITER -> R.drawable.brand_momo_avatar_builder
                                        MemberRole.REVIEWER -> R.drawable.brand_kaya_avatar_reviewer
                                        MemberRole.WORKER, MemberRole.SCOUT, MemberRole.ARCHITECT, MemberRole.JOB -> null
                                    }
                                if (artwork == null) {
                                    Icon(painterResource(R.drawable.symbol_account), contentDescription = null)
                                } else {
                                    Image(painterResource(artwork), contentDescription = null, modifier = Modifier.size(36.dp))
                                }
                            },
                            trailingContent = {
                                if (row.pip == Pip.RUNNING) {
                                    Badge(containerColor = MaterialTheme.colorScheme.surfaceContainer, contentColor = BrandTheme.running) {
                                        Text(stringResource(R.string.working))
                                    }
                                }
                            },
                            modifier = if (address == null) Modifier else Modifier.clickable { selectMember(address) },
                        )
                    }
                }
            }

            panel == Panel.PULLS && body is Body.Pulls -> {
                val pulls = body.value
                items(pulls.rows, key = { it.urlKey }) { row ->
                    val handler = LocalUriHandler.current
                    val link = row.link
                    ListItem(
                        headlineContent = { Text(stringResource(R.string.pull_title, row.number.toLong(), row.title)) },
                        supportingContent = { Text(stringResource(R.string.lead_repository, row.state, row.attribution)) },
                        modifier = if (link == null) Modifier else Modifier.clickable { handler.openUri(link) },
                    )
                }
                pulls.notice?.let { notice -> item { if (pulls.reading) LoadingLabel(notice) else Text(notice) } }
            }

            panel == Panel.FILES && body is Body.Files -> {
                val files = body.value
                files.notice?.let { notice -> item { if (files.status == FileStatus.LOADING) LoadingLabel(notice) else Text(notice) } }
                for (group in files.groups) {
                    item { SectionHeading(group.label) }
                    items(group.rows, key = { it.key }) { row ->
                        ListItem(
                            headlineContent = { Text(row.path, fontFamily = FontFamily.Monospace) },
                            supportingContent = {
                                row.previous?.let {
                                    Text(stringResource(R.string.previous_file, it), fontFamily = FontFamily.Monospace)
                                }
                            },
                            leadingContent = { Text(row.code, fontFamily = FontFamily.Monospace) },
                        )
                    }
                }
            }

            panel == Panel.DECISIONS && body is Body.Decisions -> {
                val decisions = body.value
                decisions.error?.let { error -> item { LiveFailure(error, decisions.rows.isNotEmpty(), dispatch) } }
                decisions.retry?.let { instance ->
                    item {
                        TextButton(onClick = { dispatch(Event.Team(TeamEvent.RetryDecisions(instance))) }) {
                            Text(stringResource(R.string.retry))
                        }
                    }
                }
                decisions.notice?.let { notice -> item { if (decisions.loading) LoadingLabel(notice) else Text(notice) } }
                items(decisions.gaps) { InlineFailure(title = it) }
                items(decisions.rows) { row ->
                    ListItem(
                        headlineContent = { Text(row.title, style = MaterialTheme.typography.titleMedium) },
                        supportingContent = {
                            Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
                                Text(stringResource(R.string.lead_repository, row.author, row.source))
                                row.question?.let { Text(it) }
                                row.decision?.let { Text(it) }
                                row.why?.let { Text(it) }
                                row.alternatives?.let { Text(it) }
                                row.plan?.let { plan ->
                                    TextButton(onClick = { openPlan(plan) }) { Text(stringResource(R.string.open_plan)) }
                                }
                            }
                        },
                    )
                }
            }

            else -> item { LoadingContent(stringResource(R.string.loading)) }
        }
    }
}

@Composable
private fun TodoItem(
    line: TodoLine,
    modifier: Modifier = Modifier,
) {
    // The Rust projection provides these marker labels, not a mutable Android checkbox state.
    val icon =
        when (line.status) {
            "Completed" -> R.drawable.symbol_done
            "In progress" -> R.drawable.symbol_working
            "Abandoned" -> R.drawable.symbol_blocked
            else -> R.drawable.symbol_idle
        }
    ListItem(
        modifier = modifier,
        leadingContent = { Icon(painterResource(icon), contentDescription = null, modifier = Modifier.size(20.dp)) },
        headlineContent = { Text(line.text, style = MaterialTheme.typography.titleMedium) },
        supportingContent = {
            Column {
                Text(line.status)
                line.description?.let { Text(it) }
                line.worker?.let { Text(it) }
            }
        },
    )
}
