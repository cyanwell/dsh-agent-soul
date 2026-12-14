package dev.agentsoul.mobile.ui.stage.microrig

import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.math.BigInteger
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.util.zip.CRC32
import kotlin.math.max
import kotlin.math.min

/*
 * 鲸歌分层微动（D03）数据层：`.microrig` 单文件容器的解包、清单解析与路径校验。
 *
 * 照抄电脑端 `native/agent-soul-desktop/src/stage/micro_motion.rs`（v2.6.1，desktop-ref @8dd2015），
 * 打包脚本 `tools/pack-microrig.py` 可对照格式：
 *
 *   头 20 字节（小端）：b"MICRORIG" | 版本 u16 = 1 | 块数 u16 ≤ 1024 | 清单长 u32 ∈ 1..=1 MiB | 清单 CRC32
 *   清单：UTF-8 JSON（MicroRigManifest）
 *   图像块 × 块数：名长 u16 | 名（UTF-8 相对路径）| 数据长 u32 ∈ 1..=64 MiB | 数据 CRC32 | 数据
 *
 * 本文件只用纯 Kotlin + org.json（安卓自带；JVM 单测用 testImplementation 引同名库），不碰 android.*，能在 JVM 上测。
 * 报错文案照电脑端的 Err 字符串。
 */

/** 容器魔数（micro_motion.rs 第 35 行）。 */
const val MICRORIG_MAGIC = "MICRORIG"

/** 容器版本（第 37 行）。 */
const val MICRORIG_CONTAINER_VERSION = 1

/** 图像块数量上限（第 38–39 行，v4 提到 1024）。 */
const val MAX_BLOB_COUNT = 1024

/**
 * 单个图像块的体积上限 64 MiB（第 40–41 行）。整个容器文件也用这个上限：电脑端读文件走
 * `gl_common.rs` 第 665–691 行 `read_file_no_symlink(path, MAX_MICRORIG_FILE_BYTES)`。
 */
const val MAX_MICRORIG_FILE_BYTES: Long = 64L * 1024 * 1024

/** 清单 JSON 体积上限 1 MiB（第 42–43 行）。 */
const val MAX_MANIFEST_JSON_BYTES: Long = 1024L * 1024

/** 单张图像边长上限（`gl_common.rs` 第 353 行 decode_image_to_premultiplied_rgba8）。 */
const val MAX_IMAGE_SIDE = 8192

/** 解码时高度折半后仍不小于它就继续折半（同 SoulStage.loadStageBitmap）。 */
const val MAX_DECODE_HEIGHT = 1024

internal const val CONTAINER_HEADER_BYTES = 20

// 缺省值照电脑端 default_* 函数（第 60–105 行）
internal const val DEFAULT_SCHEMA_VERSION = 1L
internal const val DEFAULT_MASTER_IMAGE = "master.png"
internal const val DEFAULT_BREATH_AMP_Y = 0.0052f
internal const val DEFAULT_BREATH_AMP_X = 0.0065f
internal const val DEFAULT_BREATH_PERIOD_SEC = 3.8f
internal const val DEFAULT_FEATHER_UV = 0.085f
internal const val DEFAULT_SPRING_FREQ_HZ = 1.75f
internal const val DEFAULT_SPRING_DAMPING = 0.38f
internal const val DEFAULT_WIND_AMP_DEG = 6.5f
internal const val DEFAULT_PARALLAX_SCALE = 1.15f
internal const val DEFAULT_CLIP_FPS = 24f

/** 容器或清单不合规（文案照电脑端）。 */
class MicroRigFormatException(message: String) : Exception(message)

/** 二维量：像素坐标、像素位移或方向。 */
data class Vec2(val x: Float, val y: Float)

/** 画布像素矩形 `[x, y, width, height]`。电脑端是 `[u32; 4]`，这里用 Long 存，不截断。 */
data class RectPx(val x: Long, val y: Long, val w: Long, val h: Long) {
    /** 宽或高为 0：电脑端加载时直接跳过这一项（第 1357、1375 行）。 */
    val isEmpty: Boolean get() = w == 0L || h == 0L
}

/**
 * 局部差分贴片的语义角色（第 107–123 行，serde snake_case 共 12 种）。
 * 清单里写了别的值，整份清单解析失败（serde 遇到未知枚举值就报错）。
 */
