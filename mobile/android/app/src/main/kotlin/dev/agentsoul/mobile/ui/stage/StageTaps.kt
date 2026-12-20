package dev.agentsoul.mobile.ui.stage

import androidx.compose.ui.geometry.Offset
import dev.agentsoul.mobile.ui.stage.microrig.MicroHitOutcome
import dev.agentsoul.mobile.ui.stage.microrig.MicroHitRegion
import dev.agentsoul.mobile.ui.theme.SoulThemeId
import kotlin.math.max
import kotlin.math.min

/*
 * 灵境点按互动（D08）的纯逻辑：热点表、连击计数、台词挑选。手势接线在 SoulStage.kt。
 *
 * 电脑端单击立绘（native/agent-soul-desktop/src/live2d.rs:2973-3042，v2.6.1 @8dd2015）分三级，手机没有 SoulRig，用后两级：
 * 1. SoulRig 清单热点——手机没有；
 * 2. 舞台演员自己的热点（stage_ctrl.hit_test_and_interact → stage/micro_motion.rs:3043-3152）：
 *    命中就 pat_count + 1、按这一块的计数轮换轻语、头 / 脸颊红晕、演这一块的动作；
 * 3. 都没命中，退到旧热点（Live2DState::hit_test_hotspot / trigger_hotspot，live2d.rs:1079-1175）：
 *    鬓边发饰、摸头（第 2 次起接「摸头连击」编舞）、身体。
 *
 * 连击和冷却照电脑端：
 * - 没有连击时间窗：pat_count 只增不减（live2d.rs:578、1099、3000、3011，全仓库没有清零的地方），
 *   旧热点摸头时 pat_count ≥ 2 就接摸头连击（live2d.rs:1128-1132）；第 2 级任何热点也会让 pat_count + 1。
 * - 没有冷却：每次单击都处理，新的轻语直接顶掉上一句（speak() 只是覆盖，live2d.rs:1053-1058）。
 *   情绪指令的冷却（动作 4.5 秒、温情 18 秒、待拍板 6 秒）在情绪导演里，和点按无关。
 *
 * 电脑端各主题舞台上实际是谁（main.rs:9947-9976 sync_stage_controller_for_theme），热点表跟着它走：
 * - 鲸歌、星语猫娘：各自的 .microrig 分层立绘，热点用 .microrig 清单里的（下面 ABYSSAL_RIG、STARCAT_RIG）；
 * - P3R：Web 头像 deepseek-whale/base.png 包成单图微动；其余 8 套：兜底到鲸歌 stage-mascot.png 单图微动。
 *   单图微动用默认热点（DEFAULT_PORTRAIT）。
 * 手机现在三类都是单图，矩形要换到手机这张图上，见 [StageTaps.regionsFor]。
 */

/** 一块触控热点（micro_motion.rs:202-213 MicroHitRegion）。矩形是立绘归一化坐标 [x0, y0, x1, y1]，两端都算命中。 */
data class StageHitRegion(
    val id: String,
    val label: String,
    val x0: Float,
    val y0: Float,
    val x1: Float,
    val y1: Float,
    val motionId: String?,
    val whispers: List<String>,
) {
    fun contains(nx: Float, ny: Float): Boolean =
        nx >= min(x0, x1) && nx <= max(x0, x1) && ny >= min(y0, y1) && ny <= max(y0, y1)
}

/** 电脑端旧热点（live2d.rs:243-248 HotspotZone）。 */
enum class StageHotspot { HeadPat, HairpinButterfly, Body }

/** 一句轻语：点按后 [atSec] 秒显示（摸头连击是三句接着出）。 */
data class StageTapLine(val atSec: Float, val text: String)

/**
 * 一次单击的反应。
 * - [regionId]：命中的热点（演员热点的 id；旧热点是 legacy_head_pat / legacy_hairpin / legacy_body；摸头连击是 head_pat_combo）；
 * - [motions]：要演的小动作 id（[StageMotions] 认的那套）；[dir]：晃动先往哪边（±1）；
 * - [blushSec]：摸头 / 戳脸红晕的时长，0 表示不脸红；
 * - [lines]：轻语。
 */
