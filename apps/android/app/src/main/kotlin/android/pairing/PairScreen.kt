package ee.dogsled.android.pairing

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import app.ViewError
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.screenGutter
import ee.dogsled.android.designsystem.theme.sectionGap

@Composable
internal fun PairScreen(
    modifier: Modifier,
    refusal: ViewError?,
    pair: (String) -> Boolean,
) {
    val context = LocalContext.current
    var scanning by rememberSaveable { mutableStateOf(false) }
    var message by rememberSaveable { mutableIntStateOf(0) }
    val permission =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            scanning = granted
            if (!granted) message = R.string.camera_permission
        }
    if (scanning) {
        BackHandler { scanning = false }
        Column(modifier.padding(BrandTheme.screenGutter), verticalArrangement = Arrangement.spacedBy(BrandTheme.sectionGap)) {
            SectionHeading(stringResource(R.string.scan_instruction))
            PairScanner(
                modifier = Modifier.fillMaxWidth().weight(1f),
                onCode = {
                    scanning = false
                    if (!pair(it)) message = R.string.invalid_pair
                },
                onFailure = {
                    scanning = false
                    message = R.string.camera_unavailable
                },
            )
            TextButton(onClick = { scanning = false }) { Text(stringResource(R.string.cancel)) }
        }
    } else {
        Column(
            modifier.verticalScroll(rememberScrollState()).padding(BrandTheme.screenGutter),
            verticalArrangement = Arrangement.spacedBy(BrandTheme.sectionGap),
        ) {
            Image(
                painter = painterResource(R.drawable.brand_duo_rounded_square),
                contentDescription = stringResource(R.string.app_name),
                modifier = Modifier.size(64.dp),
            )
            SectionHeading(refusal?.title ?: stringResource(R.string.pair_device))
            Text(refusal?.description ?: stringResource(R.string.pair_instruction))
            if (message != 0) Text(stringResource(message))
            Button(onClick = {
                message = 0
                if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
                    scanning = true
                } else {
                    permission.launch(Manifest.permission.CAMERA)
                }
            }) { Text(stringResource(R.string.scan)) }
        }
    }
}