enum class RoiPatchRole(val wire: String) {
    EyeSclera("eye_sclera"),
    EyeIrisL("eye_iris_l"),
    EyeIrisR("eye_iris_r"),
    EyeHalf("eye_half"),
    EyeClosed("eye_closed"),
    EyeSmile("eye_smile"),
    MouthClosed("mouth_closed"),
    MouthHalf("mouth_half"),
    MouthOpen("mouth_open"),
    MouthSmile("mouth_smile"),
    CheekBlush("cheek_blush"),
    Custom("custom"),
    ;

    /** 同 z_order 时的默认叠放次序（第 321–336 行 role_default_draw_rank）。 */
    val defaultDrawRank: Int
        get() = when (this) {
            EyeSclera -> 10
            EyeIrisL, EyeIrisR -> 20
            CheekBlush -> 25
            EyeHalf -> 30
            EyeClosed -> 40
            EyeSmile -> 50
            MouthClosed, MouthHalf, MouthOpen, MouthSmile -> 60
            Custom -> 70
        }

    companion object {
        fun fromWire(text: String): RoiPatchRole? = entries.firstOrNull { it.wire == text }
    }
}

/**
 * 同坐标锁位的局部羽化差分贴片（第 125–142 行）。
 * - [rectPx]：在原画布像素坐标系里的包围盒；
 * - [featherUv]：贴片 UV 边缘羽化带宽，绘制时夹到 0..0.45；
 * - [gazeShiftPx]：虹膜追视的最大像素位移，只对 EyeIrisL / EyeIrisR 有用，0 表示用缺省 (6, 3.5)。
 * camelCase 别名：rectPx、featherUv、zOrder、gazeShiftPx。
 */
data class RoiPatchSpec(
    val id: String,
    val role: RoiPatchRole,
    val image: String,
    val rectPx: RectPx,
    val featherUv: Float = DEFAULT_FEATHER_UV,
    val zOrder: Int = 0,
    val gazeShiftPx: Vec2 = Vec2(0f, 0f),
)

/**
 * 外延二阶弹簧挂件（第 144–171 行）：飘逸发绺 / 晶蝶发饰 / 鲸尾。
 * - [pivotPx]：根部旋转锚点（原画布像素）；[tipDir]：从锚点指向末端的主轴方向；
 * - [freqHz] / [dampingRatio]：固有频率与阻尼比（< 1 欠阻尼，有回弹）；
 * - [windAmpDeg]：微风最大摆角（度）；[parallaxScale]：锚点跟随主网格位移的放大倍率；
 * - [zOrder] < 0 画在身后（后发、鲸尾），>= 0 画在身前。
 * 电脑端这个结构体**没有** camelCase 别名，这里也只认 snake_case。
 */
data class SpringAppendageSpec(
    val id: String,
    val image: String,
    val rectPx: RectPx,
    val pivotPx: Vec2,
    val tipDir: Vec2 = Vec2(0f, 1f),
    val freqHz: Float = DEFAULT_SPRING_FREQ_HZ,
    val dampingRatio: Float = DEFAULT_SPRING_DAMPING,
    val windAmpDeg: Float = DEFAULT_WIND_AMP_DEG,
    val parallaxScale: Float = DEFAULT_PARALLAX_SCALE,
    val zOrder: Int = 0,
)

/** 姿态过渡动画切片（第 173–179 行）。手机端只解析、校验路径，不播放。 */
data class TransitionClipSpec(
    val fps: Float = DEFAULT_CLIP_FPS,
    val frames: List<String>,
)

/** 多姿态差分（第 181–200 行；别名 motionIds、enterClip、exitClip）。手机端只解析、校验路径，不切姿态。 */
data class PoseVariantSpec(
    val id: String,
    val action: String,
    val image: String,
    val label: String = "",
    val motionIds: List<String> = emptyList(),
    val enterClip: TransitionClipSpec? = null,
    val exitClip: TransitionClipSpec? = null,
)

/**
 * 点击热区（第 202–213 行）。
 * - [x0]、[y0]、[x1]、[y1]：相对立绘画布的归一化矩形（0..1，y 向下）；电脑端的 `rect: [f32; 4]`；
 * - [motionId]：动作 id；[whispers]：轻语原文，按点中次数轮换。
 * 电脑端这里的 motion_id 没有 camelCase 别名。
 */
data class MicroHitRegion(
    val id: String,
    val label: String,
    val x0: Float,
    val y0: Float,
    val x1: Float,
    val y1: Float,
    val motionId: String? = null,
    val whispers: List<String> = emptyList(),
) {
    /** 命中判断（第 3047–3057 行：先取 min / max，边界算命中）。 */
    fun contains(nx: Float, ny: Float): Boolean =
        nx >= min(x0, x1) && nx <= max(x0, x1) && ny >= min(y0, y1) && ny <= max(y0, y1)
}

