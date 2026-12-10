package ee.dogsled.android.message

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AssistChip
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import app.Event
import app.LeadEvent
import app.PickerWindow
import app.Selection
import app.SessionSettings
import app.SettingsState
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.lead.LeadFailure
import ee.dogsled.android.lead.LeadPicker
import ee.dogsled.android.lead.MODEL_PAGE_SIZE
import ee.dogsled.android.lead.PickerChoice
import ee.dogsled.android.lead.modelChoices

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SessionSettingChips(
    settings: SessionSettings,
    identity: ULong,
    dispatch: (Event) -> Unit,
) {
    key(settings.target, settings.generation) {
        var open by remember { mutableStateOf<LeadPicker?>(null) }
        var query by remember { mutableStateOf("") }
        val picker = settings.picker
        val editable = !settings.readOnly && settings.state == SettingsState.IDLE

        fun browse(window: PickerWindow?) {
            dispatch(Event.Lead(LeadEvent.BrowseSettings(settings.target, settings.generation, window)))
        }

        fun dismiss() {
            if (open == LeadPicker.MODEL) browse(null)
            open = null
        }

        fun apply(change: Selection) {
            dismiss()
            dispatch(Event.Lead(LeadEvent.Settings(identity, settings.target, settings.generation, change)))
        }

        val model = picker?.label ?: settings.recordedModel
        if (model != null) {
            AssistChip(
                label = { Text(model) },
                leadingIcon = { Icon(painterResource(LeadPicker.MODEL.icon), stringResource(LeadPicker.MODEL.label)) },
                enabled = editable && picker?.hasOptions == true,
                onClick = {
                    query = ""
                    open = LeadPicker.MODEL
                    browse(PickerWindow(query, 0u, MODEL_PAGE_SIZE))
                },
            )
        }
        val effort = picker?.effort ?: settings.recordedEffort
        if (effort != null) {
            AssistChip(
                label = { Text(effort) },
                leadingIcon = { Icon(painterResource(LeadPicker.EFFORT.icon), stringResource(LeadPicker.EFFORT.label)) },
                enabled = editable && !picker?.levels.isNullOrEmpty(),
                onClick = { open = LeadPicker.EFFORT },
            )
        }
        val active = open
        if (active != null && picker != null) {
            ModalBottomSheet(onDismissRequest = ::dismiss) {
                LazyColumn(
                    contentPadding = PaddingValues(BrandTheme.screenGutter),
                    verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap),
                ) {
                    item { SectionHeading(stringResource(active.label)) }
                    if (active == LeadPicker.MODEL) {
                        modelChoices(
                            page = picker,
                            query = query,
                            browse = { value, offset ->
                                query = value
                                browse(PickerWindow(value, offset, MODEL_PAGE_SIZE))
                            },
                            choose = ::apply,
                        )
                    } else {
                        items(picker.levels) { level ->
                            PickerChoice(level, picker.effort == level) { apply(Selection.Effort(level)) }
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun SessionSettingsStatus(
    settings: SessionSettings,
    dispatch: (Event) -> Unit,
) {
    Column(Modifier.padding(horizontal = BrandTheme.compactGap)) {
        when (settings.state) {
            SettingsState.IDLE -> Unit
            SettingsState.READING -> LoadingLabel(stringResource(R.string.loading_models))
            SettingsState.APPLYING -> LoadingLabel(stringResource(R.string.applying_session_settings))
        }
        settings.readOnlyReason?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
        settings.error?.let { LeadFailure(it, dispatch) }
    }
}