data class StageTapReaction(
    val regionId: String,
    val motions: List<String>,
    val dir: Float,
    val blushSec: Float,
    val lines: List<StageTapLine>,
)

/** 热点表、坐标换算、命中判断。 */
object StageTaps {
    /** 单图微动立绘的默认热点（micro_motion.rs:285-319 default_portrait_hit_regions）。 */
    val DEFAULT_PORTRAIT: List<StageHitRegion> = listOf(
        StageHitRegion(
            "head_pat", "头顶轻抚", 0.26f, 0.04f, 0.68f, 0.22f, "shy_fidget",
            listOf("收到轻抚互动，微风与呼吸节律已共鸣。", "星潮轻拂发梢，随时听候调度。"),
        ),
        StageHitRegion(
            "hairpin_butterfly", "晶蝶发饰", 0.68f, 0.05f, 0.88f, 0.24f, "butterfly_twirl",
            listOf("银蝶发饰轻颤，流苏已随微风起舞。"),
        ),
        StageHitRegion(
            "cheek_poke", "轻戳脸颊", 0.32f, 0.22f, 0.68f, 0.36f, "wink_playful",
            listOf("视线已锁定，正在专注倾听。"),
        ),
        StageHitRegion(
            "shoulder_tap", "肩侧轻拍", 0.20f, 0.36f, 0.80f, 0.68f, "happy_cheer",
            listOf("状态满格，随时准备出发。"),
        ),
    )

    /**
     * 鲸歌 .microrig 的热点，矩形在它的 master 画布（896×1200）上
     * （native/agent-soul-desktop/assets/v22/themes/abyssal-biolume/abyssal-biolume.microrig 清单的 hit_regions，顺序照抄）。
     */
    val ABYSSAL_RIG: List<StageHitRegion> = listOf(
        StageHitRegion(
            "head_pat", "呆毛轻抚", 0.30f, 0.01f, 0.62f, 0.14f, "shy_fidget",
            listOf("呜哇，呆毛翘起来啦！深海信号满格！", "摸头充电完成，随时可以下潜巡航！"),
        ),
        StageHitRegion(
            "cheek_poke", "轻戳脸颊", 0.34f, 0.14f, 0.56f, 0.25f, "wink_playful",
            listOf("嘿嘿，找到你啦！今天要一起写什么代码？"),
        ),
        StageHitRegion(
            "whale_tail_tap", "轻触鲸尾", 0.56f, 0.66f, 0.92f, 0.93f, "happy_cheer",
            listOf("尾巴很敏感的啦！噗通溅起深海荧光浪花~"),
        ),
        StageHitRegion(
            "shoulder_tap", "肩侧轻拍", 0.24f, 0.26f, 0.72f, 0.64f, "wave_hello",
            listOf("DeepSeek 鲸歌核心就绪，随时待命！"),
        ),
    )

    /** 星语猫娘 .microrig 的热点，矩形在 master 画布（896×1280）上（gemini-starcat.microrig 清单的 hit_regions，顺序照抄）。 */
    val STARCAT_RIG: List<StageHitRegion> = listOf(
        StageHitRegion(
            "head_pat", "猫耳轻抚", 0.3f, 0.03f, 0.7f, 0.16f, "shy_fidget",
            listOf("喵呜~ 猫耳尖好痒，星轨信号瞬间拉满啦！", "被摸头了……今天也要一起观测双星轨喵！"),
        ),
        StageHitRegion(
            "cheek_poke", "轻戳脸颊", 0.36f, 0.16f, 0.64f, 0.27f, "shy_fidget",
            listOf("唔呀！突然戳脸颊犯规啦喵~", "异色瞳星光锁定你啦，今天想先做哪件事？"),
        ),
        StageHitRegion(
            "star_chest", "星徽轻点", 0.34f, 0.27f, 0.66f, 0.56f, "wave_hello",
            listOf("双星轨脉冲全速在线，星语猫娘随时待命！", "星盘已校准，随时可以出发哦喵~"),
        ),
        StageHitRegion(
            "tail_tap", "轻触星尾", 0.54f, 0.62f, 0.9f, 0.88f, "happy_cheer",
            listOf("呀！银河尾巴很敏感的啦，星尘都要抖出来咯~", "蹭蹭你的手背，星尾给你充点幸运值喵！"),
        ),
    )