/**
 * `.microrig` 清单（第 215–246 行）。同时认 snake_case 与 Creative Studio v4.3 的 camelCase：
 * schemaVersion、canvasWidth、canvasHeight、masterImage / masterFile、breathAmpY、breathAmpX、breathPeriodSec、
 * parallaxPx、roiPatches、springAppendages、hitRegions、poseVariants。不认识的字段忽略（同 serde）。
 */
data class MicroRigManifest(
    val schemaVersion: Long = DEFAULT_SCHEMA_VERSION,
    val id: String = "",
    val name: String = "",
    val canvasWidth: Long = 0L,
    val canvasHeight: Long = 0L,
    val masterImage: String = DEFAULT_MASTER_IMAGE,
    val breathAmpY: Float = DEFAULT_BREATH_AMP_Y,
    val breathAmpX: Float = DEFAULT_BREATH_AMP_X,
    val breathPeriodSec: Float = DEFAULT_BREATH_PERIOD_SEC,
    val parallaxPx: Vec2 = Vec2(13.5f, 8.5f),
    val roiPatches: List<RoiPatchSpec> = emptyList(),
    val springAppendages: List<SpringAppendageSpec> = emptyList(),
    val hitRegions: List<MicroHitRegion> = emptyList(),
    val poseVariants: List<PoseVariantSpec> = emptyList(),
) {
    /** Studio 清单兼容（第 249–263 行 normalize_studio_compat）：补 name / id，点击区为空就用默认四区。 */
    fun normalizeStudioCompat(fallbackId: String): MicroRigManifest {
        var n = name
        var i = id
        if (n.isBlank()) n = if (i.isNotBlank()) i else fallbackId
        if (i.isBlank()) i = n
        return copy(id = i, name = n, hitRegions = hitRegions.ifEmpty { defaultPortraitHitRegions() })
    }

    /** 主立绘解码后补齐（第 1333–1341 行）：画布宽高为 0 时取主立绘原尺寸，点击区为空就用默认四区。 */
    fun withMasterSize(masterWidth: Int, masterHeight: Int): MicroRigManifest = copy(
        canvasWidth = if (canvasWidth == 0L) masterWidth.toLong() else canvasWidth,
        canvasHeight = if (canvasHeight == 0L) masterHeight.toLong() else canvasHeight,
        hitRegions = hitRegions.ifEmpty { defaultPortraitHitRegions() },
    )
}

/** 默认四个点击区（第 285–319 行 default_portrait_hit_regions，文案照抄）。 */
fun defaultPortraitHitRegions(): List<MicroHitRegion> = listOf(
    MicroHitRegion(
        id = "head_pat", label = "头顶轻抚", x0 = 0.26f, y0 = 0.04f, x1 = 0.68f, y1 = 0.22f,
        motionId = "shy_fidget",
        whispers = listOf("收到轻抚互动，微风与呼吸节律已共鸣。", "星潮轻拂发梢，随时听候调度。"),
    ),
    MicroHitRegion(
        id = "hairpin_butterfly", label = "晶蝶发饰", x0 = 0.68f, y0 = 0.05f, x1 = 0.88f, y1 = 0.24f,
        motionId = "butterfly_twirl",
        whispers = listOf("银蝶发饰轻颤，流苏已随微风起舞。"),
    ),
    MicroHitRegion(
        id = "cheek_poke", label = "轻戳脸颊", x0 = 0.32f, y0 = 0.22f, x1 = 0.68f, y1 = 0.36f,
        motionId = "wink_playful",
        whispers = listOf("视线已锁定，正在专注倾听。"),
    ),
    MicroHitRegion(
        id = "shoulder_tap", label = "肩侧轻拍", x0 = 0.20f, y0 = 0.36f, x1 = 0.80f, y1 = 0.68f,
        motionId = "happy_cheer",
        whispers = listOf("状态满格，随时准备出发。"),
    ),
)

/** `.microrig` 容器的解包与校验入口。 */
object MicroRigContainer {

    /** 解包结果：清单 + 按名字索引的图像原始字节（PNG / WebP / JPEG）。 */
    class Unpacked(val manifest: MicroRigManifest, val blobs: Map<String, ByteArray>)

