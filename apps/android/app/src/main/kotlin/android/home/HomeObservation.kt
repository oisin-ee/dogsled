package ee.dogsled.android.home

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.Event
import app.HomeEvent
import kotlinx.coroutines.delay

@Composable
internal fun HomeObservation(
    listVisible: Boolean,
    detailHost: String?,
    showsAge: Boolean,
    dispatch: (Event) -> Unit,
) {
    LifecycleStartEffect(listVisible, detailHost) {
        dispatch(Event.Home(HomeEvent.Observe(listVisible, detailHost)))
        onStopOrDispose { dispatch(Event.Home(HomeEvent.Observe(false, null))) }
    }
    if (showsAge) {
        val owner = LocalLifecycleOwner.current
        LaunchedEffect(owner) {
            owner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
                while (true) {
                    dispatch(Event.Home(HomeEvent.Clock(System.currentTimeMillis().toULong())))
                    delay(1_000)
                }
            }
        }
    }
}
