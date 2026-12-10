package ee.dogsled.android.designsystem.components

import android.provider.Settings
import androidx.annotation.DrawableRes
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.LongState
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.imageResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.ceil
import kotlin.math.sin

// The Sled Run loader, as the web portal draws it (apps/web/src/sled.rs and
// apps/web/assets/sled.css). The sled faces left, so the scenery scrolls to the
// right under it. Lengths are in scene units: the scene is 300 by 168 units.
// SledRig.kt holds the rig of Momo and Kaya: momokaya-brand brand/animation/sled-run/derive.py writes it.

/** A sine wave over time: `amplitude * sin(2π seconds / period + phase)`. */
internal class SledWave(
    val amplitude: Float,
    val period: Float,
    val phase: Float,
) {
    fun at(seconds: Float) = amplitude * sin(2 * PI.toFloat() * seconds / period + phase)
}

/** A piece of art and where it sits, in scene units from the duo's top left corner. */
internal class SledArt(
    @param:DrawableRes val image: Int,
    val x: Float,
    val y: Float,
    val width: Float,
    val height: Float,
)

/** A node of the rig. It turns its art and its children around the pivot and lifts them. */
internal class SledNode(
    val parent: Int?,
    val art: SledArt?,
    val pivotX: Float,
    val pivotY: Float,
    val turn: SledWave?,
    val lift: SledWave?,
)

/** The snow that the back of the runners throws up. */
internal class SledSpray(
    val x: Float,
    val y: Float,
    val travelX: Float,
    val travelY: Float,
    val period: Float,
    val radii: List<Float>,
)

private const val SCENE_WIDTH = 300f
private const val SCENE_HEIGHT = 168f

private class Layer(
    val path: Path,
    val tile: Float,
    val height: Float,
    val lift: Float,
    val loopMillis: Long,
)

private fun layer(
    data: String,
    tile: Float,
    height: Float,
    lift: Float,
    loopMillis: Long,
) = Layer(PathParser().parsePathString(data).toPath(), tile, height, lift, loopMillis)

private val ridge =
    layer(
        "M0 72V40L22 26L36 34L66 8L86 28L104 18L132 42L156 22L176 32L204 6L226 28L240 40V72Z",
        tile = 240f,
        height = 72f,
        lift = 0f,
        loopMillis = 16_000,
    )
private val pines =
    layer(
        "M15 3L25 19H21L30 33H18V36H12V33H0L9 19H5Z M66 15L72 25H69L75 33H68V36H64V33H57L63 25H60Z " +
            "M111 9L120 22H116L125 33H114V36H108V33H97L106 22H102Z",
        tile = 144f,
        height = 36f,
        lift = 0f,
        loopMillis = 3_000,
    )
private val snow = layer("M0 0H10V2H0Z M18 0H22V2H18Z", tile = 32f, height = 2f, lift = 3f, loopMillis = 400)

/** The sled glyph, 20 by 10 units, facing left. */
private val glyph =
    PathParser()
        .parsePathString("M19 9H5C2.8 9 1.25 8 1.25 6.6C1.25 5.4 2.3 4.8 3.4 5.3 M4 5.25H18.5M8 5.25V9M14 5.25V9")
        .toPath()

private const val GLIDE_MILLIS = 1_400L

/** Milliseconds since the loader appeared. Nothing moves when animations are off. */
private class Clock(
    val still: Boolean,
    val millis: LongState,
) {
    val seconds get() = millis.longValue / 1_000f
}

@Composable
private fun rememberClock(): Clock {
    val millis = remember { mutableLongStateOf(0L) }
    val resolver = LocalContext.current.contentResolver
    val still =
        remember(resolver) {
            Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
        }
    if (!still) {
        LaunchedEffect(Unit) {
            val start = withFrameMillis { it }
            while (true) withFrameMillis { millis.longValue = it - start }
        }
    }
    return remember(still) { Clock(still, millis) }
}

private fun DrawScope.drawLayer(
    layer: Layer,
    millis: Long,
    unit: Float,
    color: Color,
) {
    val shift = layer.tile * (millis % layer.loopMillis) / layer.loopMillis
    val top = size.height - (layer.height + layer.lift) * unit
    val count = ceil(SCENE_WIDTH / layer.tile).toInt() + 1
    for (index in 0 until count) {
        translate(left = (index * layer.tile - layer.tile + shift) * unit, top = top) {
            scale(unit, pivot = Offset.Zero) { drawPath(layer.path, color) }
        }
    }
}