    /**
     * 星语猫娘：手机立绘 stage/gemini-starcat.png（583×1280）就是 master（896×1280）左右各裁掉 156 像素
     * （两张图不透明像素的包围盒 x 正好差 156，y 相同），所以只做 x 平移换算，超出的夹到 [0, 1]。
     */
    val STARCAT_ON_PORTRAIT: List<StageHitRegion> =
        STARCAT_RIG.map { it.remap(896f, 1280f, 583f, 1280f, srcAx = 156f, srcAy = 0f, dstAx = 0f, dstAy = 0f, k = 1f) }

    /**
     * 鲸歌：手机立绘 stage/abyssal-biolume.png（768×1024，电脑端 stage-mascot.png 缩小）和 .microrig 的 master（896×1200，
     * 与 Web 头像 deepseek-whale/base.png 同一张画）是同一角色的两种构图（手机这张张嘴、整身入画）。
     * 有意和电脑端不同：清单矩形照抄，但要换到手机这张图上才点得准——以双眼中点对齐（master (395.5, 203) ↔ 手机 (361.5, 145)），
     * 按 0.70 缩放（眼→围裙小鲸、眼→尾鳍尖、眼→举起的手三段距离之比 0.68–0.71 取中）。换算后四块正好落在头顶、脸、胸前、鲸尾上。
     * 等 MicroRig 接进舞台、显示 master 那张图时，直接用 [ABYSSAL_RIG]。
     */
    val ABYSSAL_ON_PORTRAIT: List<StageHitRegion> =
        ABYSSAL_RIG.map { it.remap(896f, 1200f, 768f, 1024f, srcAx = 395.5f, srcAy = 203f, dstAx = 361.5f, dstAy = 145f, k = 0.70f) }

    // 941 × 1672 的全裙立绘中，角色头部占的比例比原先的半身图小。
    val ION_PORTRAIT = listOf(
        DEFAULT_PORTRAIT[0].copy(x0 = .36f, y0 = .012f, x1 = .553f, y1 = .075f),
        DEFAULT_PORTRAIT[1].copy(x0 = .554f, y0 = .015f, x1 = .66f, y1 = .101f),
        DEFAULT_PORTRAIT[2].copy(x0 = .425f, y0 = .076f, x1 = .55f, y1 = .141f),
        DEFAULT_PORTRAIT[3].copy(x0 = .31f, y0 = .15f, x1 = .693f, y1 = .222f),
        StageHitRegion("palm_butterfly", "掌中月蝶", .19f, .125f, .30f, .187f, "butterfly_twirl",
            listOf("这只小蝶记得路。要接着做上次那件事吗？")),
        StageHitRegion("ion_stars", "裙摆六星", .37f, .327f, .59f, .476f, "happy_cheer",
            listOf("六颗星，六个音符。最后一声又落回了 D。")),
    )

    /** 这个主题的舞台演员热点（第 2 级）。 */
    fun regionsFor(theme: SoulThemeId): List<StageHitRegion> = when (theme) {
        SoulThemeId.IonTide -> ION_PORTRAIT
        SoulThemeId.Abyssal -> ABYSSAL_ON_PORTRAIT
        SoulThemeId.Starcat -> STARCAT_ON_PORTRAIT
        else -> DEFAULT_PORTRAIT
    }

    /** 主题 id → 主题；认几个别名，不认识的按默认主题（月蝶星潮，和外观设置的回退一致）。 */
    fun themeOf(themeId: String): SoulThemeId = when (val s = themeId.trim().lowercase()) {
        "gemini_starcat", "starcat" -> SoulThemeId.Starcat
        "p3r_reload", "p3r" -> SoulThemeId.P3rReload
        "ion", "ion-star-tide", "iontide" -> SoulThemeId.IonTide
        else -> SoulThemeId.fromSlug(s) ?: SoulThemeId.DEFAULT
    }

