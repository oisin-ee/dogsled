package ee.dogsled.android.shell

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LargeTopAppBar
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffold
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScope
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteType
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.window.core.layout.WindowSizeClass
import ee.dogsled.android.R

/**
 * The screen frame: a top bar with Back and the caller's actions, and the
 * navigation destinations as a bar on compact widths and a rail from the
 * expanded width. The caller supplies the displayed destinations and their
 * actions. Without destinations there is no bar or
 * rail. The top bar and the navigation own the system insets, and the content
 * consumes the padding it receives exactly once.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BrandScaffold(
    title: String,
    modifier: Modifier = Modifier,
    onBack: (() -> Unit)? = null,
    largeTitle: Boolean = false,
    actions: @Composable RowScope.() -> Unit = {},
    destinations: (NavigationSuiteScope.() -> Unit)? = null,
    subtitle: String? = null,
    closeInsteadOfBack: Boolean = false,
    snackbar: SnackbarHostState? = null,
    content: @Composable (Modifier) -> Unit,
) {
    BackHandler(enabled = onBack != null) { onBack?.invoke() }
    BoxWithConstraints(modifier.fillMaxSize()) {
        val layout =
            when {
                destinations == null -> NavigationSuiteType.None
                maxWidth >= WindowSizeClass.WIDTH_DP_EXPANDED_LOWER_BOUND.dp -> NavigationSuiteType.NavigationRail
                else -> NavigationSuiteType.NavigationBar
            }
        NavigationSuiteScaffold(
            navigationSuiteItems = { destinations?.invoke(this) },
            layoutType = layout,
        ) {
            Scaffold(
                containerColor = MaterialTheme.colorScheme.background,
                snackbarHost = { snackbar?.let { SnackbarHost(it) } },
                topBar = {
                    val colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background)
                    if (largeTitle) {
                        LargeTopAppBar(title = { Text(title) }, actions = actions, colors = colors)
                    } else {
                        TopAppBar(
                            title = {
                                Column {
                                    Text(title)
                                    subtitle?.let {
                                        Text(
                                            it,
                                            style = MaterialTheme.typography.bodyMedium,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        )
                                    }
                                }
                            },
                            navigationIcon = {
                                if (onBack != null) {
                                    if (closeInsteadOfBack) {
                                        TextButton(onClick = onBack) { Text(stringResource(R.string.close)) }
                                    } else {
                                        IconButton(onClick = onBack) {
                                            Icon(painterResource(R.drawable.symbol_back), stringResource(R.string.back))
                                        }
                                    }
                                }
                            },
                            actions = actions,
                            colors = colors,
                        )
                    }
                },
            ) { padding ->
                content(
                    Modifier
                        .fillMaxSize()
                        .padding(padding)
                        .consumeWindowInsets(padding)
                        .imePadding(),
                )
            }
        }
    }
}
