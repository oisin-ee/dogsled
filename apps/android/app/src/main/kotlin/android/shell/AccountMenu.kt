package ee.dogsled.android.shell

import androidx.compose.foundation.layout.Box
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import app.Event
import app.Submission
import ee.dogsled.android.R
import ee.dogsled.android.SubmissionStatus

/**
 * The account action of the top bar. The menu holds Sign out and its status.
 * It stays open while the request runs, so a failure and its recovery actions
 * are visible. A successful sign-out removes the menu with the session.
 */
@Composable
fun AccountMenu(
    signOut: Submission,
    dispatch: (Event) -> Unit,
) {
    var expanded by rememberSaveable { mutableStateOf(false) }
    Box {
        IconButton(onClick = { expanded = true }) {
            Icon(painterResource(R.drawable.symbol_account), stringResource(R.string.account))
        }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            SubmissionStatus(signOut, dispatch)
            DropdownMenuItem(
                text = { Text(stringResource(R.string.sign_out)) },
                enabled = signOut !is Submission.Pending,
                onClick = { dispatch(Event.SignOut) },
            )
        }
    }
}
