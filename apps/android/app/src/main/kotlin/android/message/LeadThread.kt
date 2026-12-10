package ee.dogsled.android.message

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.AgentKey
import app.AskKey
import app.Event
import app.NeedItem
import app.Panel
import app.TeamView
import app.ViewModel
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.waitingSoft
import ee.dogsled.android.designsystem.theme.waitingText

private val tabs = listOf(Panel.CHAT, Panel.TODOS, Panel.TEAM, Panel.PULLS, Panel.FILES, Panel.DECISIONS)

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
    Column {
        SingleChoiceSegmentedButtonRow(
            Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = BrandTheme.compactGap),
        ) {
            for ((index, tab) in tabs.withIndex()) {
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
                val label =
                    when {
                        count == null -> name
                        tab == Panel.TODOS && completed != null -> {
                            stringResource(R.string.tab_progress, name, completed.toLong(), count.toLong())
                        }

                        else -> stringResource(R.string.tab_count, name, count.toLong())
                    }
                SegmentedButton(
                    selected = panel == tab,
                    onClick = { selectPanel(tab) },
                    shape = SegmentedButtonDefaults.itemShape(index, tabs.size),
                    icon = {},
                ) { Text(label) }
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

@Composable
internal fun NeedsYouLabel() {
    Surface(
        modifier = Modifier.padding(end = BrandTheme.compactGap),
        color = BrandTheme.waitingSoft,
        contentColor = BrandTheme.waitingText,
        shape = MaterialTheme.shapes.small,
    ) {
        Text(
            stringResource(R.string.needs_you),
            modifier = Modifier.padding(BrandTheme.compactGap),
            style = MaterialTheme.typography.labelMedium,
        )
    }
}
