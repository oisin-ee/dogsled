package ee.dogsled.android.lead

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.DraftIntent
import app.Event
import app.LeadComposer
import app.LeadEvent
import app.PickerWindow
import app.RepositoryStatus
import app.View
import ee.dogsled.android.R
import ee.dogsled.android.ask.AttachmentPreview
import ee.dogsled.android.designsystem.components.InlineFailure
import ee.dogsled.android.designsystem.components.LoadingContent
import ee.dogsled.android.designsystem.components.LoadingLabel
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.contentGap
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.media.rememberPhotoAttachment
import ee.dogsled.android.shell.BrandScaffold
import java.security.SecureRandom

@OptIn(ExperimentalUnsignedTypes::class)
@Composable
internal fun NewLeadScreen(
    lead: View?,
    close: () -> Unit,
    started: (ULong) -> Unit,
    dispatch: (Event) -> Unit,
) {
    val composer = lead?.composer
    var submitted by rememberSaveable { mutableStateOf(false) }
    var priorStart by rememberSaveable { mutableStateOf<Long?>(null) }
    val handle = composer?.started
    LaunchedEffect(handle) {
        if (submitted && handle != null && handle.toLong() != priorStart) started(handle)
    }
    val photo =
        rememberPhotoAttachment { type, bytes ->
            if (lead != null && composer?.canAttach == true) {
                dispatch(Event.Lead(LeadEvent.Draft(lead.identity, composer.revision, DraftIntent.Attach(type, bytes))))
            }
        }
    Dialog(
        onDismissRequest = close,
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        BrandScaffold(
            title = stringResource(R.string.new_lead),
            onBack = close,
            closeInsteadOfBack = true,
            closeLabel = R.string.cancel,
            actions = {
                Button(
                    enabled = composer?.canSend == true && !photo.busy,
                    onClick = {
                        if (lead != null && composer != null) {
                            priorStart = composer.started?.toLong()
                            submitted = true
                            val nonce = ByteArray(16).also { SecureRandom().nextBytes(it) }.asUByteArray().asList()
                            dispatch(Event.Lead(LeadEvent.Draft(lead.identity, composer.revision, DraftIntent.Start(nonce))))
                        }
                    },
                ) { Text(stringResource(R.string.start_lead)) }
            },
        ) { modifier ->
            if (lead == null || composer == null) {
                LoadingContent(stringResource(R.string.loading), modifier.padding(BrandTheme.screenGutter))
            } else {
                LeadDraft(
                    composer = composer,
                    modifier = modifier,
                    dispatch = dispatch,
                    act = { dispatch(Event.Lead(LeadEvent.Draft(lead.identity, composer.revision, it))) },
                    attachment = {
                        OutlinedButton(
                            enabled = composer.canAttach && !photo.busy,
                            onClick = photo.pick,
                        ) {
                            Icon(painterResource(R.drawable.symbol_attach), contentDescription = null)
                            Text(stringResource(R.string.attach_images), modifier = Modifier.padding(start = BrandTheme.compactGap))
                        }
                        if (photo.failed) InlineFailure(title = stringResource(R.string.image_read_failed))
                    },
                )
            }
        }
    }
}

@Composable
private fun LeadDraft(
    composer: LeadComposer,
    modifier: Modifier,
    dispatch: (Event) -> Unit,
    act: (DraftIntent) -> Unit,
    attachment: @Composable () -> Unit,
) {
    var picker by remember { mutableStateOf<LeadPicker?>(null) }

    fun openPicker(next: LeadPicker) {
        when (next) {
            LeadPicker.REPOSITORY -> act(DraftIntent.BrowseRepositories(""))
            LeadPicker.MODEL -> act(DraftIntent.BrowseModels(PickerWindow("", 0u, MODEL_PAGE_SIZE)))
            LeadPicker.EFFORT, LeadPicker.LOCATION -> Unit
        }
        picker = next
    }

    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(BrandTheme.screenGutter),
        verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap),
    ) {
        item {
            OutlinedTextField(
                value = composer.text,
                onValueChange = { act(DraftIntent.Text(it)) },
                label = { Text(stringResource(R.string.lead_prompt)) },
                minLines = 5,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        items(LeadPicker.entries.size) { index ->
            val next = LeadPicker.entries[index]
            LeadPickerRow(next, composer) { openPicker(next) }
        }
        item { CatalogueStatus(composer, dispatch) }
        item { attachment() }
        if (composer.uploading) item { LoadingLabel(stringResource(R.string.uploading_image)) }
        itemsIndexed(composer.images, key = { _, image -> image.id.toLong() }) { index, image ->
            ListItem(
                headlineContent = { Text(stringResource(R.string.attached_image, index + 1)) },
                supportingContent = {
                    Column {
                        if (composer.previewId == image.id) {
                            AttachmentPreview(composer.preview, stringResource(R.string.image), dispatch)
                            TextButton(onClick = { act(DraftIntent.Preview(null)) }) { Text(stringResource(R.string.close)) }
                        } else {
                            TextButton(onClick = { act(DraftIntent.Preview(image.id)) }) { Text(stringResource(R.string.preview_image)) }
                        }
                        TextButton(enabled = !composer.uploading, onClick = { act(DraftIntent.Remove(image.id)) }) {
                            Text(stringResource(R.string.remove_image, index + 1))
                        }
                    }
                },
            )
        }
        composer.notice?.let { notice -> item { Text(notice) } }
        composer.failure?.let { error -> item { LeadFailure(error, dispatch) } }
    }
    picker?.let { current -> LeadPickerSheet(current, composer, act) { picker = null } }
}

@Composable
private fun CatalogueStatus(
    composer: LeadComposer,
    dispatch: (Event) -> Unit,
) {
    when (composer.repositoryStatus) {
        RepositoryStatus.LOADING -> LoadingLabel(stringResource(R.string.loading_projects))
        RepositoryStatus.CURRENT -> Unit
        RepositoryStatus.EMPTY -> Text(stringResource(R.string.no_repositories))
        RepositoryStatus.REFRESHWARNING -> InlineFailure(title = stringResource(R.string.repository_refresh_warning))
        RepositoryStatus.RETAINED -> InlineFailure(title = stringResource(R.string.last_known_repositories))
        RepositoryStatus.UNAVAILABLE -> InlineFailure(title = stringResource(R.string.repositories_unavailable))
        RepositoryStatus.REMOVED -> InlineFailure(title = stringResource(R.string.repository_removed))
    }
    if (composer.modelsLoading) LoadingLabel(stringResource(R.string.loading_models))
    if (composer.modelWarning) InlineFailure(title = stringResource(R.string.model_refresh_warning))
    composer.modelError?.let { LeadFailure(it, dispatch) }
}
