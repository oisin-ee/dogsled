package ee.dogsled.android.lead

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import app.AgentKey
import app.Event
import app.Failure
import app.LeadEvent
import app.StartFailure
import app.StartPhase
import app.StartView
import ee.dogsled.android.InlineErrorNotice
import ee.dogsled.android.R
import ee.dogsled.android.RequestErrorNotice
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap

@Composable
internal fun LeadFailure(
    failure: Failure,
    dispatch: (Event) -> Unit,
) {
    when (failure) {
        is Failure.Common -> RequestErrorNotice(failure.value, dispatch)
        is Failure.Unpublished -> InlineErrorNotice(failure.value, dispatch)
        is Failure.Refused -> InlineErrorNotice(failure.value, dispatch)
        is Failure.Busy -> InlineErrorNotice(failure.value, dispatch)
        is Failure.Timeout -> InlineErrorNotice(failure.value, dispatch)
    }
}

@Composable
internal fun StartPhaseLabel(phase: StartPhase) {
    when (phase) {
        StartPhase.Saving -> LoadingLabel(stringResource(R.string.saving_lead))
        StartPhase.Accepted, StartPhase.Dispatching -> LoadingLabel(stringResource(R.string.starting_lead))
        StartPhase.NotConfirmed -> Text(stringResource(R.string.not_confirmed))
        StartPhase.Refused -> Text(stringResource(R.string.start_refused))
        StartPhase.Ready -> Text(stringResource(R.string.start_ready))
        is StartPhase.Failed -> Text(stringResource(R.string.start_failed))
        is StartPhase.Uncertain -> Text(stringResource(R.string.start_uncertain))
    }
}

@Composable
internal fun OpeningStatus(
    opening: StartView,
    identity: ULong,
    restore: () -> Unit,
    select: (AgentKey) -> Unit,
    dispatch: (Event) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
        StartStatus(opening, select, dispatch)
        if (opening.canRestore) {
            TextButton(
                onClick = {
                    dispatch(Event.Lead(LeadEvent.RestoreDraft(identity, opening.handle)))
                    restore()
                },
            ) { Text(stringResource(R.string.restore_lead_draft)) }
        }
    }
}

@Composable
internal fun StartStatus(
    opening: StartView,
    select: (AgentKey) -> Unit,
    dispatch: (Event) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
        Text(opening.title, style = MaterialTheme.typography.titleMedium)
        when (opening.phase) {
            StartPhase.Saving, StartPhase.Accepted, StartPhase.Dispatching -> LoadingLabel(opening.status)
            else -> Text(opening.status)
        }
        opening.launchPhase?.let { Text(it) }
        val phaseError =
            when (val phase = opening.phase) {
                is StartPhase.Failed -> phase.value
                is StartPhase.Uncertain -> phase.value
                else -> null
            }
        if (phaseError != null) {
            RequestErrorNotice(phaseError, dispatch)
        } else {
            when (val failure = opening.failure) {
                is StartFailure.Common -> RequestErrorNotice(failure.value, dispatch)
                is StartFailure.KeyConflict -> InlineErrorNotice(failure.value, dispatch)
                is StartFailure.NotAccepted -> InlineErrorNotice(failure.value, dispatch)
                null -> Unit
            }
        }
        opening.bound?.let { target ->
            TextButton(onClick = { select(target) }) { Text(stringResource(R.string.open_thread)) }
        }
    }
}
