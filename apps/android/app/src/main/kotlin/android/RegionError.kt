package ee.dogsled.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.ButtonColors
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import app.Event
import app.Freshness
import app.LiveConnection
import app.LiveView
import app.Refresh
import app.RequestError
import app.Submission
import app.ViewError
import ee.dogsled.android.designsystem.components.EmptyContent
import ee.dogsled.android.designsystem.components.InlineFailure
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap

// These connectors are the only parts of the design system that know the core.
// The core supplies the title, the description, and the recovery actions. The
// components in `designsystem/components` only draw them.

/** A failed write, refresh, or validation, beside the content it concerns. */
@Composable
fun InlineErrorNotice(
    error: ViewError,
    dispatch: (Event) -> Unit,
    enabled: Boolean = true,
) {
    InlineFailure(
        title = error.title,
        description = error.description,
        // The actions sit on the error container, so they take its content color.
        actions = {
            RecoveryActions(
                error,
                dispatch,
                enabled,
                ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onErrorContainer),
            )
        },
    )
}

/**
 * A region without data. An absent resource shows the search mark, a denial
 * shows the lock, and any other failure shows the alert.
 */
@Composable
fun RegionFailure(
    error: RequestError,
    dispatch: (Event) -> Unit,
    enabled: Boolean = true,
) {
    val mark =
        when (error) {
            is RequestError.NotFound -> R.drawable.symbol_search
            is RequestError.Denied -> R.drawable.symbol_lock
            is RequestError.SignedOut,
            is RequestError.BadInput,
            is RequestError.RateLimited,
            is RequestError.Unavailable,
            is RequestError.Offline,
            is RequestError.InvalidReply,
            -> R.drawable.symbol_error
        }
    val view = error.view()
    Column(
        modifier = Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
    ) {
        Icon(painter = painterResource(mark), contentDescription = null)
        EmptyContent(
            title = view.title,
            description = view.description,
            action = { RecoveryActions(view, dispatch, enabled) },
        )
    }
}

@Composable
fun RequestErrorNotice(
    error: RequestError,
    dispatch: (Event) -> Unit,
    enabled: Boolean = true,
) {
    InlineErrorNotice(error.view(), dispatch, enabled)
}

@Composable
fun RefreshNotice(
    refresh: Refresh,
    dispatch: (Event) -> Unit,
    enabled: Boolean = true,
) {
    when (refresh) {
        Refresh.Idle -> Unit
        Refresh.Refreshing -> LoadingContent(stringResource(R.string.loading))
        is Refresh.Failed -> RequestErrorNotice(refresh.value, dispatch, enabled)
    }
}

@Composable
fun SubmissionStatus(
    submission: Submission,
    dispatch: (Event) -> Unit,
    enabled: Boolean = true,
) {
    when (submission) {
        Submission.Idle -> Unit
        Submission.Pending -> LoadingContent(stringResource(R.string.loading))
        is Submission.Failed -> RequestErrorNotice(submission.value, dispatch, enabled)
    }
}

@Composable
private fun RecoveryActions(
    error: ViewError,
    dispatch: (Event) -> Unit,
    enabled: Boolean,
    colors: ButtonColors = ButtonDefaults.textButtonColors(),
) {
    error.actions.forEach { action ->
        TextButton(onClick = { dispatch(Event.Recover(action.recovery)) }, enabled = enabled, colors = colors) {
            Text(action.label)
        }
    }
}

/** One connection loss can affect several visible lanes. Announce the same error only once. */
internal fun LiveView.failures(vararg lanes: Freshness): List<RequestError> =
    buildList {
        (connection as? LiveConnection.Ended)?.let { add(it.value) }
        for (lane in lanes) {
            when (lane) {
                is Freshness.Stale -> add(lane.value)
                is Freshness.Unavailable -> add(lane.value)
                Freshness.Waiting, Freshness.Current -> Unit
            }
        }
    }.distinct()

@Composable
internal fun LiveFailure(
    error: RequestError,
    retained: Boolean,
    dispatch: (Event) -> Unit,
) {
    if (retained) RequestErrorNotice(error, dispatch) else RegionFailure(error, dispatch)
}

internal fun RequestError.view(): ViewError =
    when (this) {
        is RequestError.SignedOut -> view
        is RequestError.NotFound -> view
        is RequestError.Denied -> view
        is RequestError.BadInput -> view
        is RequestError.RateLimited -> view
        is RequestError.Unavailable -> view
        is RequestError.Offline -> view
        is RequestError.InvalidReply -> view
    }
