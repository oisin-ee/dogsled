package ee.dogsled.android.inbox

import android.graphics.BitmapFactory
import android.util.Base64
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.res.stringResource
import app.AttachmentKey
import app.AttachmentState
import app.AttachmentView
import app.Event
import app.ImageSource
import app.InboxEvent
import app.MediaView
import app.QuestionKey
import ee.dogsled.android.R
import ee.dogsled.android.RequestErrorNotice
import ee.dogsled.android.designsystem.components.LoadingContent
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
internal fun FieldMedia(
    media: MediaView,
    question: QuestionKey,
    attachments: List<AttachmentView>,
    dispatch: (Event) -> Unit,
) = FieldMedia(media) { image, alt ->
    val key = AttachmentKey(question, image.name)
    if (image.host == question.host) {
        LaunchedEffect(key) { dispatch(Event.Inbox(InboxEvent.ShowAttachment(key))) }
        AttachmentPreview(attachments.find { it.key == key }?.state, alt, dispatch)
    }
}

@Composable
internal fun FieldMedia(
    media: MediaView,
    hostImage: @Composable (ImageSource.HostAttachment, String) -> Unit,
) {
    val caption =
        when (media) {
            is MediaView.Image -> {
                val alt = media.alt ?: stringResource(R.string.image)
                when (val image = media.source) {
                    is ImageSource.HostAttachment -> {
                        hostImage(image, alt)
                    }

                    is ImageSource.Inline -> {
                        ImagePreview(image, alt) {
                            val encoded = image.value.substringAfter(";base64,", "")
                            try {
                                Base64.decode(encoded, Base64.DEFAULT)
                            } catch (_: IllegalArgumentException) {
                                null
                            }
                        }
                    }

                    // The paired HTTP transport is only for the approved host. Never send a bearer to this URL.
                    is ImageSource.Remote -> {
                        Text("$alt\n${image.value}")
                    }
                }
                media.caption
            }

            is MediaView.Table -> {
                Text(media.headers.joinToString(" · "))
                media.rows.forEach { Text(it.joinToString(" · ")) }
                media.caption
            }

            is MediaView.Chart -> {
                Text(media.source)
                media.caption
            }

            is MediaView.Mermaid -> {
                Text(media.source)
                media.caption
            }

            is MediaView.Html -> {
                Text(media.html)
                media.caption
            }

            is MediaView.Unsupported -> {
                media.value
            }
        }
    caption?.let { Text(it) }
}

@Composable
internal fun AttachmentPreview(
    state: AttachmentState?,
    alt: String,
    dispatch: (Event) -> Unit,
) {
    when (state) {
        null, AttachmentState.Loading -> {
            LoadingContent(stringResource(R.string.loading))
        }

        is AttachmentState.Failed -> {
            RequestErrorNotice(state.value, dispatch)
        }

        is AttachmentState.Ready -> {
            ImagePreview(state.bytes, alt) {
                val bytes = state.bytes.value
                ByteArray(bytes.size) { bytes[it].toByte() }
            }
        }
    }
}

@Composable
private fun ImagePreview(
    identity: Any,
    alt: String,
    read: () -> ByteArray?,
) {
    key(identity) {
        val preview by produceState<ImageBitmap?>(null) {
            value = withContext(Dispatchers.Default) { read()?.let(::decodePreview) }
        }
        val bitmap = preview
        if (bitmap != null) Image(bitmap, alt, modifier = Modifier.fillMaxWidth()) else Text(alt)
    }
}

private fun decodePreview(bytes: ByteArray): ImageBitmap? {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
    options.inSampleSize = 1
    while (maxOf(options.outWidth, options.outHeight) / options.inSampleSize > 2048) options.inSampleSize *= 2
    options.inJustDecodeBounds = false
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)?.asImageBitmap()
}
