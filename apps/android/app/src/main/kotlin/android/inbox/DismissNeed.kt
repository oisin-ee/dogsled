package ee.dogsled.android.inbox

import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import app.DismissControl
import app.Event
import app.InboxEvent
import app.Submission
import ee.dogsled.android.R
import ee.dogsled.android.RequestErrorNotice

@Composable
internal fun DismissNeedButton(
    control: DismissControl,
    dispatch: (Event) -> Unit,
    label: Int = R.string.dismiss_need,
) {
    val actionLabel = if (control.state == Submission.Pending) R.string.dismissing_need else label
    TextButton(enabled = control.allowed, onClick = { dispatch(Event.Inbox(InboxEvent.Dismiss(control.key))) }) {
        Text(stringResource(actionLabel))
    }
}

@Composable
internal fun DismissNeedFailure(
    control: DismissControl?,
    dispatch: (Event) -> Unit,
) {
    when (val state = control?.state) {
        is Submission.Failed -> RequestErrorNotice(state.value, dispatch)
        Submission.Idle, Submission.Pending, null -> Unit
    }
}
