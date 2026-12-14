package dev.agentsoul.mobile.ui.stage.microrig

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PorterDuff
import android.graphics.PorterDuffXfermode
import android.graphics.Rect
import android.graphics.RectF
import android.util.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.coroutines.cancellation.CancellationException
import kotlin.math.roundToInt

/*
 * 鲸歌分层微动（D03）的安卓层：把容器里的图解码成 Bitmap、把贴片叠成「当前合成图」、给舞台交出弹簧挂件。
 * 逐帧逻辑全在 MicroRigMotion（纯 Kotlin，能在 JVM 上测）；这里只做 Bitmap 相关的事。
 *
 * 舞台的用法（主线程）：
 *   val rig = MicroRig.load(context, "stage/abyssal-biolume.microrig") ?: 退回单图立绘
 *   val actor = MicroRigActor(rig)
 *   每帧：actor.step(dt, MicroRigInput(...))
 *         画布先 translate(left, top) + scale(fit)，把清单画布像素（actor.canvasWidth × canvasHeight）放进舞台；
 *         actor.springs 里 behind 的按列表顺序先画：drawBitmapMesh(s.bitmap, 4, 4, s.mesh, 0, null, 0, paint)；
 *         drawBitmapMesh(actor.composite(), 12, 16, actor.masterMesh, 0, null, 0, paint)；
 *         再画 behind == false 的挂件；最后照旧叠底部羽化。
 *   点按：actor.interact(nx, ny)（相对立绘显示区域 0..1）→ 有结果就把 whisper 显示成轻语；
 *   情绪导演的 StageCue.motion：actor.triggerMotion(id)。
 */

/**
 * 解包、解码好的鲸歌分层微动资源（电脑端 `MicroMotionActor::load_from_container` + `from_manifest_and_blobs`，
 * micro_motion.rs 第 1292–1302、1323–1442 行；解码检查见 gl_common.rs 第 343–359 行）。
 *
 * 只读，可以给多个 [MicroRigActor] 共用。坐标一律是清单的画布像素；解码时按 [decodeSample] 缩小只为省内存，
 * 合成时按比例换算。
 */