    /**
     * 解包并校验单文件容器（第 427–515 行 unpack_microrig_container），外加整个文件不超过 64 MiB
     * （电脑端在读文件时查，见 [MAX_MICRORIG_FILE_BYTES]）。
     *
     * 查：头长度与魔数、版本、块数上限、清单长度（0 或超 1 MiB）、清单截断、清单 CRC32、清单 JSON、
     * 清单里全部资源路径、每块的名长截断 / 元数据截断 / 名字 UTF-8 / 名字路径、数据长度（0 或超 64 MiB）、
     * 数据截断、数据 CRC32。偏移全部用 Long 算，不会溢出。
     * 和电脑端一样：重名的块后者覆盖前者；末尾多出的字节不管（Python 打包脚本会查，运行时不查）。
     */
    fun unpack(bytes: ByteArray): Unpacked = unpackWithLimit(bytes, MAX_MICRORIG_FILE_BYTES)

    internal fun unpackWithLimit(bytes: ByteArray, maxContainerBytes: Long): Unpacked {
        val total = bytes.size.toLong()
        if (total > maxContainerBytes) {
            throw MicroRigFormatException("文件体积超过安全上限 ($total > $maxContainerBytes 字节)")
        }
        if (total < CONTAINER_HEADER_BYTES || !hasMagic(bytes)) {
            throw MicroRigFormatException("无效的 .microrig 容器头")
        }
        val version = u16(bytes, 8)
        if (version != MICRORIG_CONTAINER_VERSION) {
            throw MicroRigFormatException("不支持的 .microrig 容器版本: $version")
        }
        val blobCount = u16(bytes, 10)
        if (blobCount > MAX_BLOB_COUNT) {
            throw MicroRigFormatException("容器图像块数量超过安全上限 ($blobCount > $MAX_BLOB_COUNT)")
        }
        val manifestLen = u32(bytes, 12)
        val manifestCrc = u32(bytes, 16)
        if (manifestLen == 0L || manifestLen > MAX_MANIFEST_JSON_BYTES) {
            throw MicroRigFormatException("容器清单长度非法")
        }
        var cursor = CONTAINER_HEADER_BYTES.toLong()
        val manifestEnd = cursor + manifestLen
        if (manifestEnd > total) throw MicroRigFormatException("容器清单数据截断")
        if (crc32(bytes, cursor, manifestLen) != manifestCrc) {
            throw MicroRigFormatException("容器清单 CRC32 校验失败")
        }
        val manifestText = utf8Strict(bytes, cursor, manifestLen)
            ?: throw MicroRigFormatException("解析容器清单 JSON 失败: 不是合法的 UTF-8")
        val manifest = parseManifest(manifestText)
        validateManifestAssetPaths(manifest)
        cursor = manifestEnd

        val blobs = LinkedHashMap<String, ByteArray>(blobCount * 2)
        for (idx in 0 until blobCount) {
            if (cursor + 2 > total) throw MicroRigFormatException("图像块 #$idx 名称长度截断")
            val nameLen = u16(bytes, cursor).toLong()
            cursor += 2
            val metaEnd = cursor + nameLen + 8
            if (metaEnd > total) throw MicroRigFormatException("图像块 #$idx 元数据截断")
            val name = utf8Strict(bytes, cursor, nameLen)
                ?: throw MicroRigFormatException("图像块名称 UTF-8 非法")
            validateRelPath(name)
            cursor += nameLen
            val dataLen = u32(bytes, cursor)
            if (dataLen == 0L || dataLen > MAX_MICRORIG_FILE_BYTES) {
                throw MicroRigFormatException("图像块 '${brief(name)}' 体积超出安全限制")
            }
            val expectedCrc = u32(bytes, cursor + 4)
            cursor += 8
            val dataEnd = cursor + dataLen
            if (dataEnd > total) throw MicroRigFormatException("图像块 '${brief(name)}' 数据截断")
            if (crc32(bytes, cursor, dataLen) != expectedCrc) {
                throw MicroRigFormatException("图像块 '${brief(name)}' CRC32 校验失败")
            }
            blobs[name] = bytes.copyOfRange(cursor.toInt(), dataEnd.toInt())
            cursor = dataEnd
        }
        return Unpacked(manifest, blobs)
    }

    /**
     * 解析清单 JSON（第 215–246 行的 serde 定义）。
     * 和 serde 一样严格：必填字段缺了、类型不对（比如 rect_px 写成小数或负数、数组长度不对）、未知贴片角色、
     * 正名和别名同时出现（serde 的 duplicate field）、JSON 后面还有多余字符，都报错；不认识的字段忽略。
     */
    fun parseManifest(json: String): MicroRigManifest {
        // 安卓的 JSONException 是受检异常（继承 Exception），JVM 上的 org.json 继承 RuntimeException：统一按 Exception 接
        val (root, tail) = try {
            val tokener = JSONTokener(json)
            val value = tokener.nextValue()
            value to tokener.nextClean()
        } catch (e: Exception) {
            throw jsonError(e.message ?: e.javaClass.simpleName)
        }
        if (root !is JSONObject) throw jsonError("清单根节点应为对象")
        if (tail != '\u0000') throw jsonError("清单 JSON 末尾有多余字符")
        return manifestFrom(root)
    }