    /**
     * 画布上的点 → 立绘归一化坐标（立绘等比缩放、水平居中、脚底贴底，和 SoulStage 画的时候同一套，见 [StageMesh.fit]）。
     * 网格当下的位移忽略不计（最多十几像素）。点在立绘矩形外返回 null（电脑端这时只放粒子、不说话）。
     */
    fun toPortraitUv(x: Float, y: Float, viewW: Float, viewH: Float, imgW: Float, imgH: Float): Offset? {
        if (!(viewW > 0f && viewH > 0f && imgW > 0f && imgH > 0f)) return null
        val f = StageMesh.fit(viewW, viewH, imgW, imgH)
        val nx = (x - f.left) / f.width
        val ny = (y - f.top) / f.height
        return if (nx in 0f..1f && ny in 0f..1f) Offset(nx, ny) else null
    }

    /** 第 2 级命中：按表的顺序找第一块包含这一点的（micro_motion.rs:3043-3058）。 */
    fun hitRegion(regions: List<StageHitRegion>, nx: Float, ny: Float): StageHitRegion? {
        if (!nx.isFinite() || !ny.isFinite()) return null
        return regions.firstOrNull { it.contains(nx, ny) }
    }

    /** 第 3 级命中：旧热点（live2d.rs:1079-1094 原样）。 */
    fun hitLegacy(nx: Float, ny: Float): StageHotspot? {
        if (nx !in 0.10f..0.90f || ny !in 0.02f..0.98f) return null
        // 左右鬓发饰（经典左鬓、墨曜蝶影右鬓蓝紫晶蝶发饰）
        if ((nx in 0.14f..0.43f && ny in 0.15f..0.34f) || (nx in 0.56f..0.72f && ny in 0.06f..0.22f)) {
            return StageHotspot.HairpinButterfly
        }
        if (ny < 0.27f && nx in 0.24f..0.76f) return StageHotspot.HeadPat
        return StageHotspot.Body
    }

    /** 读屏用户点不准：双击舞台就当摸头，点这个主题 head_pat 那一块的中心。 */
    fun headCenter(theme: SoulThemeId): Offset {
        val r = regionsFor(theme).firstOrNull { it.id == "head_pat" } ?: return Offset(0.5f, 0.12f)
        return Offset((r.x0 + r.x1) / 2f, (r.y0 + r.y1) / 2f)
    }

    /** 同上，鲸歌 MicroRig 在台上时用演员自己的热点表（actor.hitRegions）；没有 head_pat 返回 null。 */
    fun headCenter(regions: List<MicroHitRegion>): Offset? {
        val r = regions.firstOrNull { it.id == "head_pat" } ?: return null
        return Offset((r.x0 + r.x1) / 2f, (r.y0 + r.y1) / 2f)
    }

    /** 把画布（srcW×srcH）上的矩形换到立绘（dstW×dstH）上：像素坐标锚点对齐后按 [k] 缩放，再归一化、夹到 [0, 1]。 */
    private fun StageHitRegion.remap(
        srcW: Float,
        srcH: Float,
        dstW: Float,
        dstH: Float,
        srcAx: Float,
        srcAy: Float,
        dstAx: Float,
        dstAy: Float,
        k: Float,
    ): StageHitRegion {
        fun mx(n: Float) = ((dstAx + k * (n * srcW - srcAx)) / dstW).coerceIn(0f, 1f)
        fun my(n: Float) = ((dstAy + k * (n * srcH - srcAy)) / dstH).coerceIn(0f, 1f)
        return copy(x0 = mx(x0), y0 = my(y0), x1 = mx(x1), y1 = my(y1))
    }
}

/**
 * 点按计数：电脑端 Live2DState 的 pat_count、butterfly_count（只增不减）和舞台演员每块热点的 hit_counters。
 * 换主题时电脑端会换舞台演员、热点计数从头来；手机舞台换主题时新建一个（pat_count 也跟着清零，影响只是连击晚一下）。
 */
class StageTapState {
    /** 摸头计数（live2d.rs:578）。 */
    var patCount = 0
        private set

    /** 点发饰计数（live2d.rs:579）。 */
    var butterflyCount = 0
        private set