class MicroRig private constructor(
    /** 补齐后的清单：画布宽高为 0 时取主立绘原尺寸，点击区为空时用默认四区（同电脑端）。 */
    val manifest: MicroRigManifest,
    /** 主立绘（按 [decodeSample] 缩小解码，不可变）。 */
    val master: Bitmap,
    /** 与 [MicroRigMotion.sortedLayers] 同序的贴片图（已把 feather_uv 羽化乘进 alpha）。 */
    internal val layerBitmaps: List<Bitmap>,
    /** 与 [MicroRigMotion.sortedAppendages] 同序的挂件图（已乘 0.02 的边缘羽化）。 */
    internal val springBitmaps: List<Bitmap>,
    /** 解码缩小倍数（1、2、4…），照 SoulStage.loadStageBitmap：高度折半后仍 ≥ 1024 才缩。鲸歌 1200 高，不缩。 */
    val decodeSample: Int,
) {
    /** 清单画布宽高（像素，≥ 1）。 */
    val canvasWidth: Int get() = manifest.canvasWidth.coerceIn(1L, Int.MAX_VALUE.toLong()).toInt()
    val canvasHeight: Int get() = manifest.canvasHeight.coerceIn(1L, Int.MAX_VALUE.toLong()).toInt()

    companion object {
        private const val TAG = "AgentSoul"

        /**
         * 在 IO 线程读 assets 里的 `.microrig` 并解码；任何失败（坏容器、缺图、解码失败、内存不够）都返回 null，不抛。
         * 协程被取消时照常抛 CancellationException。
         */
        suspend fun load(context: Context, asset: String): MicroRig? = withContext(Dispatchers.IO) {
            try {
                val bytes = context.assets.open(asset).use { MicroRigContainer.readBounded(it) }
                decode(bytes, MicroRigContainer.fallbackIdFor(asset))
            } catch (e: CancellationException) {
                throw e
            } catch (t: Throwable) {
                Log.w(TAG, "鲸歌分层微动没加载上（$asset）：${t.javaClass.simpleName} ${t.message ?: ""}")
                null
            }
        }

        /**
         * 同步解包 + 解码（会抛 [MicroRigFormatException] 等异常），不要在主线程调。
         * 顺序同电脑端：解包校验 → Studio 兼容 → 路径再校验 → 引用的图都在 → 解主立绘、补画布尺寸 → 解贴片与挂件。
         * 姿态差分图和过渡帧只查在不在，不解码（手机端不切姿态）。
         */
        fun decode(bytes: ByteArray, fallbackId: String): MicroRig {
            val unpacked = MicroRigContainer.unpack(bytes)
            var manifest = unpacked.manifest.normalizeStudioCompat(fallbackId)
            MicroRigContainer.validateManifestAssetPaths(manifest)
            MicroRigContainer.requireReferencedBlobs(manifest, unpacked.blobs.keys)
            val blobs = unpacked.blobs

            val masterBytes = blobs.getValue(manifest.masterImage)
            val (masterW, masterH) = boundsOf(masterBytes)
            MicroRigContainer.checkImageSize(masterW, masterH)
            val sample = MicroRigContainer.decodeSampleFor(masterH)
            val master = decodeBitmap(masterBytes, sample, mutable = false)
            manifest = manifest.withMasterSize(masterW, masterH)

            // 同一张图、同样的羽化只解一次（电脑端 decode_named_blob 也按图名去重）
            val cache = HashMap<Pair<String, Float>, Bitmap>()
            fun baked(image: String, feather: Float): Bitmap = cache.getOrPut(image to feather) {
                bakeFeather(decodeBitmap(blobs.getValue(image), sample, mutable = true), feather)
            }
            val layerBitmaps = MicroRigMotion.sortedLayers(manifest).map {
                baked(it.image, it.featherUv.coerceIn(0f, MAX_PATCH_FEATHER_UV))
            }
            val springBitmaps = MicroRigMotion.sortedAppendages(manifest).map { baked(it.image, SPRING_FEATHER_UV) }
            return MicroRig(manifest, master, layerBitmaps, springBitmaps, sample)
        }

        private fun boundsOf(bytes: ByteArray): Pair<Int, Int> {
            val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, o)
            return o.outWidth to o.outHeight
        }

        private fun decodeBitmap(bytes: ByteArray, sample: Int, mutable: Boolean): Bitmap {
            val (w, h) = boundsOf(bytes)
            MicroRigContainer.checkImageSize(w, h)
            val o = BitmapFactory.Options().apply {
                inSampleSize = sample
                inMutable = mutable
                inPreferredConfig = Bitmap.Config.ARGB_8888
            }
            return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, o)
                ?: throw MicroRigFormatException("解码舞台图像失败")
        }

        /**
         * 把贴片 UV 边缘羽化（电脑端在片元着色器里逐像素算，第 716–720 行）预先乘进 alpha，
         * 合成时就只用整体不透明度。getPixels / setPixels 用的是非预乘颜色，只改 alpha 字节。
         */
        private fun bakeFeather(bmp: Bitmap, feather: Float): Bitmap {
            if (feather <= 0.0005f) return bmp
            val w = bmp.width
            val h = bmp.height
            val px = IntArray(w * h)
            bmp.getPixels(px, 0, w, 0, 0, w, h)
            var i = 0
            for (y in 0 until h) {
                val v = (y + 0.5f) / h
                for (x in 0 until w) {
                    val m = featherMask((x + 0.5f) / w, v, feather)
                    if (m < 1f) {
                        val c = px[i]
                        val a = ((c ushr 24) * m).roundToInt().coerceIn(0, 255)
                        px[i] = (a shl 24) or (c and 0x00FF_FFFF)
                    }
                    i++
                }
            }
            bmp.setPixels(px, 0, w, 0, 0, w, h)
            return bmp
        }
    }
}

