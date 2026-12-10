package ee.dogsled.android.message

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import app.AgentKey
import app.Availability
import app.Delivery
import app.Event
import app.NeedItem
import app.ThreadError
import app.ThreadEvent
import app.ThreadIntent
import app.ViewModel
import ee.dogsled.android.InlineErrorNotice
import ee.dogsled.android.LiveFailure
import ee.dogsled.android.R
import ee.dogsled.android.RequestErrorNotice
import ee.dogsled.android.designsystem.components.InlineFailure
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.failures

@Composable
internal fun MessageScreen(
    target: AgentKey,
    view: ViewModel,
    pendingAsk: NeedItem?,
    answer: (NeedItem) -> Unit,
    dispatch: (Event) -> Unit,
) {
    val thread = view.thread?.takeIf { it.target == target }
    val composer = thread?.composer
    val draft = view.messageDraft?.takeIf { it.target == target && it.generation == thread?.generation }
    val live = view.live
    val history = thread?.history
    val retained = history != null || draft != null
    Column(Modifier.fillMaxSize()) {
        ThreadTimeline(
            thread = thread,
            modifier = Modifier.weight(1f),
            dispatch = dispatch,
            footer = {
                if (pendingAsk != null) item(key = "pending-ask") { PendingAskCard(pendingAsk) { answer(pendingAsk) } }
                if (composer != null && composer.outbox.isNotEmpty()) {
                    items(composer.outbox.asReversed(), key = { "outbox:${it.id}" }) { entry ->
                        ListItem(
                            headlineContent = { Text(entry.message) },
                            supportingContent = {
                                val label = stringResource(deliveryLabel(entry.delivery))
                                val polite = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
                                if (entry.delivery == Delivery.SENDING) LoadingLabel(label, polite) else Text(label, polite)
                            },
                        )
                    }
                    item(key = "outbox-heading") { SectionHeading(stringResource(R.string.outbox)) }
                }
                composer?.error?.let { error ->
                    item(key = "composer-error") {
                        when (error) {
                            is ThreadError.Common -> RequestErrorNotice(error.value, dispatch)
                            is ThreadError.BlockedNonReply -> InlineErrorNotice(error.value, dispatch)
                            is ThreadError.NotSent -> InlineErrorNotice(error.value, dispatch)
                        }
                    }
                }
                val availability = thread?.availability
                if (availability != Availability.CURRENT || history == null) {
                    item(key = "availability") {
                        when (availability) {
                            null, Availability.LOADING, Availability.CURRENT -> {
                                if (history == null) {
                                    val label = stringResource(R.string.loading_conversation)
                                    CircularProgressIndicator(Modifier.semantics { contentDescription = label })
                                }
                            }

                            Availability.MISSING -> Text(stringResource(R.string.agent_missing))
                            Availability.DISCONNECTED -> Text(stringResource(R.string.agent_disconnected, target.host))
                            Availability.HISTORYUNAVAILABLE -> {
                                val error = view.conversation?.unavailable
                                if (error != null) {
                                    LiveFailure(error, retained, dispatch)
                                } else {
                                    InlineFailure(title = stringResource(R.string.history_unavailable))
                                }
                            }

                            Availability.LASTKNOWN -> Text(stringResource(R.string.last_known))
                        }
                    }
                }
                items(live.failures(live.portal, live.board, live.agents).asReversed()) {
                    LiveFailure(it, retained, dispatch)
                }
            },
        )
        Column(
            Modifier.padding(BrandTheme.screenGutter),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
        ) {
            thread?.now?.takeIf { it.running == true }?.let { ThreadNow(it) }
            if (composer != null && draft != null) {
                OutlinedTextField(
                    value = draft.text,
                    onValueChange = { dispatch(Event.Thread(ThreadEvent.Act(draft.generation, ThreadIntent.EditDraft(it)))) },
                    enabled = composer.writable,
                    label = { Text(stringResource(R.string.message)) },
                    modifier = Modifier.fillMaxWidth(),
                    maxLines = 4,
                )
                Button(
                    enabled = composer.canSend,
                    onClick = { dispatch(Event.Thread(ThreadEvent.Act(draft.generation, ThreadIntent.Send(draft.revision)))) },
                ) { Text(stringResource(R.string.send)) }
            }
        }
    }
}

@Composable
private fun PendingAskCard(
    need: NeedItem,
    answer: () -> Unit,
) {
    OutlinedCard(Modifier.fillMaxWidth()) {
        ListItem(
            headlineContent = { Text(need.title, style = MaterialTheme.typography.titleMedium) },
            overlineContent = { Text(stringResource(R.string.lead_repository, stringResource(R.string.ask), need.age)) },
            leadingContent = { Icon(painterResource(R.drawable.symbol_ask), contentDescription = null) },
        )
        TextButton(onClick = answer, modifier = Modifier.padding(horizontal = BrandTheme.compactGap)) {
            Text(stringResource(R.string.answer_ask))
        }
    }
}

private fun deliveryLabel(delivery: Delivery): Int =
    when (delivery) {
        Delivery.SENDING -> R.string.sending
        Delivery.QUEUED -> R.string.queued
        Delivery.SENT -> R.string.sent
        Delivery.NOTCONFIRMED -> R.string.not_confirmed
        Delivery.NOTSENT -> R.string.not_sent
    }
