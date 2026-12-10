package dev.agentsoul.mobile.ui.stage

import dev.agentsoul.mobile.ui.theme.MotionMode
import kotlin.math.roundToInt

/** 伴随条此刻的样子（「全屏」是另开的底部弹层，不算在这里）。 */
enum class CompanionForm { Hidden, Collapsed, Expanded }

/** 伴随条上的一句轻语。[seq] 取自 [StageCue.seq]：两句字一样的轻语也算两次，要重新计时。 */
data class CompanionWhisper(val seq: Long, val text: String)

/** 头像在立绘里的裁切框（像素，正方形）。[size] 为 0 表示图是空的、不用裁。 */
data class CompanionAvatarCrop(val x: Int, val y: Int, val size: Int)

/**
 * 对话页伴随灵境（[CompanionStage]）里不碰界面的规则：形态、尺寸、轻语清洗和停留时长、头像裁切。
 * 单独放一个文件，JVM 单元测试（src/test 的 CompanionPolicyTest）直接测。
 */
object CompanionPolicy {
    /** 收起时那一行的高（dp）。 */
    const val COLLAPSED_HEIGHT_DP = 48

    /** 展开的小舞台约 200dp，且不超过屏高的 30%（电脑端右翼也是约 30% 宽，workspace/mod.rs:3454）。 */
    const val EXPANDED_MAX_DP = 200f
    const val EXPANDED_MAX_SCREEN_FRACTION = 0.30f

    /** 小舞台矮于这个高度就不展开（分屏小窗之类）：右上角的按钮和底部的轻语会叠在一起。 */
    const val EXPANDED_MIN_DP = 100f

    /**
     * 推镜到上半身：舞台画布按小舞台高的 2.2 倍画、顶端对齐，只露出立绘上面约 45%（头、肩、胸），腿脚被裁掉。
     * 电脑端右翼是整高落地舞台，画全身（right_inspector.rs:1102-1104、1219-1235）；手机上只有 200dp，
     * 全身立绘缩进去只有一指高、脸都看不清，所以有意改成半身。
     * 鲸歌主题接入 MicroRig 后台上是 .microrig 画布（896×1200，宽高比 0.747，原 PNG 768×1024 是 0.75），比例几乎一样；
     * 那张画人物更大、脚被裁掉，露出的上面 45% 是头到围裙上沿（原 PNG 是头到胸前），半身构图照样成立，核对过不用改。
     */
    const val BUST_ZOOM = 2.2f

    /** 键盘弹出后屏幕只剩不到这么高（dp）时，整条先藏起来，免得把输入框挤没（电脑端没有软键盘，这条是手机独有的）。 */
    const val IME_MIN_ROOM_DP = 440f

    /** 轻语最多留多少字（电脑端导演给的轻语同样截 48 字，affective.rs:484-491）。 */
    const val WHISPER_MAX_CHARS = 48

    /** 轻语淡出用多久（Full 档；Reduced / Off 交给 motionTween 换成 90ms / 瞬时）。 */
    const val WHISPER_FADE_MS = 400

    /** 动效档换算成 [SoulStage] 的 motionScale，和灵境页的 StageSlot 一致：Full 1、Reduced 0.35、Off 0。 */
    fun motionScale(mode: MotionMode): Float = when (mode) {
        MotionMode.Full -> 1f
        MotionMode.Reduced -> 0.35f
        MotionMode.Off -> 0f
    }

    /** 展开时小舞台的高（dp）：约 200，且不超过屏高 30%。 */
    fun expandedHeightDp(screenHeightDp: Int): Float = minOf(EXPANDED_MAX_DP, screenHeightDp * EXPANDED_MAX_SCREEN_FRACTION)

    /** 这块屏幕放得下展开的小舞台吗。 */
    fun canExpand(screenHeightDp: Int): Boolean = expandedHeightDp(screenHeightDp) >= EXPANDED_MIN_DP

    /**
     * 此刻该显示成什么样。
     * - 键盘弹出、剩下的高度不到 [IME_MIN_ROOM_DP]：整条先藏起来；
     * - 键盘弹出但还够：展开的小舞台临时收成一行（偏好不改，收起键盘后恢复）；
     * - 键盘没弹出：按偏好；屏幕太矮（[canExpand] 为 false）时保持一行。
     */
    fun form(expandedPref: Boolean, imeDp: Float, screenHeightDp: Int): CompanionForm {
        val imeUp = imeDp > 0.5f
        return when {
            imeUp && screenHeightDp - imeDp < IME_MIN_ROOM_DP -> CompanionForm.Hidden
            expandedPref && !imeUp && canExpand(screenHeightDp) -> CompanionForm.Expanded
            else -> CompanionForm.Collapsed
        }
    }

    /** 「全屏」弹层里舞台的高（dp）：竖屏按 3:4 由宽定，不超过屏高 62%、不超过 560，最少 160（同灵境页 StageScreen 的算法，比例放宽一点）。 */
    fun sheetStageHeightDp(screenWidthDp: Int, screenHeightDp: Int): Float =
        minOf((screenWidthDp - 32) * 4f / 3f, screenHeightDp * 0.62f, 560f).coerceAtLeast(160f)