    /**
     * 资源相对路径校验（第 338–360 行 validate_microrig_rel_path）：
     * 空串或超过 65535 字节、含空字节或冒号（盘符）、以 `/` 或 `\` 开头（绝对路径）、
     * 任何一段为空 / `.` / `..`（路径穿越）都拒绝。
     * 电脑端最后还用 Path::components 再查一遍「只许普通片段」，上面几条已把根目录、盘符前缀、`.`、`..` 全挡住，不必再查。
     */
    fun validateRelPath(rel: String) {
        if (rel.isEmpty() || rel.toByteArray(Charsets.UTF_8).size > 0xFFFF) {
            throw MicroRigFormatException("非法 microrig 资源路径长度: '${brief(rel)}'")
        }
        if (rel.indexOf('\u0000') >= 0 || rel.indexOf(':') >= 0) {
            throw MicroRigFormatException("安全限制：microrig 资源路径含非法字符 '${brief(rel)}'")
        }
        if (rel.startsWith('/') || rel.startsWith('\\')) {
            throw MicroRigFormatException("安全限制：microrig 资源路径禁止绝对路径 '${brief(rel)}'")
        }
        for (seg in rel.split('/', '\\')) {
            if (seg.isEmpty() || seg == "." || seg == "..") {
                throw MicroRigFormatException("安全限制：microrig 资源路径含非法片段 '${brief(rel)}'")
            }
        }
    }

    /** 清单引用的全部路径都要过 [validateRelPath]（第 362–384 行 validate_manifest_asset_paths）。 */
    fun validateManifestAssetPaths(manifest: MicroRigManifest) {
        validateRelPath(manifest.masterImage)
        manifest.roiPatches.forEach { validateRelPath(it.image) }
        manifest.springAppendages.forEach { validateRelPath(it.image) }
        for (pose in manifest.poseVariants) {
            validateRelPath(pose.image)
            pose.enterClip?.frames?.forEach { validateRelPath(it) }
            pose.exitClip?.frames?.forEach { validateRelPath(it) }
        }
    }

    /**
     * 清单引用的图像块都得在容器里（第 1329–1331、1470–1481、1457–1459 行的「缺少…图像块」）：
     * 主立绘、宽高非 0 的贴片与挂件、姿态差分图与过渡帧。顺序同电脑端加载顺序。
     */
    fun requireReferencedBlobs(manifest: MicroRigManifest, names: Set<String>) {
        if (manifest.masterImage !in names) {
            throw MicroRigFormatException("缺少主立绘图像块 '${brief(manifest.masterImage)}'")
        }
        for (p in manifest.roiPatches) {
            if (!p.rectPx.isEmpty && p.image !in names) throw missing(p.image)
        }
        for (a in manifest.springAppendages) {
            if (!a.rectPx.isEmpty && a.image !in names) throw missing(a.image)
        }
        for (pose in manifest.poseVariants) {
            if (pose.image !in names) throw missing(pose.image)
            for (clip in listOfNotNull(pose.enterClip, pose.exitClip)) {
                for (frame in clip.frames) {
                    if (frame !in names) throw MicroRigFormatException("缺少 microrig 过渡帧图像块 '${brief(frame)}'")
                }
            }
        }
    }

    /**
     * 读整个流，空流或超过 [limit] 字节都拒绝（gl_common.rs 第 665–691 行 read_file_no_symlink 的体积检查）。
     * 边读边数，不会先把超大文件整个读进内存。
     */
    fun readBounded(input: InputStream, limit: Long = MAX_MICRORIG_FILE_BYTES): ByteArray {
        val out = ByteArrayOutputStream()
        val buf = ByteArray(64 * 1024)
        var total = 0L
        while (true) {
            val n = input.read(buf)
            if (n < 0) break
            total += n
            if (total > limit) throw MicroRigFormatException("文件体积超过安全上限 (> $limit 字节)")
            out.write(buf, 0, n)
        }
        if (total == 0L) throw MicroRigFormatException("目标文件为空")
        return out.toByteArray()
    }

