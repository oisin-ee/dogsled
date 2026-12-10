package ee.dogsled.android.message

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.AgentKey
import app.AskKey
import app.Event
import app.Header
import app.NeedItem
import app.Panel
import app.TeamView
import app.ViewModel
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.waitingSoft
import ee.dogsled.android.designsystem.theme.waitingText

// The approved phone thread shows Chat, Todos, Team and PRs. The More panels menu opens the rest.
private val rowTabs = listOf(Panel.CHAT, Panel.TODOS, Panel.TEAM, Panel.PULLS)
private val menuTabs = listOf(Panel.FILES, Panel.DECISIONS)

@Composable
internal fun LeadThread(
    target: AgentKey,
    panel: Panel,
    view: ViewModel,
    pendingAsk: NeedItem?,
    selectPanel: (Panel) -> Unit,
    selectMember: (AgentKey) -> Unit,
    answer: (NeedItem) -> Unit,
    openPlan: (AskKey) -> Unit,
    dispatch: (Event) -> Unit,
) {
    val header = view.thread?.takeIf { it.target == target }?.header
    val tabs = if (panel in rowTabs) rowTabs else rowTabs + panel
    var morePanels by remember { mutableStateOf(false) }
    Column {
        Row(verticalAlignment = Alignment.CenterVertically) {
            // The approved tab row: segments on a sunken track, the selected one raised with its
            // icon, and no borders.
            val track = MaterialTheme.colorScheme.surfaceContainerHigh
            Surface(
                modifier = Modifier.weight(1f).padding(start = BrandTheme.compactGap),
                color = track,
                shape = MaterialTheme.shapes.medium,
            ) {
                SingleChoiceSegmentedButtonRow(Modifier.horizontalScroll(rememberScrollState()).padding(2.dp)) {
                    for (tab in tabs) {
                        SegmentedButton(
                            selected = panel == tab,
                            onClick = { selectPanel(tab) },
                            shape = MaterialTheme.shapes.small,
                            colors =
                                SegmentedButtonDefaults.colors(
                                    activeContainerColor = MaterialTheme.colorScheme.surface,
                                    inactiveContainerColor = track,
                                    activeBorderColor = track,
                                    inactiveBorderColor = track,
                                ),
                            icon = { if (panel == tab) Icon(painterResource(tabIcon(tab)), null, Modifier.size(18.dp)) },
                        ) { Text(tabLabel(tab, header), maxLines = 1) }
                    }
                }
            }
            IconButton(onClick = { morePanels = true }) {
                Icon(painterResource(R.drawable.symbol_more), stringResource(R.string.more_panels))
            }
            DropdownMenu(expanded = morePanels, onDismissRequest = { morePanels = false }) {
                for (tab in menuTabs) {
                    DropdownMenuItem(
                        text = { Text(tabLabel(tab, header)) },
                        onClick = {
                            morePanels = false
                            selectPanel(tab)
                        },
                    )
                }
            }
        }
        key(target, panel) {
            if (panel == Panel.CHAT) {
                MessageScreen(target, view, pendingAsk, answer, dispatch)
            } else {
                TeamPanel(panel, view.team as? TeamView.Detail, selectMember, openPlan, dispatch)
            }
        }
    }
}

private fun tabIcon(tab: Panel): Int =
    when (tab) {
        Panel.CHAT -> R.drawable.symbol_chat
        Panel.TODOS -> R.drawable.symbol_done
        Panel.TEAM -> R.drawable.symbol_leads
        Panel.PULLS -> R.drawable.symbol_branch
        Panel.FILES -> R.drawable.symbol_folder
        Panel.DECISIONS -> R.drawable.symbol_note
    }

@Composable
private fun tabLabel(
    tab: Panel,
    header: Header?,
): String {
    val name =
        stringResource(
            when (tab) {
                Panel.CHAT -> R.string.thread_chat
                Panel.TODOS -> R.string.thread_todos
                Panel.TEAM -> R.string.thread_team
                Panel.PULLS -> R.string.thread_pulls
                Panel.FILES -> R.string.thread_files
                Panel.DECISIONS -> R.string.thread_decisions
            },
        )
    val count =
        when (tab) {
            Panel.CHAT -> null
            Panel.TODOS -> header?.todos
            Panel.TEAM -> header?.team
            Panel.PULLS -> header?.pulls
            Panel.FILES -> header?.files
            Panel.DECISIONS -> header?.decisions?.toULong()
        }
    val completed = header?.completed
    return when {
        count == null -> name
        tab == Panel.TODOS && completed != null -> {
            stringResource(R.string.tab_progress, name, completed.toLong(), count.toLong())
        }

        else -> stringResource(R.string.tab_count, name, count.toLong())
    }
}

@Composable
internal fun NeedsYouLabel() {
    // The approved pill: a bell and the words, in the waiting colours.
    Surface(
        modifier = Modifier.padding(end = BrandTheme.compactGap),
        color = BrandTheme.waitingSoft,
        contentColor = BrandTheme.waitingText,
        shape = CircleShape,
    ) {
        Row(
            modifier = Modifier.padding(horizontal = BrandTheme.contentGap, vertical = BrandTheme.compactGap),
            horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(painterResource(R.drawable.symbol_bell), null, Modifier.size(14.dp))
            Text(stringResource(R.string.needs_you), style = MaterialTheme.typography.labelMedium, maxLines = 1)
        }
    }
}