/**
 * 一个弹簧挂件此刻该怎么画（读的是 [MicroRigActor] 的实时状态，每帧 step 后都是新值，不用重新取）。
 * 坐标都是清单画布像素。两种画法：
 * - 照电脑端（推荐）：`drawBitmapMesh(bitmap, SPRING_MESH_COLS, SPRING_MESH_ROWS, mesh, 0, null, 0, paint)`，根部刚性、末端柔软；
 * - 简化：以 (pivotX, pivotY) 为轴旋转 [angleDeg] 度，再整体平移到 (anchorX, anchorY)，把 [bitmap] 画进
 *   [left]..[bottom]（会丢掉末端弯曲）。
 * [behind] 为 true（z_order < 0）的画在立绘之前（身后），其余画在之后（身前）；同一侧按列表顺序画。
 */
class SpringPose internal constructor(
    private val motion: MicroRigMotion,
    private val index: Int,
    /** 挂件图（已乘边缘羽化）。 */
    val bitmap: Bitmap,
) {
    private val spec = motion.appendages[index]

    val id: String get() = spec.id
    val zOrder: Int get() = spec.zOrder
    val behind: Boolean get() = spec.zOrder < 0

    /** 挂件在画布上的原始包围盒。 */
    val left: Float get() = spec.rectPx.x.toFloat()
    val top: Float get() = spec.rectPx.y.toFloat()
    val right: Float get() = (spec.rectPx.x + spec.rectPx.w).toFloat()
    val bottom: Float get() = (spec.rectPx.y + spec.rectPx.h).toFloat()

    /** 原始锚点（未变形）。 */
    val pivotX: Float get() = spec.pivotPx.x
    val pivotY: Float get() = spec.pivotPx.y

    /** 本帧锚点：原锚点 + 主网格在锚点处的位移 × parallax_scale。 */
    val anchorX: Float get() = motion.springAnchorX(index)
    val anchorY: Float get() = motion.springAnchorY(index)

    /** 当前摆角（度）与末端弯曲（像素）。 */
    val angleDeg: Float get() = motion.springAngleDeg(index)
    val bendPx: Float get() = motion.springBendPx(index)

    /** 5 × 5 网格顶点（画布像素），按行排列，配 [SPRING_MESH_COLS] × [SPRING_MESH_ROWS]。只读。 */
    val mesh: FloatArray get() = motion.springMesh(index)
}

/**
 * 鲸歌分层微动的演员（电脑端 MicroMotionActor 的手机版，不含 GPU）。一个舞台一个；不是线程安全的，全部在主线程调。
 *
 * - [step]：推进一帧（见 [MicroRigMotion.step]；动效系数 0 时停在基础姿态）；
 * - [composite]：底图 + 当前贴片（按 z_order、feather_uv 羽化与不透明度）叠成的合成图。只在贴片显隐、透明度
 *   明显变化或虹膜移动时，在变化的小块区域里重画（见 [CompositeTracker]），不会每帧重画整张；
 *   一个贴片都不显示、也还没建过合成图时直接返回底图，省一张图的内存。返回的对象可能换，舞台每帧都要重新取；
 * - [masterMesh]：给 `drawBitmapMesh(composite(), MESH_COLS, MESH_ROWS, masterMesh, …)` 的 13 × 17 顶点；
 * - [springs]：弹簧挂件，舞台自己画（见 [SpringPose]）；
 * - [hitRegions] / [interact]：点击热区与点按；[triggerMotion]：情绪导演下发的动作。
 */
class MicroRigActor(val rig: MicroRig) {
    /** 逐帧纯逻辑（可读眨眼、笑眼等状态，调试用）。 */
    val motion = MicroRigMotion(rig.manifest)

    /** 清单画布宽高（像素）。[masterMesh]、[SpringPose] 的坐标都在这个空间里。 */
    val canvasWidth: Int get() = rig.canvasWidth
    val canvasHeight: Int get() = rig.canvasHeight

    /** 归一化热区 + 动作 id + 轻语原文。 */
    val hitRegions: List<MicroHitRegion> get() = motion.hitRegions

    val springs: List<SpringPose> = motion.appendages.indices.map { SpringPose(motion, it, rig.springBitmaps[it]) }