    /** 图像尺寸检查（gl_common.rs 第 353–355 行）：宽高都得在 1..=8192。读不出尺寸也算失败。 */
    fun checkImageSize(width: Int, height: Int) {
        if (width <= 0 || height <= 0) throw MicroRigFormatException("解码舞台图像失败（读不出尺寸）")
        if (width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE) {
            throw MicroRigFormatException("舞台图像尺寸超出安全范围: ${width}x$height")
        }
    }

    /** 解码缩小倍数（2 的幂），照 SoulStage.loadStageBitmap：高度折半后仍不小于 1024 就再折半。 */
    fun decodeSampleFor(height: Int): Int {
        var sample = 1
        while (sample < MAX_IMAGE_SIDE && height / (sample * 2) >= MAX_DECODE_HEIGHT) sample *= 2
        return sample
    }

    /** 资源路径的文件名去掉扩展名，作清单缺 id / name 时的兜底（电脑端取 file_stem，第 1296–1299 行）。 */
    fun fallbackIdFor(assetPath: String): String {
        val name = assetPath.substringAfterLast('/').substringAfterLast('\\')
        val dot = name.lastIndexOf('.')
        val stem = if (dot > 0) name.substring(0, dot) else name
        return stem.ifEmpty { "microrig" }
    }

    // ---- 以下为内部实现 ----

    private fun hasMagic(bytes: ByteArray): Boolean =
        MICRORIG_MAGIC.indices.all { bytes[it] == MICRORIG_MAGIC[it].code.toByte() }

    private fun u16(b: ByteArray, at: Long): Int {
        val i = at.toInt()
        return (b[i].toInt() and 0xFF) or ((b[i + 1].toInt() and 0xFF) shl 8)
    }

    private fun u32(b: ByteArray, at: Long): Long {
        val i = at.toInt()
        return (b[i].toLong() and 0xFF) or
            ((b[i + 1].toLong() and 0xFF) shl 8) or
            ((b[i + 2].toLong() and 0xFF) shl 16) or
            ((b[i + 3].toLong() and 0xFF) shl 24)
    }

    /** IEEE 802.3 CRC32（电脑端 gl_common::crc32_ieee 同一算法）。 */
    private fun crc32(b: ByteArray, off: Long, len: Long): Long =
        CRC32().apply { update(b, off.toInt(), len.toInt()) }.value

    /** 严格 UTF-8 解码：坏字节不替换，直接判失败（同 Rust str::from_utf8）。 */
    private fun utf8Strict(b: ByteArray, off: Long, len: Long): String? = try {
        Charsets.UTF_8.newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
            .decode(ByteBuffer.wrap(b, off.toInt(), len.toInt()))
            .toString()
    } catch (e: CharacterCodingException) {
        null
    }

    private fun missing(image: String) = MicroRigFormatException("缺少 microrig 引用图像块 '${brief(image)}'")

    /** 报错文案里的路径：空字节写成 \0，太长的截断，免得日志被撑爆。 */
    private fun brief(s: String): String {
        val clean = s.replace("\u0000", "\\0")
        return if (clean.length <= 96) clean else clean.take(96) + "…（共 ${s.length} 字符）"
    }
}

// ---------------- 清单 JSON → 数据类 ----------------

/** 字段不存在的哨兵（和 JSON 里写了 null 区分开）。 */
private object Absent

private fun jsonError(msg: String) = MicroRigFormatException("解析容器清单 JSON 失败: $msg")

/** 取字段：[names] 第一个是正名，其余是 serde alias。都没有 → [Absent]；写了两个以上 → 报错（serde duplicate field）。 */
private fun JSONObject.field(at: String, vararg names: String): Any? {
    var value: Any? = Absent
    var hits = 0
    for (n in names) {
        if (has(n)) {
            hits++
            value = opt(n)
        }
    }
    if (hits > 1) throw jsonError("$at 的字段 `${names[0]}` 重复（${names.joinToString(" / ")} 只能写一个）")
    return value
}

private fun JSONObject.required(at: String, vararg names: String): Any? {
    val v = field(at, *names)
    if (v === Absent) throw jsonError("$at 缺少字段 `${names[0]}`")
    return v
}

private fun asString(v: Any?, at: String): String = v as? String ?: throw jsonError("$at 应为字符串")

/** JSON 整数字面量（org.json 给 Int / Long / BigInteger；小数字面量给 Double / BigDecimal，不算整数，同 serde）。 */
private fun asInteger(v: Any?): Long? = when (v) {
    is Int -> v.toLong()
    is Long -> v
    is Short -> v.toLong()
    is Byte -> v.toLong()
    is BigInteger -> if (v.bitLength() < 64) v.toLong() else null
    else -> null
}

