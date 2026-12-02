package ee.dogsled.android

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.Event
import app.GreetingRegion
import app.Recovery
import app.Refresh
import app.RequestError
import app.SignInOutcome
import app.Submission
import app.ViewModel
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.designsystem.theme.sectionGap
import ee.dogsled.android.shell.AccountMenu
import ee.dogsled.android.shell.BrandScaffold
import io.github.jan.supabase.auth.handleDeeplinks

class MainActivity : ComponentActivity() {
    private val sample get() = application as SampleApplication

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        sample.supabase.handleDeeplinks(intent)
        setContent {
            val view by sample.core.view.collectAsStateWithLifecycle()
            val failure by sample.core.failure.collectAsStateWithLifecycle()
            val requiresSignIn = view.requiresSignIn()
            LaunchedEffect(requiresSignIn) {
                if (requiresSignIn) sample.core.dispatch(Event.Recover(Recovery.SignIn))
            }
            BrandTheme {
                SampleScreen(
                    view = view,
                    failure = failure,
                    dispatch = sample.core::dispatch,
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        sample.supabase.handleDeeplinks(intent)
    }
}

@Composable
private fun SampleScreen(
    view: ViewModel,
    failure: String?,
    dispatch: (Event) -> Unit,
) {
    BrandScaffold(
        title = stringResource(R.string.app_name),
        actions = {
            if (view.signedIn) AccountMenu(view.signOut, dispatch)
        },
    ) { modifier ->
        Column(
            modifier
                .verticalScroll(rememberScrollState())
                .padding(BrandTheme.screenGutter),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.sectionGap),
        ) {
            SectionHeading(if (view.signedIn) "You are signed in" else "Sign in")
            Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
                SessionContent(view, dispatch) { enabled -> Greeting(view.greeting, dispatch, enabled) }
                failure?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        }
    }
}

@Composable
private fun SessionContent(
    view: ViewModel,
    dispatch: (Event) -> Unit,
    home: @Composable (enabled: Boolean) -> Unit,
) {
    var email by rememberSaveable { mutableStateOf("") }
    if (view.signedIn) {
        val enabled = view.signOut !is Submission.Pending
        when (view.screen) {
            else -> {
                home(enabled)
            }
        }
    } else {
        OutlinedTextField(
            value = email,
            onValueChange = { email = it },
            label = { Text("Email") },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email),
            singleLine = true,
            enabled = view.signIn !is Submission.Pending,
        )
        Button(
            onClick = { dispatch(Event.SignIn(email)) },
            enabled = view.signIn !is Submission.Pending,
        ) { Text("Send sign-in link") }
        SubmissionStatus(view.signIn, dispatch)
        when (val outcome = view.signInOutcome) {
            SignInOutcome.None -> Unit
            is SignInOutcome.Sent -> Text(outcome.value)
        }
    }
}

private fun ViewModel.requiresSignIn(): Boolean {
    val greetingError =
        when (val region = greeting) {
            GreetingRegion.Loading -> null
            is GreetingRegion.Failed -> region.value
            is GreetingRegion.Ready -> region.refresh.failure()
        }
    return listOf(
        greetingError,
        signIn.failure(),
        signOut.failure(),
    ).any { it is RequestError.SignedOut }
}

private fun Refresh.failure(): RequestError? =
    when (this) {
        Refresh.Idle, Refresh.Refreshing -> null
        is Refresh.Failed -> value
    }

private fun Submission.failure(): RequestError? =
    when (this) {
        Submission.Idle, Submission.Pending -> null
        is Submission.Failed -> value
    }

@Composable
private fun Greeting(
    greeting: GreetingRegion,
    dispatch: (Event) -> Unit,
    enabled: Boolean = true,
) {
    when (greeting) {
        GreetingRegion.Loading -> {
            LoadingContent(stringResource(R.string.loading))
        }

        is GreetingRegion.Failed -> {
            RegionFailure(greeting.value, dispatch, enabled)
        }

        is GreetingRegion.Ready -> {
            Text(greeting.data.message)
            RefreshNotice(greeting.refresh, dispatch, enabled)
            Button(
                onClick = { dispatch(Event.RefreshGreeting) },
                enabled = enabled && greeting.refresh !is Refresh.Refreshing,
            ) { Text("Refresh greeting") }
        }
    }
}