    private val hitCounts = HashMap<String, Int>()

    /** 单击立绘归一化坐标 ([nx], [ny])。没有反应（点在立绘四周空白处）返回 null。 */
    fun tap(nx: Float, ny: Float, theme: SoulThemeId): StageTapReaction? {
        if (!nx.isFinite() || !ny.isFinite()) return null
        StageTaps.hitRegion(StageTaps.regionsFor(theme), nx, ny)?.let { return onRegion(it) }
        return tapLegacy(nx, ny, theme)
    }

    /**
     * 鲸歌 MicroRig 在台上时的单击：第 2 级交给演员自己的热点（[interact] 就是 actor.interact：.microrig 清单的 4 块，
     * 它当场演了动作、记了红晕、轮换了轻语），没点中再退到旧热点，和电脑端 live2d.rs:3010-3034 的分级一致。
     * 返回的反应里演员热点那一种不带动作和红晕（演员已经演了），只带轻语；旧热点照常带动作，舞台交给演员去演。
     */
    fun tapWithActor(
        nx: Float,
        ny: Float,
        theme: SoulThemeId,
        interact: (Float, Float) -> MicroHitOutcome?,
    ): StageTapReaction? {
        if (!nx.isFinite() || !ny.isFinite()) return null
        interact(nx, ny)?.let { hit ->
            patCount += 1 // live2d.rs:3011：演员热点也算一次摸头计数
            val line = hit.whisper?.takeIf { it.isNotBlank() }?.let { StageTapLine(0f, it) }
            return StageTapReaction(hit.regionId, emptyList(), 1f, 0f, listOfNotNull(line))
        }
        return tapLegacy(nx, ny, theme)
    }

    /** 第 3 级：旧热点（live2d.rs:1079-1175）。 */
    private fun tapLegacy(nx: Float, ny: Float, theme: SoulThemeId): StageTapReaction? {
        return when (StageTaps.hitLegacy(nx, ny)) {
            StageHotspot.HeadPat -> onHeadPat(theme)
            StageHotspot.HairpinButterfly -> {
                butterflyCount += 1
                // live2d.rs:1134-1156：发饰共鸣，身子往回一缩
                StageTapReaction("legacy_hairpin", listOf("butterfly_twirl"), -1f, 0f, listOf(StageTapLine(0f, StageLines.hairpin(theme))))
            }
            StageHotspot.Body ->
                StageTapReaction("legacy_body", listOf("body_sway"), 1f, 0f, listOf(StageTapLine(0f, StageLines.body(theme))))
            null -> null
        }
    }

    /** 第 2 级：演员热点（micro_motion.rs:3060-3152 + live2d.rs:3010-3023）。 */
    private fun onRegion(region: StageHitRegion): StageTapReaction {
        val count = (hitCounts[region.id] ?: 0).let { if (it < Int.MAX_VALUE) it + 1 else it }
        hitCounts[region.id] = count
        patCount += 1
        val whisper = region.whispers.takeIf { it.isNotEmpty() }?.let { it[(count - 1) % it.size] }
        val id = region.id.lowercase()
        val head = "head_pat" in id || id == "head"
        val cheek = !head && ("cheek" in id || "face" in id)
        return StageTapReaction(
            regionId = region.id,
            motions = listOf(region.motionId ?: "interact_pulse"),
            // 身体弹簧的冲量方向：摸头往右、戳脸往左（micro_motion.rs:3086、3104）
            dir = if (cheek) -1f else 1f,
            // 摸头 2.8 秒、戳脸 2 秒红晕（micro_motion.rs:3074、3093；live2d.rs:3013-3015 blush_alpha = 1）
            blushSec = when {
                head -> 2.8f
                cheek -> 2.0f
                else -> 0f
            },
            lines = listOfNotNull(whisper?.let { StageTapLine(0f, it) }),
        )
    }

