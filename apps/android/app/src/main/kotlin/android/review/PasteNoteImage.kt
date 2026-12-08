package ee.dogsled.android.review

import android.content.ClipboardManager
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.InlineFailure
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream

private const val MAX_IMAGE_BYTES = 10 * 1024 * 1024

/** Read a copied image without leaving the observed editor. Closing the editor cancels the scoped read. */
@Composable
internal fun PasteNoteImage(
    enabled: Boolean,
    upload: (List<UByte>) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val allowed by rememberUpdatedState(enabled)
    var reading by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<Int?>(null) }
    OutlinedButton(
        enabled = enabled && !reading,
        onClick = {
            error = null
            reading = true
            scope.launch {
                try {
                    val clip = context.getSystemService(ClipboardManager::class.java)?.primaryClip
                    val uri = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri
                    if (uri?.scheme != "content") throw IOException()
                    val bytes =
                        withContext(Dispatchers.IO) {
                            val stream = context.contentResolver.openInputStream(uri) ?: throw IOException()
                            stream.use { it.readImage() }
                        }
                    if (bytes == null) {
                        error = R.string.image_too_large
                    } else if (allowed) {
                        upload(bytes)
                    }
                } catch (_: IOException) {
                    error = R.string.image_read_failed
                } catch (_: SecurityException) {
                    error = R.string.image_read_failed
                } finally {
                    reading = false
                }
            }
        },
    ) { Text(stringResource(R.string.paste_image)) }
    error?.let { InlineFailure(title = stringResource(it)) }
}

@OptIn(ExperimentalUnsignedTypes::class)
private fun InputStream.readImage(): List<UByte>? {
    val result = ByteArrayOutputStream()
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    while (true) {
        val count = read(buffer)
        if (count < 0) break
        if (result.size() + count > MAX_IMAGE_BYTES) return null
        result.write(buffer, 0, count)
    }
    return result.toByteArray().asUByteArray().asList()
}
