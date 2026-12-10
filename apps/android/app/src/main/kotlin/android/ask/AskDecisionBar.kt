package ee.dogsled.android.ask

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.AskAction
import app.AskData
import app.AskEvent
import app.AskIntent
import app.AskOutcomeKind
import app.AskSubmission
import app.AskView
import app.Event
import app.Tab
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.inbox.DismissNeedButton

@Composable
internal fun AskDecisionBar(
    data: AskData,
    view: AskView,
    act: (AskIntent) -> Unit,
    dispatch: (Event) -> Unit,
) {
    if (view.outcomes.isEmpty() && view.submission != AskSubmission.Pending && view.dismiss == null) return
    if (view.editor != null || data.outcome != null || data.withdrawn || data.dismissed) return
    val plan = data.path != null
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.fillMaxWidth(), shadowElevation = 2.dp) {
        Column(
            Modifier.padding(horizontal = BrandTheme.screenGutter, vertical = BrandTheme.compactGap),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
        ) {
            if (plan && (view.writable || data.general.isNotBlank())) AskGeneralNote(data, view.writable, act)
            view.outcomes.firstNotNullOfOrNull { it.hint }?.let { hint ->
                Text(
                    hint,
                    style = MaterialTheme.typography.labelMedium,
                    modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                )
            }
            if (view.submission == AskSubmission.Pending) {
                LoadingLabel(stringResource(R.string.loading))
            } else {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
                    if (!plan) view.dismiss?.let { DismissNeedButton(it, dispatch) }
                    view.outcomes.firstOrNull { it.kind == AskOutcomeKind.REQUESTCHANGES }?.let { AskActionButton(it, data, act) }
                    view.outcomes
                        .firstOrNull { it.kind == AskOutcomeKind.APPROVE || it.kind == AskOutcomeKind.SENDANSWERS }
                        ?.let { AskActionButton(it, data, act) }
                }
                if (plan) view.dismiss?.let { DismissNeedButton(it, dispatch, label = R.string.dismiss_without_reply) }
            }
        }
    }
}

@Composable
private fun AskActionButton(
    action: AskAction,
    data: AskData,
    act: (AskIntent) -> Unit,
) {
    val send = { act(AskIntent.SendOutcome(action.kind)) }
    when (action.kind) {
        AskOutcomeKind.APPROVE -> {
            Button(enabled = action.enabled, onClick = send) {
                Icon(painterResource(R.drawable.symbol_done), contentDescription = null)
                Text(stringResource(R.string.ask_approve), modifier = Modifier.padding(start = BrandTheme.compactGap))
            }
        }

        AskOutcomeKind.REQUESTCHANGES -> {
            OutlinedButton(enabled = action.enabled, onClick = send) {
                Text(stringResource(R.string.request_changes))
            }
        }

        AskOutcomeKind.SENDANSWERS -> {
            Button(enabled = action.enabled, onClick = send) {
                Icon(painterResource(R.drawable.symbol_send_answer), contentDescription = null)
                Text(
                    pluralStringResource(R.plurals.submit_answers_count, data.total.toInt()),
                    modifier = Modifier.padding(start = BrandTheme.compactGap),
                )
            }
        }

        AskOutcomeKind.REJECT -> {} // Reject is confirmed separately.
    }
}

@Composable
internal fun AskMenu(
    view: AskView,
    data: AskData,
    dispatch: (Event) -> Unit,
) {
    var expanded by remember(view.control) { mutableStateOf(false) }
    var rejecting by remember(view.control) { mutableStateOf(false) }
    val reject = view.outcomes.firstOrNull { it.kind == AskOutcomeKind.REJECT }
    val changes = data.path != null && data.hasPrevious
    if (!changes && reject == null && !view.writable) return
    val act = { intent: AskIntent -> dispatch(Event.Ask(AskEvent.Act(view.control, intent))) }
    Box {
        IconButton(onClick = { expanded = true }) {
            Icon(painterResource(R.drawable.symbol_more), stringResource(R.string.ask_more_actions))
        }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            if (changes) {
                DropdownMenuItem(text = { Text(stringResource(R.string.changes)) }, onClick = {
                    expanded = false
                    act(AskIntent.Tab(Tab.CHANGES))
                })
            }
            if (view.writable && data.total > 0u) {
                DropdownMenuItem(text = { Text(stringResource(R.string.ask_save_answers)) }, onClick = {
                    expanded = false
                    act(AskIntent.SaveAnswers)
                })
            }
            if (reject != null) {
                DropdownMenuItem(text = { Text(stringResource(R.string.ask_reject)) }, enabled = reject.enabled, onClick = {
                    expanded = false
                    rejecting = true
                })
            }
        }
    }
    if (rejecting && reject?.enabled == true) {
        RejectAsk(data.reason, cancel = { rejecting = false }, act = act) { rejecting = false }
    }
}

@Composable
private fun RejectAsk(
    reason: String,
    cancel: () -> Unit,
    act: (AskIntent) -> Unit,
    finish: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = cancel,
        title = { Text(stringResource(R.string.ask_reject)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
                Text(stringResource(R.string.ask_reject_explanation))
                OutlinedTextField(
                    value = reason,
                    onValueChange = { act(AskIntent.EditReason(it)) },
                    label = { Text(stringResource(R.string.reject_reason)) },
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = {
            Button(onClick = {
                act(AskIntent.SendOutcome(AskOutcomeKind.REJECT))
                finish()
            }) { Text(stringResource(R.string.ask_reject)) }
        },
        dismissButton = { TextButton(onClick = cancel) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
internal fun AskGeneralNote(
    data: AskData,
    editable: Boolean,
    act: (AskIntent) -> Unit,
) {
    if (!editable && data.general.isBlank()) return
    Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
        val label = stringResource(if (data.path != null) R.string.general_note else R.string.ask_general_note)
        if (editable) {
            OutlinedTextField(
                value = data.general,
                onValueChange = { act(AskIntent.EditGeneral(it)) },
                label = { Text(label) },
                leadingIcon = { Icon(painterResource(R.drawable.symbol_note), contentDescription = null) },
                maxLines = 3,
                modifier = Modifier.fillMaxWidth(),
            )
            if (data.general.isNotBlank()) {
                TextButton(onClick = { act(AskIntent.SaveGeneral) }) { Text(stringResource(R.string.save_note)) }
            }
        } else {
            Text(label, style = MaterialTheme.typography.titleMedium)
            Text(data.general)
        }
    }
}

@Composable
internal fun AskResult(data: AskData) {
    val outcome = data.outcome
    val title =
        when {
            outcome != null -> {
                when (outcome.kind) {
                    AskOutcomeKind.APPROVE -> R.string.approved
                    AskOutcomeKind.REQUESTCHANGES -> R.string.changes_requested
                    AskOutcomeKind.SENDANSWERS -> R.string.ask_answers_sent
                    AskOutcomeKind.REJECT -> R.string.ask_rejected
                }
            }

            data.dismissed -> {
                R.string.ask_dismissed
            }

            data.withdrawn -> {
                R.string.ask_withdrawn
            }

            else -> {
                return
            }
        }
    Column(
        Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
    ) {
        SectionHeading(stringResource(title))
        if (outcome?.autonomous == true) Text(stringResource(R.string.ask_decided_autonomously))
        outcome?.reason?.takeIf { it.isNotEmpty() }?.let { Text(it) }
    }
}
