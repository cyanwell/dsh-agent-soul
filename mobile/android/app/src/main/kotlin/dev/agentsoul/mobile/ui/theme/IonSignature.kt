package dev.agentsoul.mobile.ui.theme

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.BiasAlignment
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import dev.agentsoul.mobile.R
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.unit.dp

/** Same one-shot crescent and inclined orbit as the native welcome page.
 * This is decoration only. It neither receives touches nor starts an idle ticker. */
@Composable
fun IonOrbit(modifier: Modifier = Modifier) {
    val p = Soul.palette
    val full = Soul.motion == MotionMode.Full
    val progress = remember { Animatable(if (full) 0f else 1f) }
    LaunchedEffect(full) {
        if (full) progress.animateTo(1f, tween(720))
        else progress.snapTo(1f)
    }
    Canvas(modifier) {
        val r = minOf(size.width / 5.12f, size.height / 3.60f)
        if (r < 1f) return@Canvas
        drawCircle(
            Brush.radialGradient(listOf(p.accentSecondary.copy(alpha = .55f), Color.Transparent), center, r * 1.86f),
            r * 1.86f,
        )
        val orbit = Rect(center.x - r * 2.35f, center.y - r * .48f, center.x + r * 2.35f, center.y + r * .48f)
        val stroke = Stroke(width = .9.dp.toPx())
        rotate(-24f) {
            drawArc(p.accentSecondary.copy(alpha = .48f), 180f, 180f, false, orbit.topLeft, orbit.size, style = stroke)
            drawCircle(p.surface1, r)
            val rim = Path().apply {
                moveTo(center.x, center.y - r)
                cubicTo(center.x-r*1.333f, center.y-r, center.x-r*1.333f, center.y+r, center.x, center.y+r)
                cubicTo(center.x-r*.71f, center.y+r*.95f, center.x-r*.71f, center.y-r*.95f, center.x, center.y-r)
                close()
            }
            drawPath(rim, Brush.verticalGradient(
                listOf(p.accentSecondary, p.textPrimary, p.accentHighlight), center.y-r, center.y+r,
            ))
            drawArc(p.accentHighlight.copy(alpha = .69f), 0f, 180f, false, orbit.topLeft, orbit.size, style = stroke)
            val t = 2.72f - (if (full) progress.value else 1f) * 2.37f
            val star = center + Offset(2.35f * r * kotlin.math.cos(t), .48f * r * kotlin.math.sin(t))
            drawCircle(p.accentPrimary.copy(alpha = .24f), r*.27f, star)
            drawCircle(p.accentHighlight, r*.105f, star)
        }
        val star = center + Offset(r*.1f, -r*.3f)
        val dx = Offset(r*.18f, 0f)
        val dy = Offset(0f, r*.26f)
        drawLine(p.textPrimary, star - dx, star + dx, .95.dp.toPx(), StrokeCap.Round)
        drawLine(p.textPrimary, star - dy, star + dy, .95.dp.toPx(), StrokeCap.Round)
        drawCircle(p.accentWarm, r*.065f, center + Offset(1.33f*r,.48f*r))
        drawCircle(p.accentHighlight, r*.065f, center - Offset(1.52f*r,.41f*r))
    }
}

// D4 F4 A4 C5 E5 D5, 144 bpm. Vertical coordinates encode semitones,
// horizontal coordinates encode the onset time within the phrase.
private val notes = floatArrayOf(0f, 3f, 7f, 10f, 14f, 12f)
private val beats = floatArrayOf(0f, .75f, 1.5f, 2f, 3.25f, 4f)

@Composable
fun IonSignature(modifier: Modifier = Modifier) {
    val palette = Soul.palette
    val mode = Soul.motion
    val animate = mode == MotionMode.Full
    val progress = remember { Animatable(if (animate) 0f else 1f) }
    LaunchedEffect(animate) {
        if (!animate) progress.snapTo(1f)
        else progress.animateTo(1f, tween(1880, easing = LinearEasing))
    }
    Canvas(modifier) {
        val pad = minOf(7.dp.toPx(), size.minDimension * .26f)
        val t = if (animate) progress.value * 1880f else 1880f
        var previous: Offset? = null
        for (i in beats.indices) {
            val point = Offset(
                pad + (size.width - 2f * pad) * beats[i] / 4f,
                size.height - pad - (size.height - 2f * pad) * notes[i] / 14f,
            )
            val phase = ((t - beats[i] * (60000f / 144f)) / 210f).coerceIn(0f, 1f)
            val ink = if (i == 5) palette.accentWarm else palette.accentPrimary
            previous?.let {
                drawLine(ink.copy(alpha = .2f + .5f * phase), it, point, 1.dp.toPx(), cap = StrokeCap.Round)
            }
            val ripple = 4f * phase * (1f - phase)
            if (ripple > 0f) drawCircle(ink.copy(alpha = .24f * ripple), pad, point)
            drawCircle(ink.copy(alpha = .36f + .64f * phase), (1.5f + phase).dp.toPx(), point)
            previous = point
        }
    }
}

// The stage always pairs the empty sea artwork with one interactive actor.
// Decode on IO and select the aspect from the actual slot, not the device.
@Composable
fun IonStageSky(modifier: Modifier = Modifier) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val ink = Soul.palette.surface0
    androidx.compose.foundation.layout.BoxWithConstraints(modifier.background(ink)) {
        val wide = maxWidth > maxHeight * 1.15f
        val res = if (wide) R.drawable.ion_stage_wide else R.drawable.ion_stage_portrait
        val width = constraints.maxWidth
        val height = constraints.maxHeight
        val image by produceState<androidx.compose.ui.graphics.ImageBitmap?>(null, res, width, height) {
            value = withContext(Dispatchers.IO) {
                val info = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeResource(context.resources,res,info)
                var scale = 1
                while (info.outWidth/(scale * 2) >= width.coerceAtLeast(180) &&
                    info.outHeight/(scale * 2) >= height.coerceAtLeast(180)) scale *= 2
                BitmapFactory.decodeResource(context.resources, res, BitmapFactory.Options().apply { inSampleSize = scale })?.asImageBitmap()
            }
        }
        image?.let {
            Image(bitmap = it, contentDescription = null, modifier = Modifier.matchParentSize(),
                contentScale = ContentScale.Crop,
                alignment = if (wide) androidx.compose.ui.Alignment.Center else BiasAlignment(-.45f,-.62f))
        }
    }
}
