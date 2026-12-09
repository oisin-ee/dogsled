package ee.dogsled.android.designsystem.components

import android.provider.Settings
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import ee.dogsled.android.R
import kotlin.math.PI
import kotlin.math.ceil
import kotlin.math.sin

// The Sled Run loader, as the web portal draws it (apps/web/assets/sled.css).
// The sled faces left, so the scenery scrolls to the right under it. Lengths are
// in scene units: the scene is 300 by 168 units.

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

private const val BOB_MILLIS = 700L
private const val GLIDE_MILLIS = 1_400L

/** Milliseconds since the loader appeared. It stays at 0 when animations are off. */
@Composable
private fun rememberClock(): LongState {
    val clock = remember { mutableLongStateOf(0L) }
    val resolver = LocalContext.current.contentResolver
    val still =
        remember(resolver) {
            Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
        }
    if (!still) {
        LaunchedEffect(Unit) {
            val start = withFrameMillis { it }
            while (true) withFrameMillis { clock.longValue = it - start }
        }
    }
    return clock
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

/** Momo and Kaya ride the README sled past the mountains. It is decoration only. */
@Composable
internal fun SledScene(modifier: Modifier = Modifier) {
    val clock = rememberClock()
    val far = MaterialTheme.colorScheme.surfaceVariant
    val near = MaterialTheme.colorScheme.outlineVariant
    val ground = MaterialTheme.colorScheme.outline
    val spray = MaterialTheme.colorScheme.onSurfaceVariant
    Box(
        modifier
            .widthIn(max = SCENE_WIDTH.dp)
            .fillMaxWidth()
            .aspectRatio(SCENE_WIDTH / SCENE_HEIGHT)
            .clearAndSetSemantics {},
    ) {
        Canvas(Modifier.matchParentSize()) {
            val millis = clock.longValue
            val unit = size.width / SCENE_WIDTH
            drawLayer(ridge, millis, unit, far)
            drawLayer(pines, millis, unit, near)
            drawLayer(snow, millis, unit, spray)
            drawLine(ground, Offset(0f, size.height), Offset(size.width, size.height), strokeWidth = 1.dp.toPx())
        }
        Image(
            painterResource(R.drawable.sled_duo),
            contentDescription = null,
            modifier =
                Modifier
                    .align(Alignment.BottomCenter)
                    .fillMaxWidth(220f / SCENE_WIDTH)
                    .graphicsLayer {
                        val lift = sin(2 * PI * (clock.longValue % BOB_MILLIS) / BOB_MILLIS).toFloat().coerceAtLeast(0f)
                        translationY = -3.dp.toPx() * lift
                        rotationZ = -1.5f * lift
                        transformOrigin = TransformOrigin(0.3f, 1f)
                    },
        )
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
        val millis = clock.longValue
        val (glide, alpha) =
            if (millis == 0L) {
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