/** Runs [block] in the space of the node: its ancestors' movement, then its own. */
private fun DrawScope.inNode(
    index: Int,
    seconds: Float?,
    block: DrawScope.() -> Unit,
) {
    val node = SledRig.nodes[index]
    val moved: DrawScope.() -> Unit = {
        translate(top = -(seconds?.let { node.lift?.at(it) } ?: 0f)) {
            rotate(seconds?.let { node.turn?.at(it) } ?: 0f, Offset(node.pivotX, node.pivotY)) { block() }
        }
    }
    val parent = node.parent
    if (parent == null) moved() else inNode(parent, seconds, moved)
}

/** Momo and Kaya on the sled, in scene units. [seconds] is null when nothing moves. */
private fun DrawScope.drawDuo(
    images: List<ImageBitmap?>,
    seconds: Float?,
    puff: Color,
) {
    SledRig.nodes.forEachIndexed { index, node ->
        val art = node.art ?: return@forEachIndexed
        val image = images[index] ?: return@forEachIndexed
        inNode(index, seconds) {
            translate(art.x, art.y) {
                scale(art.width / image.width, art.height / image.height, Offset.Zero) {
                    drawImage(image, dstSize = IntSize(image.width, image.height), filterQuality = FilterQuality.High)
                }
            }
        }
    }
    if (seconds == null) return
    val spray = SledRig.spray
    spray.radii.forEachIndexed { index, radius ->
        val progress = (seconds / spray.period + index.toFloat() / spray.radii.size) % 1f
        val center = Offset(spray.x + spray.travelX * progress, spray.y + spray.travelY * progress)
        drawCircle(puff, radius, center, alpha = 1f - progress)
    }
}

/** Momo and Kaya ride their sled past the mountains. It is decoration only. */
@Composable
internal fun SledScene(modifier: Modifier = Modifier) {
    val clock = rememberClock()
    val far = MaterialTheme.colorScheme.surfaceVariant
    val near = MaterialTheme.colorScheme.outlineVariant
    val ground = MaterialTheme.colorScheme.outline
    val spray = MaterialTheme.colorScheme.onSurfaceVariant
    val images = SledRig.nodes.map { node -> node.art?.let { ImageBitmap.imageResource(it.image) } }
    Canvas(
        modifier
            .widthIn(max = SCENE_WIDTH.dp)
            .fillMaxWidth()
            .aspectRatio(SCENE_WIDTH / SCENE_HEIGHT)
            .clearAndSetSemantics {},
    ) {
        val millis = clock.millis.longValue
        val unit = size.width / SCENE_WIDTH
        drawLayer(ridge, millis, unit, far)
        drawLayer(pines, millis, unit, near)
        drawLayer(snow, millis, unit, spray)
        drawLine(ground, Offset(0f, size.height), Offset(size.width, size.height), strokeWidth = 1.dp.toPx())
        val left = (SCENE_WIDTH - SledRig.WIDTH) / 2
        val top = SCENE_HEIGHT - SledRig.GROUND - SledRig.HEIGHT
        scale(unit, Offset.Zero) {
            translate(left, top) { drawDuo(images, clock.seconds.takeUnless { clock.still }, spray) }
        }
    }
}

/** The small sled that glides left along its track. It is decoration only. */
@Composable
internal fun SledTrack(modifier: Modifier = Modifier) {
    val clock = rememberClock()
    val color = LocalContentColor.current
    val track = MaterialTheme.colorScheme.outlineVariant
    Canvas(modifier.size(34.dp, 12.dp).clearAndSetSemantics {}) {
        val unit = 1.dp.toPx()
        drawLine(track, Offset(0f, size.height), Offset(size.width, size.height), strokeWidth = unit)
        val millis = clock.millis.longValue
        val (glide, alpha) =
            if (clock.still) {
                7f to 1f
            } else {
                val progress = (millis % GLIDE_MILLIS).toFloat() / GLIDE_MILLIS
                val fade = (minOf(progress, 1f - progress) / 0.2f).coerceAtMost(1f)
                14f * (1f - FastOutSlowInEasing.transform(progress)) to fade
            }
        translate(left = glide * unit, top = size.height - 11 * unit) {
            scale(unit, pivot = Offset.Zero) {
                drawPath(
                    glyph,
                    color.copy(alpha = color.alpha * alpha),
                    style = Stroke(width = 1.5f, cap = StrokeCap.Round, join = StrokeJoin.Round),
                )
            }
        }
    }
}