private fun asU32(v: Any?, at: String): Long =
    asInteger(v)?.takeIf { it in 0L..0xFFFF_FFFFL } ?: throw jsonError("$at 应为 0..4294967295 的整数")

private fun asI32(v: Any?, at: String): Int =
    asInteger(v)?.takeIf { it in Int.MIN_VALUE.toLong()..Int.MAX_VALUE.toLong() }?.toInt()
        ?: throw jsonError("$at 应为 32 位整数")

private fun asF32(v: Any?, at: String): Float = (v as? Number)?.toFloat() ?: throw jsonError("$at 应为数字")

private fun asArray(v: Any?, at: String): JSONArray = v as? JSONArray ?: throw jsonError("$at 应为数组")

private fun asObject(v: Any?, at: String): JSONObject = v as? JSONObject ?: throw jsonError("$at 应为对象")

private fun asF32s(v: Any?, n: Int, at: String): FloatArray {
    val a = asArray(v, at)
    if (a.length() != n) throw jsonError("$at 应正好 $n 个数，实际 ${a.length()} 个")
    return FloatArray(n) { asF32(a.opt(it), "$at[$it]") }
}

private fun asRectPx(v: Any?, at: String): RectPx {
    val a = asArray(v, at)
    if (a.length() != 4) throw jsonError("$at 应正好 4 个整数，实际 ${a.length()} 个")
    val n = LongArray(4) { asU32(a.opt(it), "$at[$it]") }
    return RectPx(n[0], n[1], n[2], n[3])
}

private fun asStrings(v: Any?, at: String): List<String> {
    val a = asArray(v, at)
    return List(a.length()) { asString(a.opt(it), "$at[$it]") }
}

private fun asObjects(v: Any?, at: String): List<JSONObject> {
    val a = asArray(v, at)
    return List(a.length()) { asObject(a.opt(it), "$at[$it]") }
}

private fun JSONObject.str(at: String, vararg names: String): String =
    asString(required(at, *names), "$at.${names[0]}")

private fun JSONObject.strOr(at: String, default: String, vararg names: String): String {
    val v = field(at, *names)
    return if (v === Absent) default else asString(v, "$at.${names[0]}")
}

/** Option<String>：缺省或 null 都是 null。 */
private fun JSONObject.strOrNull(at: String, vararg names: String): String? {
    val v = field(at, *names)
    return if (v === Absent || v === JSONObject.NULL) null else asString(v, "$at.${names[0]}")
}

private fun JSONObject.u32Or(at: String, default: Long, vararg names: String): Long {
    val v = field(at, *names)
    return if (v === Absent) default else asU32(v, "$at.${names[0]}")
}

private fun JSONObject.i32Or(at: String, default: Int, vararg names: String): Int {
    val v = field(at, *names)
    return if (v === Absent) default else asI32(v, "$at.${names[0]}")
}

private fun JSONObject.f32Or(at: String, default: Float, vararg names: String): Float {
    val v = field(at, *names)
    return if (v === Absent) default else asF32(v, "$at.${names[0]}")
}

private fun JSONObject.vec2(at: String, vararg names: String): Vec2 {
    val a = asF32s(required(at, *names), 2, "$at.${names[0]}")
    return Vec2(a[0], a[1])
}

private fun JSONObject.vec2Or(at: String, default: Vec2, vararg names: String): Vec2 {
    val v = field(at, *names)
    if (v === Absent) return default
    val a = asF32s(v, 2, "$at.${names[0]}")
    return Vec2(a[0], a[1])
}

private fun JSONObject.stringsOrEmpty(at: String, vararg names: String): List<String> {
    val v = field(at, *names)
    return if (v === Absent) emptyList() else asStrings(v, "$at.${names[0]}")
}

private fun JSONObject.objectsOrEmpty(at: String, vararg names: String): List<JSONObject> {
    val v = field(at, *names)
    return if (v === Absent) emptyList() else asObjects(v, "$at.${names[0]}")
}