    /**
     * 一句轻语在伴随条上停多久（毫秒），之后淡出。
     * 电脑端导演轻语的气泡停 4.4 秒（main.rs:8218-8221）；伴随条是一行字，要扫一眼，所以从 4.4 秒起按字数加时间
     * （每字 80ms），最少 6 秒、最多 8 秒。
     */
    fun whisperHoldMs(text: String): Long = (4_400L + 80L * text.codePointCount(0, text.length)).coerceIn(6_000L, 8_000L)

    /**
     * 清洗轻语（电脑端 workspace/mod.rs:225-252 的 `clean_reply_for_speech_or_whisper`）：去掉 `` ` * # > [ ] ``，
     * 连续空白（含换行、全角空格）并成一个空格，最多 [maxChars] 个字（按码点数，表情不会被劈成两半）。空了返回 null。
     *
     * 和电脑端有意不同的两处：省略号用「…」（手机界面别处都用这个）；只有确实截掉了看得见的字才加省略号
     * （电脑端按原文长度判断，后面只剩空白或 Markdown 符号时也会加）。
     */
    fun cleanWhisper(raw: String?, maxChars: Int = WHISPER_MAX_CHARS): String? {
        if (raw.isNullOrBlank() || maxChars <= 0) return null
        val out = StringBuilder()
        var count = 0
        var prevSpace = false
        var cut = false
        var i = 0
        while (i < raw.length) {
            val cp = raw.codePointAt(i)
            i += Character.charCount(cp)
            if (isSkipped(cp)) continue
            if (isSpace(cp)) {
                if (!prevSpace && count > 0) {
                    out.append(' ')
                    count++
                }
                prevSpace = true
            } else {
                out.appendCodePoint(cp)
                count++
                prevSpace = false
            }
            if (count >= maxChars) {
                cut = hasVisibleFrom(raw, i)
                break
            }
        }
        val text = out.toString().trim()
        if (text.isEmpty()) return null
        return if (cut) "$text…" else text
    }

    /** 收到一条导演指令后伴随条该显示哪句：带了轻语就换成新的（重新计时），没带就还是原来那句。 */
    fun nextWhisper(current: CompanionWhisper?, cue: StageCue): CompanionWhisper? =
        cleanWhisper(cue.whisper)?.let { CompanionWhisper(cue.seq, it) } ?: current

    /**
     * 展开的小舞台上点按出的一句（电脑端 right_inspector.rs:1412-1449 点立绘：说演员热点的轻语），同样清洗后进伴随条。
     * [seq] 由调用方给负数，和导演指令的 seq（从 1 起）错开，免得撞号不重新计时。
     */
    fun tapWhisper(seq: Long, raw: String): CompanionWhisper? = cleanWhisper(raw)?.let { CompanionWhisper(seq, it) }

    /**
     * 头像裁切框：立绘里头脸那一块（正方形），按资源名查表，查不到用通用位置；保证落在图内。
     * [width]、[height] 是实际解出来的位图尺寸（[loadStageBitmap] 可能按 2 的幂缩小过，所以表里存比例）。
     */
    fun avatarCrop(asset: String, width: Int, height: Int): CompanionAvatarCrop {
        if (width <= 0 || height <= 0) return CompanionAvatarCrop(0, 0, 0)
        val f = FACES[asset] ?: FACE_FALLBACK
        val size = (f.side * width).roundToInt().coerceIn(1, minOf(width, height))
        val x = (f.cx * width - size / 2f).roundToInt().coerceIn(0, width - size)
        val y = (f.cy * height - size / 2f).roundToInt().coerceIn(0, height - size)
        return CompanionAvatarCrop(x, y, size)
    }

    /** 头脸位置：中心 x / 宽、中心 y / 高、边长 / 宽。 */
    private class Face(val cx: Float, val cy: Float, val side: Float)

    /**
     * 照 assets/stage 下的立绘量的（深海鲸歌 768×1024、星语猫娘 583×1280、P3R 用的 deepseek-whale 896×1200）：
     * 头发顶到下巴都在圆里，脸居中。deepseek-whale 那张也是鲸歌主题走 MicroRig 时的头像（[stageAvatarAssetFor]）：
     * 双眼 (361, 212)、(430, 194)，嘴 (405, 242)；框成和鲸歌那张一样带头饰、到领结（中心 (401, 206)，边长 287）。
     */
    private val FACES = mapOf(
        "stage/abyssal-biolume.png" to Face(0.484f, 0.150f, 0.330f),
        "stage/gemini-starcat.png" to Face(0.487f, 0.140f, 0.400f),
        "stage/p3r-deepseek-whale.png" to Face(0.448f, 0.172f, 0.320f),
    )

    /** 以后换了别的全身立绘：头一般在上面 15% 左右。 */
    private val FACE_FALLBACK = Face(0.5f, 0.15f, 0.34f)

    private const val SKIPPED = "`*#>[]"

    private fun isSkipped(cp: Int): Boolean = cp < 0x80 && SKIPPED.indexOf(cp.toChar()) >= 0

    /** Unicode 空白：isWhitespace 不含不换行空格，再用 isSpaceChar 补上（对齐 Rust 的 char::is_whitespace）。 */
    private fun isSpace(cp: Int): Boolean = Character.isWhitespace(cp) || Character.isSpaceChar(cp)

    private fun hasVisibleFrom(s: String, from: Int): Boolean {
        var j = from
        while (j < s.length) {
            val cp = s.codePointAt(j)
            j += Character.charCount(cp)
            if (!isSkipped(cp) && !isSpace(cp)) return true
        }
        return false
    }
}
