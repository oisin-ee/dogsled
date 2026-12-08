package ee.dogsled.android.shell

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import app.BoardRegion
import app.Event
import app.ViewModel
import ee.dogsled.android.R
import ee.dogsled.android.RefreshNotice
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.home.NeedsYouScreen
import ee.dogsled.android.hosts.HostLoadScreen
import ee.dogsled.android.message.MessageScreen

@Composable
internal fun PortalScreen(
    view: ViewModel,
    dispatch: (Event) -> Unit,
    forget: () -> Unit,
) {
    var hosts by rememberSaveable { mutableStateOf(false) }
    val target = view.selection
    val home = view.home

    fun navigate(toHosts: Boolean) {
        if (target != null) dispatch(Event.Select(null))
        hosts = toHosts
    }
    val title =
        when {
            target != null -> R.string.message_agent
            hosts -> R.string.host_load
            else -> R.string.needs_you
        }
    BrandScaffold(
        title = stringResource(title),
        onBack = if (target != null || hosts) ({ navigate(false) }) else null,
        actions = { TextButton(onClick = forget) { Text(stringResource(R.string.forget)) } },
        destinations = {
            item(
                selected = !hosts,
                onClick = { navigate(false) },
                icon = { Icon(painterResource(android.R.drawable.ic_dialog_email), contentDescription = null) },
                label = { Text(stringResource(R.string.needs_you)) },
            )
            item(
                selected = hosts,
                onClick = { navigate(true) },
                icon = { Icon(painterResource(android.R.drawable.ic_menu_sort_by_size), contentDescription = null) },
                label = { Text(stringResource(R.string.host_load)) },
            )
        },
    ) { modifier ->
        Column(modifier) {
            (view.board as? BoardRegion.Ready)?.let { RefreshNotice(it.refresh, dispatch) }
            when {
                target != null -> MessageScreen(target, view, dispatch)
                home == null -> LoadingContent(stringResource(R.string.loading), Modifier.padding(BrandTheme.screenGutter))
                hosts -> HostLoadScreen(home, view.live, dispatch)
                else -> NeedsYouScreen(home, view.live, dispatch)
            }
        }
    }
}