    /** 第 3 级摸头（live2d.rs:1098-1133）：台词按 pat_count 轮换；pat_count ≥ 2 接摸头连击。 */
    private fun onHeadPat(theme: SoulThemeId): StageTapReaction {
        patCount += 1
        val dir = if (patCount % 2 == 0) 1f else -1f
        if (patCount >= 2) {
            // 连击编舞第一步的台词立刻顶掉这一句（live2d.rs:1127-1131、1199-1200），所以直接说编舞那三句
            return StageTapReaction("head_pat_combo", listOf("shy_fidget", "happy_cheer"), dir, 2.8f, StageLines.HEAD_PAT_COMBO)
        }
        val lines = StageLines.pat(theme)
        return StageTapReaction("legacy_head_pat", listOf("shy_fidget"), dir, 2.8f, listOf(StageTapLine(0f, lines[patCount % lines.size])))
    }
}

/**
 * 舞台要说的一句：[text]、停留 [holdMs] 毫秒，[voiced] 表示嘴要跟着动
 * （电脑端 speak() 会推高 talk_until，show_bubble_silent 不会，live2d.rs:1053-1065）。
 */
data class StageSay(val text: String, val holdMs: Long, val voiced: Boolean)

/** 台词表，逐字照抄电脑端 live2d.rs。 */
object StageLines {
    /** 导演自己带的轻语停多久（电脑端 show_bubble_silent(w, 4.4)，main.rs:8218-8221；目前只有待拍板会带）。 */
    const val DIRECTIVE_WHISPER_MS = 4_400L

    /**
     * 一条导演指令在舞台气泡里说什么（电脑端 main.rs:8213-8223、8251-8255）：
     * - 正在朗读：不冒（电脑端导演轻语、回复轻语只在 !voice_playing 时显示）。有意和电脑端不同：电脑端 set_action 说的
     *   7 态台词朗读时照样冒，手机按主会话要求朗读时整条都不冒，免得字幕和语音抢；
     * - 回复轻语（whisper 非空、motion 为 null、action 不是 Alert，D16 在回合正常完成后单独发的那条）：停
     *   [StageMood.REPLY_WHISPER_MS]，不张嘴（show_bubble_silent）；
     * - 其余带轻语的（待拍板，action = Alert）：停 [DIRECTIVE_WHISPER_MS]；电脑端同一帧里 set_action 先说了 7 态台词，
     *   嘴已经动起来，所以算张嘴；
     * - 不带轻语：说这个姿态的 7 态台词（set_action → speak），按字数停留、张嘴。
     */
    fun forCue(cue: StageCue, theme: SoulThemeId, ttsSpeaking: Boolean): StageSay? {
        if (ttsSpeaking) return null
        val w = cue.whisper?.trim().orEmpty()
        return when {
            w.isEmpty() -> action(cue.action, theme).let { StageSay(it, stageWhisperHoldMs(it), voiced = true) }
            cue.motion == null && cue.action != StageAction.Alert -> StageSay(w, StageMood.REPLY_WHISPER_MS, voiced = false)
            else -> StageSay(w, DIRECTIVE_WHISPER_MS, voiced = true)
        }
    }

    /** 7 态台词（live2d.rs:134-240 Live2DAction::speech_for_theme）：舞台换姿态时说的那句。 */
    fun action(action: StageAction, theme: SoulThemeId): String {
        val i = when (action) {
            StageAction.Idle -> 0
            StageAction.Happy -> 1
            StageAction.Think -> 2
            StageAction.Focus -> 3
            StageAction.Butterfly -> 4
            StageAction.Alert -> 5
            StageAction.Sleepy -> 6
        }
        return actionLines(theme)[i]
    }

