package ee.dogsled.android.designsystem.components

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.isSpecified
import androidx.core.net.toUri
import com.mikepenz.markdown.m3.Markdown
import com.mikepenz.markdown.m3.markdownColor
import com.mikepenz.markdown.m3.markdownTypography

/**
 * Block Markdown from an agent or a plan, drawn as the web portal draws its Markdown body.
 * Text and code take the surrounding content color, so the owner's bubble stays legible.
 * Agent text is untrusted, so a link opens only on the web or in Mail. A null [linkColor]
 * draws a link as plain text that opens nothing, for a surface whose touch adds a note.
 */
@Composable
fun MarkdownText(
    text: String,
    modifier: Modifier = Modifier,
    style: TextStyle = MaterialTheme.typography.bodyMedium,
    linkColor: Color? = MaterialTheme.colorScheme.primary,
) {
    val content = LocalContentColor.current
    val platformHandler = LocalUriHandler.current
    val links = linkColor != null
    val externalLinks =
        remember(platformHandler, links) {
            object : UriHandler {
                override fun openUri(uri: String) {
                    if (!links) return
                    when (uri.toUri().scheme?.lowercase()) {
                        "http", "https", "mailto" -> platformHandler.openUri(uri)
                    }
                }
            }
        }
    val link = linkColor?.let { SpanStyle(color = it, textDecoration = TextDecoration.Underline) } ?: SpanStyle()
    CompositionLocalProvider(LocalUriHandler provides externalLinks) {
        Markdown(
            content = text,
            modifier = modifier.fillMaxWidth(),
            colors =
                markdownColor(
                    text = content,
                    codeBackground = content.copy(alpha = 0.1f),
                    tableBackground = content.copy(alpha = 0.02f),
                ),
            typography =
                markdownTypography(
                    // The portal's heading sizes. Material display styles are too large here.
                    h1 = style.heading(1.5f),
                    h2 = style.heading(1.25f),
                    h3 = style.heading(1.125f),
                    h4 = style.heading(1f),
                    h5 = style.heading(1f),
                    h6 = style.heading(1f),
                    text = style,
                    paragraph = style,
                    ordered = style,
                    bullet = style,
                    list = style,
                    quote = style.copy(fontStyle = FontStyle.Italic),
                    textLink = TextLinkStyles(style = link),
                ),
            error = { Text(text, modifier = it, style = style) },
        )
    }
}

private fun TextStyle.heading(scale: Float): TextStyle =
    copy(
        fontSize = fontSize * scale,
        lineHeight = if (lineHeight.isSpecified) lineHeight * scale else lineHeight,
        fontWeight = FontWeight.SemiBold,
    )
