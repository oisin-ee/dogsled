package ee.dogsled.android.shell

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBarDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuite
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffold
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffoldLayout
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScope
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteType
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.window.core.layout.WindowSizeClass
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap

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
    subtitleIcon: Int? = null,
    closeInsteadOfBack: Boolean = false,
    snackbar: SnackbarHostState? = null,
    floatingAction: (@Composable () -> Unit)? = null,
    closeLabel: Int = R.string.close,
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
        val contentFrame: @Composable () -> Unit = {
            Scaffold(
                containerColor = MaterialTheme.colorScheme.background,
                snackbarHost = { snackbar?.let { SnackbarHost(it) } },
                floatingActionButton = {
                    if (layout != NavigationSuiteType.NavigationBar) floatingAction?.invoke()
                },
                topBar = {
                    val colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background)
                    if (largeTitle) {
                        // The approved destination header keeps the large title on the row of its
                        // actions.
                        TopAppBar(
                            title = { Text(title, style = MaterialTheme.typography.headlineMedium, maxLines = 1) },
                            actions = actions,
                            colors = colors,
                        )
                    } else if (closeInsteadOfBack && onBack != null) {
                        CenterAlignedTopAppBar(
                            title = { Text(title) },
                            navigationIcon = { TextButton(onClick = onBack) { Text(stringResource(closeLabel)) } },
                            actions = actions,
                            colors = colors,
                        )
                    } else {
                        TopAppBar(
                            title = {
                                // The approved detail header is one title line and one subtitle line.
                                Column {
                                    Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    subtitle?.let {
                                        Row(
                                            horizontalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
                                            verticalAlignment = Alignment.CenterVertically,
                                        ) {
                                            val color = MaterialTheme.colorScheme.onSurfaceVariant
                                            subtitleIcon?.let { icon ->
                                                Icon(painterResource(icon), null, Modifier.size(16.dp), tint = color)
                                            }
                                            Text(
                                                it,
                                                style = MaterialTheme.typography.bodyMedium,
                                                color = color,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                            )
                                        }
                                    }
                                }
                            },
                            navigationIcon = {
                                if (onBack != null) {
                                    IconButton(onClick = onBack) {
                                        Icon(painterResource(R.drawable.symbol_back), stringResource(R.string.back))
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
        if (layout == NavigationSuiteType.NavigationBar && destinations != null && floatingAction != null) {
            NavigationSuiteScaffoldLayout(
                navigationSuiteType = layout,
                navigationSuite = {
                    Row(
                        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.background),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        NavigationSuite(Modifier.weight(1f), layoutType = layout, content = destinations)
                        Column(
                            Modifier
                                .windowInsetsPadding(WindowInsets.navigationBars.only(WindowInsetsSides.Bottom + WindowInsetsSides.End))
                                .padding(horizontal = BrandTheme.compactGap),
                        ) { floatingAction() }
                    }
                },
            ) {
                Box(Modifier.consumeWindowInsets(NavigationBarDefaults.windowInsets.only(WindowInsetsSides.Bottom))) {
                    contentFrame()
                }
            }
        } else {
            NavigationSuiteScaffold(
                navigationSuiteItems = { destinations?.invoke(this) },
                layoutType = layout,
                content = contentFrame,
            )
        }
    }
}
