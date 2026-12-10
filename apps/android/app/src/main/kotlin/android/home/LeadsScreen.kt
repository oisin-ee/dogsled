package ee.dogsled.android.home

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ListItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.Event
import app.Freshness
import app.HomeView
import app.LiveView
import ee.dogsled.android.LiveFailure
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.EmptyContent
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.failures

@Composable
internal fun LeadsScreen(
    home: HomeView,
    live: LiveView,
    dispatch: (Event) -> Unit,
) {
    HomeObservation(listVisible = true, detailHost = null, showsAge = false, dispatch = dispatch)
    val list = home.list
    val repos = list?.repos.orEmpty().filter { it.rows.isNotEmpty() }
    val failures = live.failures(live.portal, live.board, live.agents)
    val empty = list?.leadCount == 0u && live.board == Freshness.Current && live.agents == Freshness.Current
    LazyColumn(
        contentPadding = PaddingValues(BrandTheme.screenGutter),
        verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
    ) {
        items(failures) { LiveFailure(it, repos.isNotEmpty(), dispatch) }
        if (repos.isEmpty() && failures.isEmpty()) {
            item {
                if (empty) {
                    EmptyContent(stringResource(R.string.no_leads))
                } else {
                    LoadingContent(stringResource(R.string.loading))
                }
            }
        }
        for (repo in repos) {
            item { SectionHeading(repo.label) }
            items(repo.rows) { row ->
                ListItem(
                    headlineContent = { Text(row.title) },
                    supportingContent = { Text(row.secondary) },
                    modifier = Modifier.clickable(enabled = !row.stale) { dispatch(Event.Select(row.key)) },
                )
            }
        }
    }
}