private fun manifestFrom(o: JSONObject): MicroRigManifest {
    val at = "清单"
    return MicroRigManifest(
        schemaVersion = o.u32Or(at, DEFAULT_SCHEMA_VERSION, "schema_version", "schemaVersion"),
        id = o.strOr(at, "", "id"),
        name = o.strOr(at, "", "name"),
        canvasWidth = o.u32Or(at, 0L, "canvas_width", "canvasWidth"),
        canvasHeight = o.u32Or(at, 0L, "canvas_height", "canvasHeight"),
        masterImage = o.strOr(at, DEFAULT_MASTER_IMAGE, "master_image", "masterFile", "masterImage"),
        breathAmpY = o.f32Or(at, DEFAULT_BREATH_AMP_Y, "breath_amp_y", "breathAmpY"),
        breathAmpX = o.f32Or(at, DEFAULT_BREATH_AMP_X, "breath_amp_x", "breathAmpX"),
        breathPeriodSec = o.f32Or(at, DEFAULT_BREATH_PERIOD_SEC, "breath_period_sec", "breathPeriodSec"),
        parallaxPx = o.vec2Or(at, Vec2(13.5f, 8.5f), "parallax_px", "parallaxPx"),
        roiPatches = o.objectsOrEmpty(at, "roi_patches", "roiPatches")
            .mapIndexed { i, p -> roiFrom(p, "roi_patches[$i]") },
        springAppendages = o.objectsOrEmpty(at, "spring_appendages", "springAppendages")
            .mapIndexed { i, p -> springFrom(p, "spring_appendages[$i]") },
        hitRegions = o.objectsOrEmpty(at, "hit_regions", "hitRegions")
            .mapIndexed { i, p -> hitFrom(p, "hit_regions[$i]") },
        poseVariants = o.objectsOrEmpty(at, "pose_variants", "poseVariants")
            .mapIndexed { i, p -> poseFrom(p, "pose_variants[$i]") },
    )
}

private fun roiFrom(o: JSONObject, at: String): RoiPatchSpec {
    val roleText = o.str(at, "role")
    val role = RoiPatchRole.fromWire(roleText) ?: throw jsonError("$at.role 是未知的贴片角色 `$roleText`")
    return RoiPatchSpec(
        id = o.str(at, "id"),
        role = role,
        image = o.str(at, "image"),
        rectPx = asRectPx(o.required(at, "rect_px", "rectPx"), "$at.rect_px"),
        featherUv = o.f32Or(at, DEFAULT_FEATHER_UV, "feather_uv", "featherUv"),
        zOrder = o.i32Or(at, 0, "z_order", "zOrder"),
        gazeShiftPx = o.vec2Or(at, Vec2(0f, 0f), "gaze_shift_px", "gazeShiftPx"),
    )
}

private fun springFrom(o: JSONObject, at: String): SpringAppendageSpec = SpringAppendageSpec(
    id = o.str(at, "id"),
    image = o.str(at, "image"),
    rectPx = asRectPx(o.required(at, "rect_px"), "$at.rect_px"),
    pivotPx = o.vec2(at, "pivot_px"),
    tipDir = o.vec2Or(at, Vec2(0f, 1f), "tip_dir"),
    freqHz = o.f32Or(at, DEFAULT_SPRING_FREQ_HZ, "freq_hz"),
    dampingRatio = o.f32Or(at, DEFAULT_SPRING_DAMPING, "damping_ratio"),
    windAmpDeg = o.f32Or(at, DEFAULT_WIND_AMP_DEG, "wind_amp_deg"),
    parallaxScale = o.f32Or(at, DEFAULT_PARALLAX_SCALE, "parallax_scale"),
    zOrder = o.i32Or(at, 0, "z_order"),
)

private fun hitFrom(o: JSONObject, at: String): MicroHitRegion {
    val r = asF32s(o.required(at, "rect"), 4, "$at.rect")
    return MicroHitRegion(
        id = o.str(at, "id"),
        label = o.str(at, "label"),
        x0 = r[0], y0 = r[1], x1 = r[2], y1 = r[3],
        motionId = o.strOrNull(at, "motion_id"),
        whispers = o.stringsOrEmpty(at, "whispers"),
    )
}

private fun clipFrom(v: Any?, at: String): TransitionClipSpec? {
    if (v === Absent || v === JSONObject.NULL) return null
    val o = asObject(v, at)
    return TransitionClipSpec(
        fps = o.f32Or(at, DEFAULT_CLIP_FPS, "fps"),
        frames = asStrings(o.required(at, "frames"), "$at.frames"),
    )
}

private fun poseFrom(o: JSONObject, at: String): PoseVariantSpec = PoseVariantSpec(
    id = o.str(at, "id"),
    action = o.str(at, "action"),
    image = o.str(at, "image"),
    label = o.strOr(at, "", "label"),
    motionIds = o.stringsOrEmpty(at, "motion_ids", "motionIds"),
    enterClip = clipFrom(o.field(at, "enter_clip", "enterClip"), "$at.enter_clip"),
    exitClip = clipFrom(o.field(at, "exit_clip", "exitClip"), "$at.exit_clip"),
)