    /** 顺序：待机、开心、思考、专注、蝶讯、警觉、小憩。 */
    private fun actionLines(theme: SoulThemeId): List<String> = when (theme) {
        // 星穹液璃用 default_speech（live2d.rs:134-144）
        SoulThemeId.IonTide -> listOf(
            "我在。今天从哪一段接着做？",
            "又完成一步，裙摆上也亮了一颗星。",
            "等我把前后的记录放在一起看看。",
            "我先专心把这一步做好。",
            "月蝶停在指尖，等你递来下一句话。",
            "有个地方需要再确认一下。",
            "夜海安静下来了，晚安。",
        )
        SoulThemeId.Astral -> listOf(
            "星穹液璃已澄澈映照，随时听候调度。",
            "太好了，今天也一起稳稳推进吧。",
            "嗯……让我梳理一下记忆图谱里的线索。",
            "进入专注模式，六层核心指标实时盯守中。",
            "蓝紫晶蝶起翼——跨平台联邦信使待命！",
            "检测到异常波动，请留意体征与双核看护。",
            "夜色静谧……进入轻度休眠巡航。",
        )
        SoulThemeId.Starcat -> listOf(
            "午夜星穹已连线，异色双星轨静候你的指令。",
            "星辉在耳畔闪烁——今天也要一起愉快前行！",
            "喵……让我沿着星语星座梳理一下记忆线索。",
            "进入星穹专注态，六层核心遥测实时守望中。",
            "星光双轨共鸣——跨平台记忆信使正在传讯！",
            "星轨捕捉到异常波动，请留意体征与双核看护。",
            "午夜极光轻落……进入轻度星海小憩模式。",
        )
        SoulThemeId.Abyssal -> listOf(
            "深海极光水殿已点亮，大肥鱼随时待命！",
            "噗噜噗噜——今天也元气满满地一起探索吧！",
            "唔……让我沿着深海星潮翻找一下记忆贝壳。",
            "进入深潜专注姿态，六层体征指标实时盯守中。",
            "小蓝鲸起跃啦——泡泡信使正穿过星潮传讯！",
            "捕捉到洋流异常波动，请留意体征与双核看护。",
            "海潮轻轻拍打……进入午夜深海巡航小憩。",
        )
        SoulThemeId.Prism -> listOf(
            "玄曜棱镜核芯已锁定，零噪战术仪轨待命。",
            "指标全绿，按既定轨迹高效推进。",
            "正在交叉校验记忆拓扑与执行链路……",
            "翡翠棱镜聚焦态已激活，六层遥测实时监控中。",
            "战术信号脉冲已发出，跨端联邦链路同步中。",
            "信号橙告警触发，请立即核查体征与核心负载。",
            "进入低功耗静默值守模式，随时一键唤醒。",
        )
        SoulThemeId.Celadon -> listOf(
            "月白宣纸已铺展，青釉清辉伴你静心工作。",
            "清风拂过青瓷案头，今天也顺顺利利！",
            "且停笔思索片刻，梳理眼前脉络与记事。",
            "心澄如影青琉璃，全神贯注守望六层体征。",
            "青瓷玉蝶轻掠案头，灵讯畅通无阻！",
            "案头铃声微响，检测到指标波动，请留意。",
            "茶烟袅袅……暂歇片刻再启程。",
        )
        SoulThemeId.Sunlit -> listOf(
            "温室暖阳正落在活页手账上，今天想先从哪一页开始？",
            "花房微风正好，灵感像新芽一样冒出来啦！",
            "翻开燕尾书签记下的那一页，让我帮你理理思路。",
            "阳光静静洒在木桌边，六层状态已安稳守好。",
            "日光花房的信使振翅出发，跨端消息正在同步！",
            "温室风铃轻响，检测到指标有轻微波动，请查看。",
            "午后暖阳正好……泡杯花茶小憩一会儿吧。",
        )
        SoulThemeId.Astrolabe -> listOf(
            "黄铜浑天仪轨已完成校准，星穹坐标随时听候测绘。",
            "星轨合相，今天的一切运转皆如精密天文钟般顺畅。",
            "转动星盘刻度……正在推演记忆星图中的隐藏关联。",
            "天文台观测镜已锁定目标，六层核芯遥测持续记录中。",
            "香槟星金脉冲沿天球经纬扩散，联邦信使正在传讯。",
            "星象仪检测到轨道偏移，请留意系统体征告警。",
            "深靛天穹归于静谧……天文台切入夜间低速巡航。",
        )
        SoulThemeId.Dusk -> listOf(
            "黄昏电车的暖橘余晖照进书斋，随时陪你慢慢聊。",
            "暮色温柔，今天也把想做的事一件件稳稳收好吧。",
            "伴着窗外夕阳与微声波，让我替你理清思绪。",
            "书斋暖灯点亮，正为你安静盯守六层核心指标。",
            "落日金霞化作轻盈信使，正在同步跨端讯息。",
            "暖灯轻闪提醒：捕获到轻微波动，记得看一眼体征。",
            "晚霞渐入暮云……安心歇息片刻，我一直都在。",
        )
        SoulThemeId.P3rReload -> listOf(
            "午夜电青战术面板已就位，随时听候总攻击指令。",
            "全员同步率极佳，今天也一鼓作气突破目标。",
            "正在交叉检索记忆图谱与战术节点……",
            "冰电青专注态已锁定，六层核心体征全频监守中。",
            "绯红战术信标已触发，跨端联邦链路同步中。",
            "检测到高优先级波动信号，请立即核查体征与双核状态。",
            "午夜钟声渐缓……切入静默值守模式，随时一键唤醒。",
        )
        SoulThemeId.HorizonPorcelain -> listOf(
            "视界瓷白晴空已澄明展开，空间工作台随时待命。",
            "清澈通透的节奏正好，今天也一起稳稳推进。",
            "正在沿着星轨梳理记忆脉络与上下文关联……",
            "进入瓷白空间聚焦态，六层核心指标静谧守望中。",
            "光学信使沿轨道掠过，跨端联邦讯息同步中。",
            "轨道检测到异常波动，请留意体征与系统告警。",
            "日光渐柔……暂入低功耗静息巡航。",
        )
        SoulThemeId.HorizonVoid -> listOf(
            "事件视界深空环已校准，引力透镜静候你的指令。",
            "吸积盘流光平稳如常，今天的一切运转顺畅。",
            "沿着深空星环检索记忆奇点中的隐含线索……",
            "深空视界聚焦态已开启，六层遥测实时守望中。",
            "蓝移星环脉冲已发射，跨端联邦链路正在传讯。",
            "引力红移告警触发，请立即查看体征与双核看护。",
            "深空归于静谧……切入低功耗轨道巡航模式。",
        )
    }