    /** 主网格 13 × 17 个变形后顶点（画布像素），按行排列。只读。 */
    val masterMesh: FloatArray get() = motion.masterMesh

    // 清单画布像素 → 合成图像素
    private val sx = rig.master.width.toFloat() / rig.canvasWidth
    private val sy = rig.master.height.toFloat() / rig.canvasHeight
    private val layerCount = motion.layers.size
    private val alphas = IntArray(layerCount)
    private val dxs = FloatArray(layerCount)
    private val dys = FloatArray(layerCount)
    private val tracker = CompositeTracker(
        motion.layers.map {
            // 四周各留 1 像素，盖住双线性滤波的外溢
            FloatRect(
                it.rectPx.x * sx - 1f,
                it.rectPx.y * sy - 1f,
                (it.rectPx.x + it.rectPx.w) * sx + 1f,
                (it.rectPx.y + it.rectPx.h) * sy + 1f,
            )
        },
    )
    private var comp: Bitmap? = null
    private var compCanvas: Canvas? = null
    private val clip = Rect()
    private val dst = RectF()
    private val copyPaint = Paint().apply { xfermode = PorterDuffXfermode(PorterDuff.Mode.SRC) }
    private val layerPaint = Paint(Paint.FILTER_BITMAP_FLAG)

    fun step(dt: Float, input: MicroRigInput) = motion.step(dt, input)

    fun interact(nx: Float, ny: Float): MicroHitOutcome? = motion.interact(nx, ny)

    fun triggerMotion(motionId: String): Boolean = motion.triggerMotion(motionId)

    /** 当前合成图。见类说明；只在主线程调。 */
    fun composite(): Bitmap {
        var anyVisible = false
        for (i in 0 until layerCount) {
            val a = (motion.layerOpacity[i] * 255f).roundToInt().coerceIn(0, 255)
            alphas[i] = a
            if (a > 0) anyVisible = true
            dxs[i] = motion.layerOffsetX[i] * sx
            dys[i] = motion.layerOffsetY[i] * sy
        }
        val bmp = comp ?: run {
            if (!anyVisible) return rig.master
            // 内存不够拷不出来就先用底图，下一帧再试
            val copy = rig.master.copy(Bitmap.Config.ARGB_8888, true) ?: return rig.master
            comp = copy
            compCanvas = Canvas(copy)
            tracker.reset()
            copy
        }
        val region = tracker.update(alphas, dxs, dys) ?: return bmp
        clip.set(
            region.left.toInt().coerceIn(0, bmp.width),
            region.top.toInt().coerceIn(0, bmp.height),
            region.right.toInt().coerceIn(0, bmp.width),
            region.bottom.toInt().coerceIn(0, bmp.height),
        )
        if (clip.isEmpty) return bmp
        val canvas = compCanvas ?: return bmp
        canvas.save()
        canvas.clipRect(clip)
        // 先把这块还原成底图（SRC 直接覆盖，连 alpha 一起），再按 z 序叠贴片
        canvas.drawBitmap(rig.master, clip, clip, copyPaint)
        for (i in 0 until layerCount) {
            val a = alphas[i]
            if (a <= 0) continue
            val r = motion.layers[i].rectPx
            dst.set(
                r.x * sx + dxs[i],
                r.y * sy + dys[i],
                (r.x + r.w) * sx + dxs[i],
                (r.y + r.h) * sy + dys[i],
            )
            if (!dst.intersects(clip.left.toFloat(), clip.top.toFloat(), clip.right.toFloat(), clip.bottom.toFloat())) continue
            layerPaint.alpha = a
            canvas.drawBitmap(rig.layerBitmaps[i], null, dst, layerPaint)
        }
        canvas.restore()
        return bmp
    }

    /** 不用了可以调（可选）：回收合成图。之后再调 [composite] 会重新建。不回收 [rig] 的图（可能还有别的演员在用）。 */
    fun release() {
        comp?.recycle()
        comp = null
        compCanvas = null
        tracker.reset()
    }
}
