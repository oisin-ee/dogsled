package ee.dogsled.android.ask

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import app.AskBlock
import app.AskData
import app.AskIntent
import app.AskPassage
import app.AskSettled
import app.AskView
import app.AttachmentState
import app.Event
import ee.dogsled.android.R
import ee.dogsled.android.designsystem.components.SectionHeading
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.designsystem.theme.compactGap
import ee.dogsled.android.designsystem.theme.contentGap

internal fun LazyListScope.askDocument(
    blocks: List<AskBlock>,
    data: AskData,
    view: AskView,
    act: (AskIntent) -> Unit,
    dispatch: (Event) -> Unit,
    standalone: Boolean,
) {
    items(blocks) { block ->
        when (block) {
            is AskBlock.Prose -> {
                key(view.control, block.startLine) {
                    val note: (AskPassage) -> Unit = { act(AskIntent.BeginNote(it.startLine.toUInt(), it.endLine.toUInt())) }
                    Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
                        if (block.passages.any { it.text.isNotBlank() }) {
                            PlanProse(block.passages, data.notes, note.takeIf { view.writable })
                        }
                        // The plan's pictures, under the text they belong to.
                        for (media in block.images) {
                            FieldMedia(media) { image, alt ->
                                if (image.host == view.control.key.host) AskImage(image.name, alt, view, act, dispatch)
                            }
                        }
                    }
                }
            }

            is AskBlock.Question -> {
                key(view.control, block.field.id) {
                    AskQuestion(
                        block,
                        data.total,
                        view,
                        act,
                        dispatch,
                        numbered =
                            !standalone || blocks.size > 1,
                    )
                }
            }
        }
    }
}

@Composable
private fun AskQuestion(
    block: AskBlock.Question,
    total: UInt,
    view: AskView,
    act: (AskIntent) -> Unit,
    dispatch: (Event) -> Unit,
    numbered: Boolean,
) {
    val field = block.field
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(BrandTheme.compactGap)) {
        if (numbered) {
            // The approved question header: the number, with the answered check at its end.
            Row(verticalAlignment = Alignment.CenterVertically) {
                val number = stringResource(R.string.ask_question_number, field.number.toLong(), total.toLong())
                Text(number, modifier = Modifier.weight(1f), style = MaterialTheme.typography.labelLarge)
                if (block.answered) {
                    Icon(painterResource(R.drawable.symbol_done), stringResource(R.string.ask_answered))
                }
            }
        }
        QuestionField(
            field = field,
            title = field.question,
            writable = view.writable,
            choose = { act(AskIntent.Choose(field.id, it)) },
            editText = { act(AskIntent.EditText(field.id, it)) },
            editNote = { label, note -> act(AskIntent.EditOptionNote(field.id, label, note)) },
            mediaContent = { media ->
                FieldMedia(media) { image, alt ->
                    if (image.host == view.control.key.host) AskImage(image.name, alt, view, act, dispatch)
                }
            },
            answerContent = {
                block.imageAnswer?.let { paths ->
                    AskImages(paths, view, act, dispatch) { index -> act(AskIntent.RemoveAnswerImage(field.id, index)) }
                    if (view.writable) PasteNoteImage(true) { act(AskIntent.UploadAnswerImages(field.id, listOf(it))) }
                }
            },
        )
    }
}

internal fun LazyListScope.askSettled(
    settled: List<AskSettled>,
    revision: UInt,
) {
    if (settled.isEmpty()) return
    val previous = (revision.toLong() - 1).coerceAtLeast(0L)
    item { SectionHeading(stringResource(R.string.ask_settled_revision, previous)) }
    items(settled) { question ->
        Column(verticalArrangement = Arrangement.spacedBy(BrandTheme.contentGap)) {
            Text(question.question, style = MaterialTheme.typography.titleMedium)
            Text(question.answer ?: stringResource(R.string.ask_no_answer))
        }
    }
}

@Composable
internal fun AskImages(
    paths: List<String>,
    view: AskView,
    act: (AskIntent) -> Unit,
    dispatch: (Event) -> Unit,
    remove: ((UInt) -> Unit)? = null,
) {
    paths.forEachIndexed { index, path ->
        val name = path.substringAfterLast('/')
        AskImage(name, name, view, act, dispatch)
        if (remove != null && view.writable) {
            TextButton(onClick = { remove(index.toUInt()) }) { Text(stringResource(R.string.remove_image, index + 1)) }
        }
    }
}

@Composable
private fun AskImage(
    name: String,
    alt: String,
    view: AskView,
    act: (AskIntent) -> Unit,
    dispatch: (Event) -> Unit,
) {
    val state = view.images.find { it.name == name }?.state
    if (state == null && name.isNotEmpty()) LaunchedEffect(view.control, name) { act(AskIntent.ShowImage(name)) }
    AttachmentPreview(state, alt, dispatch)
    if (state is AttachmentState.Failed) {
        TextButton(onClick = { act(AskIntent.ShowImage(name)) }) { Text(stringResource(R.string.retry)) }
    }
}