    /** 旧热点摸头的台词（live2d.rs:1114-1125），按 pat_count % 3 轮换。只分鲸歌和其余。 */
    fun pat(theme: SoulThemeId): List<String> = if (theme == SoulThemeId.Abyssal) {
        listOf(
            "呀！呆毛要弹起来啦，再摸就要冒泡泡了！",
            "噗噜噗噜——大肥鱼元气满格，继续一起潜航！",
            "鲸尾都要摇成小螺旋桨啦……谢谢你的鼓励！",
        )
    } else {
        listOf(
            "唔……突然摸头会有点害羞的啦。",
            "头顶信号良好，今天也要一起加油！",
            "星辉有点发烫呢……收到你的鼓励啦。",
        )
    }

    /** 旧热点鬓边发饰（live2d.rs:1149、1154）。 */
    fun hairpin(theme: SoulThemeId): String =
        if (theme == SoulThemeId.Abyssal) "鲸鳍耳饰共鸣——深海小蓝鲸与气泡环跃动传讯！" else "蓝紫晶蝶发饰共鸣中——双螺旋群蝶正环绕传讯！"

    /**
     * 旧热点身体（live2d.rs:1166、1170）。有意和电脑端不同：原句后半是「点击底部姿态条或左下剧情连招即可互动 / 编舞」，
     * 手机舞台没有姿态条和剧情连招，照抄会让人去找不存在的按钮，所以只留前半句。
     */
    fun body(theme: SoulThemeId): String = if (theme == SoulThemeId.Abyssal) "鲸尾正在悠闲摇晃呢！" else "我在认真值守呢。"

    /** 摸头连击编舞三步的台词（live2d.rs:321-349 ChoreographyId::HeadPatCombo，每步 1.25 / 1.35 / 1.30 秒）。 */
    val HEAD_PAT_COMBO: List<StageTapLine> = listOf(
        StageTapLine(0f, "唔……突然摸头会有点害羞的啦。"),
        StageTapLine(1.25f, "星辉暖暖的……收到你的鼓励，继续加油！"),
        StageTapLine(2.6f, "好啦，重新整理心情，继续为你护航。"),
    )
}
