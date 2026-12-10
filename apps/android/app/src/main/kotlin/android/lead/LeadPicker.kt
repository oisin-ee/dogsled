package ee.dogsled.android.lead

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import app.DraftIntent
import app.LeadComposer
import app.Picker
import app.PickerWindow
import app.Selection
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.screenGutter

internal const val MODEL_PAGE_SIZE = 30u

internal enum class LeadPicker(
    val label: Int,
    val icon: Int,
) {
    REPOSITORY(R.string.lead_repository_picker, R.drawable.symbol_folder),
    MODEL(R.string.lead_model, R.drawable.symbol_model),
    EFFORT(R.string.lead_effort, R.drawable.symbol_effort),
    LOCATION(R.string.lead_location, R.drawable.symbol_fleet),
}

@Composable
internal fun LeadPickerRow(
    picker: LeadPicker,
    composer: LeadComposer,
    open: () -> Unit,
) {
    val summary =
        when (picker) {
            LeadPicker.REPOSITORY -> composer.repository ?: stringResource(R.string.none_selected)
            LeadPicker.MODEL -> composer.picker.label
            LeadPicker.EFFORT -> composer.picker.effort ?: stringResource(R.string.picker_default)
            LeadPicker.LOCATION -> composer.location ?: autoLocation(composer.likelyHost)
        }
    val enabled =
        when (picker) {
            LeadPicker.EFFORT -> composer.picker.levels.isNotEmpty()
            LeadPicker.MODEL -> composer.picker.hasOptions || composer.picker.model != null
            else -> true
        }
    ListItem(
        headlineContent = { Text(stringResource(picker.label)) },
        supportingContent = { Text(summary) },
        leadingContent = { Icon(painterResource(picker.icon), contentDescription = null) },
        trailingContent = { Icon(painterResource(R.drawable.symbol_chevron), contentDescription = null) },
        modifier = Modifier.clickable(enabled = enabled, onClick = open),
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun LeadPickerSheet(
    picker: LeadPicker,
    composer: LeadComposer,
    act: (DraftIntent) -> Unit,
    close: () -> Unit,
) {
    var modelQuery by remember { mutableStateOf("") }

    fun dismiss() {
        when (picker) {
            LeadPicker.REPOSITORY -> act(DraftIntent.BrowseRepositories(null))
            LeadPicker.MODEL -> act(DraftIntent.BrowseModels(null))
            LeadPicker.EFFORT, LeadPicker.LOCATION -> Unit
        }
        close()
    }

    fun choose(intent: DraftIntent) {
        act(intent)
        close()
    }

    fun browse(
        query: String,
        offset: UInt,
    ) {
        act(DraftIntent.BrowseModels(PickerWindow(query, offset, MODEL_PAGE_SIZE)))
    }

    ModalBottomSheet(onDismissRequest = ::dismiss) {
        LazyColumn(
            contentPadding = PaddingValues(BrandTheme.screenGutter),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
        ) {
            item { SectionHeading(stringResource(picker.label)) }
            when (picker) {
                LeadPicker.REPOSITORY -> {
                    item {
                        OutlinedTextField(
                            value = composer.repositoryQuery.orEmpty(),
                            onValueChange = { act(DraftIntent.BrowseRepositories(it)) },
                            label = { Text(stringResource(R.string.filter_repositories)) },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    if (composer.repositories.isEmpty()) item { Text(stringResource(R.string.no_matching_repositories)) }
                    items(composer.repositories, key = { it.slug }) { repo ->
                        PickerChoice(repo.slug, composer.repository == repo.slug, detail = repo.description) {
                            choose(DraftIntent.Repository(repo.slug))
                        }
                    }
                }

                LeadPicker.MODEL -> {
                    modelChoices(
                        page = composer.picker,
                        query = modelQuery,
                        browse = { query, offset ->
                            modelQuery = query
                            browse(query, offset)
                        },
                        choose = { choose(DraftIntent.Select(it)) },
                        default = { choose(DraftIntent.DefaultModel) },
                    )
                }

                LeadPicker.EFFORT -> {
                    items(composer.picker.levels) { level ->
                        PickerChoice(level, composer.picker.effort == level) { choose(DraftIntent.Select(Selection.Effort(level))) }
                    }
                }

                LeadPicker.LOCATION -> {
                    item {
                        PickerChoice(autoLocation(composer.likelyHost), composer.location == null) { choose(DraftIntent.Location(null)) }
                    }
                    items(composer.locations, key = { it.label }) { location ->
                        val detail = if (location.reachable) location.load else stringResource(R.string.location_offline)
                        PickerChoice(location.label, composer.location == location.label, location.reachable, detail) {
                            choose(DraftIntent.Location(location.label))
                        }
                    }
                }
            }
        }
    }
}

internal fun LazyListScope.modelChoices(
    page: Picker,
    query: String,
    browse: (String, UInt) -> Unit,
    choose: (Selection.Model) -> Unit,
    default: (() -> Unit)? = null,
) {
    item {
        OutlinedTextField(
            value = query,
            onValueChange = { browse(it, 0u) },
            label = { Text(stringResource(R.string.filter_models)) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
    }
    if (default != null) {
        item { PickerChoice(stringResource(R.string.picker_default), page.model == null, choose = default) }
    }
    if (page.offset > 0u) {
        item {
            TextButton(onClick = { browse(query, page.offset - minOf(page.offset, MODEL_PAGE_SIZE)) }) {
                Text(stringResource(R.string.previous_models))
            }
        }
    }
    items(page.choices) { choice ->
        PickerChoice(choice.name, choice.selected, detail = choice.model.provider) {
            choose(Selection.Model(choice.model))
        }
    }
    if (page.offset + page.choices.size.toUInt() < page.total) {
        item {
            TextButton(onClick = { browse(query, page.offset + MODEL_PAGE_SIZE) }) {
                Text(stringResource(R.string.more_models))
            }
        }
    }
}

@Composable
internal fun PickerChoice(
    label: String,
    selected: Boolean,
    enabled: Boolean = true,
    detail: String? = null,
    choose: () -> Unit,
) {
    ListItem(
        headlineContent = { Text(label) },
        supportingContent = if (detail == null) null else ({ Text(detail) }),
        leadingContent = { RadioButton(selected = selected, onClick = null, enabled = enabled) },
        modifier = Modifier.selectable(selected = selected, enabled = enabled, role = Role.RadioButton, onClick = choose),
    )
}

@Composable
private fun autoLocation(host: String?): String =
    if (host == null) stringResource(R.string.automatic_location) else stringResource(R.string.automatic_location_host, host)
