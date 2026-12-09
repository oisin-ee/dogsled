package ee.dogsled.android

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.BoardRegion
import app.Entrance
import app.Event
import app.RequestError
import ee.dogsled.android.designsystem.components.EmptyContent
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.designsystem.theme.sectionGap
import ee.dogsled.android.pairing.PairScreen
import ee.dogsled.android.shell.BrandScaffold
import ee.dogsled.android.shell.PortalScreen

class MainActivity : ComponentActivity() {
    private val core get() = (application as DogsledApplication).core

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent { BrandTheme { EntranceScreen(core) } }
    }

    override fun onResume() {
        super.onResume()
        core.resume()
    }
}

@Composable
private fun EntranceScreen(core: CoreRuntime) {
    val view by core.view.collectAsStateWithLifecycle()
    val pair by core.pair.collectAsStateWithLifecycle()
    val failed by core.failed.collectAsStateWithLifecycle()
    if (!failed && pair == LocalPair.STORED && view.entrance == Entrance.PORTAL) {
        key(view.identity) { PortalScreen(view, core::dispatch, core::forget) }
        return
    }
    BrandScaffold(
        title = stringResource(R.string.app_name),
        actions = {
            if (!failed && (pair == LocalPair.STORED || pair == LocalPair.STORAGE_FAILURE)) {
                TextButton(onClick = core::forget) { Text(stringResource(R.string.forget)) }
            }
        },
    ) { modifier ->
        if (!failed && (pair == LocalPair.MISSING || (pair == LocalPair.STORED && view.entrance == Entrance.PAIRDEVICE))) {
            val refused = (view.board as? BoardRegion.Failed)?.value as? RequestError.SignedOut
            PairScreen(modifier, refused?.view, core::acceptPair)
        } else {
            Column(
                modifier.verticalScroll(rememberScrollState()).padding(BrandTheme.screenGutter),
                verticalArrangement = Arrangement.spacedBy(BrandTheme.sectionGap),
            ) {
                when {
                    failed -> EmptyContent(stringResource(R.string.bridge_unavailable))
                    pair == LocalPair.CONFIGURATION_FAILURE -> EmptyContent(stringResource(R.string.origin_unavailable))
                    pair == LocalPair.STORAGE_FAILURE ->
                        EmptyContent(stringResource(R.string.storage_unavailable)) {
                            TextButton(onClick = core::restore) { Text(stringResource(R.string.retry)) }
                        }
                    pair == LocalPair.LOADING -> LoadingContent(stringResource(R.string.loading))
                    else ->
                        when (view.entrance) {
                            Entrance.RESTORING, Entrance.CHECKING -> LoadingContent(stringResource(R.string.loading))
                            Entrance.DENIED, Entrance.UNAVAILABLE -> BoardContent(view.board, core::dispatch)
                            Entrance.PORTAL, Entrance.PAIRDEVICE -> Unit // Handled above.
                        }
                }
            }
        }
    }
}

@Composable
private fun BoardContent(
    board: BoardRegion,
    dispatch: (Event) -> Unit,
) {
    when (board) {
        BoardRegion.Loading -> LoadingContent(stringResource(R.string.loading))
        is BoardRegion.Failed -> RegionFailure(board.value, dispatch)
        is BoardRegion.Ready -> RefreshNotice(board.refresh, dispatch)
    }
}
