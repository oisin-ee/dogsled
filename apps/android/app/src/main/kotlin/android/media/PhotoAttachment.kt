package ee.dogsled.android.media

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.IOException

internal data class PhotoAttachment(
    val busy: Boolean,
    val failed: Boolean,
    val pick: () -> Unit,
)

@Composable
internal fun rememberPhotoAttachment(attach: (String, List<UByte>) -> Unit): PhotoAttachment {
    val resolver = LocalContext.current.contentResolver
    val accept by rememberUpdatedState(attach)
    var picking by rememberSaveable { mutableStateOf(false) }
    var selection by rememberSaveable { mutableStateOf<Uri?>(null) }
    var failed by remember { mutableStateOf(false) }
    val launcher =
        rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) {
            picking = false
            selection = it
        }
    LaunchedEffect(selection) {
        val uri = selection ?: return@LaunchedEffect
        try {
            val (type, bytes) =
                withContext(Dispatchers.IO) {
                    val type = resolver.getType(uri).orEmpty()
                    val stream = resolver.openInputStream(uri) ?: throw IOException()
                    type to stream.use { it.readImage() }
                }
            accept(type, bytes)
        } catch (_: IOException) {
            failed = true
        } catch (_: SecurityException) {
            failed = true
        }
        selection = null
    }
    return PhotoAttachment(picking || selection != null, failed) {
        failed = false
        picking = true
        launcher.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
    }
}
