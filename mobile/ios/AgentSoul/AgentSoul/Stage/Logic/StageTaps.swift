import Foundation

/*
 * 灵境点按互动（D08）的纯逻辑：照安卓 ui/stage/StageTaps.kt 一比一翻译。热点表、连击计数、台词挑选。手势接线在渲染层。
 *
 * 电脑端单击立绘（native/agent-soul-desktop/src/live2d.rs:2973-3042，v2.6.1 @8dd2015）分三级，手机没有 SoulRig，用后两级：
 * 1. SoulRig 清单热点——手机没有；
 * 2. 舞台演员自己的热点（stage_ctrl.hit_test_and_interact → stage/micro_motion.rs:3043-3152）：
 *    命中就 pat_count + 1、按这一块的计数轮换轻语、头 / 脸颊红晕、演这一块的动作；
 * 3. 都没命中，退到旧热点（live2d.rs:1079-1175）：鬓边发饰、摸头（第 2 次起接「摸头连击」编舞）、身体。
 *
 * 连击和冷却照电脑端：没有连击时间窗（pat_count 只增不减）；没有冷却，每次单击都处理，新的轻语直接顶掉上一句。
 *
 * 和 Kotlin 不一样的地方：
 * - 安卓 ui/theme 的 SoulThemeId 定义在本文件（成员名小写开头、slug 照抄）。slug 就是 iOS 的 SoulPalette.id，
 *   用 StageTaps.themeOf(palette.id) 换成 SoulThemeId。DEFAULT → `default`，entries → allCases，fromSlug(_:)。
 * - Compose Offset 换成 StageOffset；object 改成无成员的 enum；常量小写开头（DEFAULT_PORTRAIT → defaultPortrait……）。
 * - headCenter 的两个重载用参数标签区分：headCenter(theme:)、headCenter(regions:)。
 * - 鲸歌 MicroRig（第二期）的 MicroHitRegion、MicroHitOutcome 先在本文件定义一份同名同字段的；第二期接演员时可挪走。
 * - 安卓 SoulStage.kt 里按主题选立绘的纯映射 stageAssetFor / stageAvatarAssetFor 也放在本文件末尾（StageTapsTest、
 *   CompanionPolicyTest 要测）；渲染层直接用，不要再定义一份。
 * - Long 一律 Int（毫秒）。
 */

// ———————————————————————— 主题 id（安卓 ui/theme/SoulPalette.kt 的 SoulThemeId） ————————————————————————

/// 主题（顺序同电脑端 ThemeId::ALL，也同 iOS 的 SoulPalette.all）。
enum SoulThemeId: CaseIterable {
    case abyssal
    case prism
    case astral
    case celadon
    case sunlit
    case astrolabe
    case dusk
    case starcat
    // 2.6 新增（theme.rs @5dad624 的 ThemeId::ALL 末尾三项）
    case p3rReload
    case horizonPorcelain
    case horizonVoid
    // v4.2.3–4.2.4 新增（theme.rs ThemeId::TideLetterR2，旗舰十二曜第 12 套）
    case tideLetterR2

    /// 电脑端默认主题是深海鲸歌。
    static let `default`: SoulThemeId = .abyssal

    /// 和 iOS SoulPalette.id 一致。
    var slug: String {
        switch self {
        case .abyssal: return "abyssal-biolume"
        case .prism: return "obsidian-prism"
        case .astral: return "spatial-astral-study"
        case .celadon: return "neo-celadon-editorial"
        case .sunlit: return "sunlit-conservatory"
        case .astrolabe: return "astrolabe-lattice"
        case .dusk: return "golden-dusk-study"
        case .starcat: return "gemini-starcat"
        case .p3rReload: return "p3r-reload"
        case .horizonPorcelain: return "horizon-porcelain"
        case .horizonVoid: return "horizon-void"
        case .tideLetterR2: return "tide-letter-r2"
        }
    }

    var displayName: String {
        switch self {
        case .abyssal: return "深海鲸歌 · Abyssal"
        case .prism: return "玄曜棱镜 · Prism"
        case .astral: return "星穹液璃 · Astral"
        case .celadon: return "天青宋韵 · Celadon"
        case .sunlit: return "白昼温室 · Sunlit"
        case .astrolabe: return "星象仪轨 · Astrolabe"
        case .dusk: return "暖暮书斋 · Dusk"
        case .starcat: return "Gemini 星语猫娘 · Starcat"
        case .p3rReload: return "午夜电青 · P3R Reload"
        case .horizonPorcelain: return "视界瓷白 · Horizon Porcelain"
        case .horizonVoid: return "事件视界 · Horizon Void"
        case .tideLetterR2: return "潮汐来信 · Tide R2"
        }
    }

    var shortLabel: String {
        switch self {
        case .abyssal: return "鲸歌"
        case .prism: return "棱镜"
        case .astral: return "星穹"
        case .celadon: return "天青"
        case .sunlit: return "温室"
        case .astrolabe: return "星象"
        case .dusk: return "暖暮"
        case .starcat: return "星语猫娘"
        case .p3rReload: return "P3R电青"
        case .horizonPorcelain: return "视界瓷白"
        case .horizonVoid: return "事件视界"
        case .tideLetterR2: return "潮汐来信"
        }
    }

    /// 认不出返回 nil。
    static func fromSlug(_ s: String?) -> SoulThemeId? {
        allCases.first { $0.slug == s }
    }
}

// ———————————————————————— 热点 ————————————————————————

/// 一块触控热点（micro_motion.rs:202-213 MicroHitRegion）。矩形是立绘归一化坐标 [x0, y0, x1, y1]，两端都算命中。
struct StageHitRegion: Equatable {
    let id: String
    let label: String
    let x0: Double
    let y0: Double
    let x1: Double
    let y1: Double
    let motionId: String?
    let whispers: [String]

    func contains(nx: Double, ny: Double) -> Bool {
        nx >= min(x0, x1) && nx <= max(x0, x1) && ny >= min(y0, y1) && ny <= max(y0, y1)
    }

    /// Kotlin copy(x0 =, y0 =, x1 =, y1 =)。
    func with(x0: Double, y0: Double, x1: Double, y1: Double) -> StageHitRegion {
        StageHitRegion(id: id, label: label, x0: x0, y0: y0, x1: x1, y1: y1, motionId: motionId, whispers: whispers)
    }
}

/// 鲸歌 MicroRig 演员的热区（安卓 microrig/MicroRigContainer.kt 的 MicroHitRegion，同名同字段；第二期接演员时可挪走）。
struct MicroHitRegion: Equatable {
    let id: String
    let label: String
    let x0: Double
    let y0: Double
    let x1: Double
    let y1: Double
    let motionId: String?
    let whispers: [String]

    init(id: String, label: String, x0: Double, y0: Double, x1: Double, y1: Double, motionId: String? = nil, whispers: [String] = []) {
        self.id = id
        self.label = label
        self.x0 = x0
        self.y0 = y0
        self.x1 = x1
        self.y1 = y1
        self.motionId = motionId
        self.whispers = whispers
    }

    /// 命中判断（先取 min / max，边界算命中）。
    func contains(nx: Double, ny: Double) -> Bool {
        nx >= min(x0, x1) && nx <= max(x0, x1) && ny >= min(y0, y1) && ny <= max(y0, y1)
    }
}

/// 鲸歌 MicroRig 演员点中热区的结果（安卓 microrig/MicroRigMotion.kt 的 MicroHitOutcome；whisper 是这次轮到的轻语原文）。
struct MicroHitOutcome: Equatable {
    let regionId: String
    let label: String
    let motionId: String?
    let whisper: String?
}

/// 电脑端旧热点（live2d.rs:243-248 HotspotZone）。
enum StageHotspot: CaseIterable {
    case headPat
    case hairpinButterfly
    case body
}

/// 一句轻语：点按后 atSec 秒显示（摸头连击是三句接着出）。
struct StageTapLine: Equatable {
    let atSec: Double
    let text: String
}

/// 一次单击的反应。
/// - regionId：命中的热点（演员热点的 id；旧热点是 legacy_head_pat / legacy_hairpin / legacy_body；摸头连击是 head_pat_combo）；
/// - motions：要演的小动作 id（StageMotions 认的那套）；dir：晃动先往哪边（±1）；
/// - blushSec：摸头 / 戳脸红晕的时长，0 表示不脸红；
/// - lines：轻语。
struct StageTapReaction: Equatable {
    let regionId: String
    let motions: [String]
    let dir: Double
    let blushSec: Double
    let lines: [StageTapLine]
}

/// 热点表、坐标换算、命中判断。
enum StageTaps {
    /// 单图微动立绘的默认热点（micro_motion.rs:285-319 default_portrait_hit_regions）。
    static let defaultPortrait: [StageHitRegion] = [
        StageHitRegion(
            id: "head_pat", label: "头顶轻抚", x0: 0.26, y0: 0.04, x1: 0.68, y1: 0.22, motionId: "shy_fidget",
            whispers: ["收到轻抚互动，微风与呼吸节律已共鸣。", "星潮轻拂发梢，随时听候调度。"]
        ),
        StageHitRegion(
            id: "hairpin_butterfly", label: "晶蝶发饰", x0: 0.68, y0: 0.05, x1: 0.88, y1: 0.24, motionId: "butterfly_twirl",
            whispers: ["银蝶发饰轻颤，流苏已随微风起舞。"]
        ),
        StageHitRegion(
            id: "cheek_poke", label: "轻戳脸颊", x0: 0.32, y0: 0.22, x1: 0.68, y1: 0.36, motionId: "wink_playful",
            whispers: ["视线已锁定，正在专注倾听。"]
        ),
        StageHitRegion(
            id: "shoulder_tap", label: "肩侧轻拍", x0: 0.20, y0: 0.36, x1: 0.80, y1: 0.68, motionId: "happy_cheer",
            whispers: ["状态满格，随时准备出发。"]
        ),
    ]

    /// 鲸歌 .microrig 的热点，矩形在它的 master 画布（896×1200）上（abyssal-biolume.microrig 清单的 hit_regions，顺序照抄）。
    static let abyssalRig: [StageHitRegion] = [
        StageHitRegion(
            id: "head_pat", label: "呆毛轻抚", x0: 0.30, y0: 0.01, x1: 0.62, y1: 0.14, motionId: "shy_fidget",
            whispers: ["呜哇，呆毛翘起来啦！深海信号满格！", "摸头充电完成，随时可以下潜巡航！"]
        ),
        StageHitRegion(
            id: "cheek_poke", label: "轻戳脸颊", x0: 0.34, y0: 0.14, x1: 0.56, y1: 0.25, motionId: "wink_playful",
            whispers: ["嘿嘿，找到你啦！今天要一起写什么代码？"]
        ),
        StageHitRegion(
            id: "whale_tail_tap", label: "轻触鲸尾", x0: 0.56, y0: 0.66, x1: 0.92, y1: 0.93, motionId: "happy_cheer",
            whispers: ["尾巴很敏感的啦！噗通溅起深海荧光浪花~"]
        ),
        StageHitRegion(
            id: "shoulder_tap", label: "肩侧轻拍", x0: 0.24, y0: 0.26, x1: 0.72, y1: 0.64, motionId: "wave_hello",
            whispers: ["DeepSeek 鲸歌核心就绪，随时待命！"]
        ),
    ]

    /// 星语猫娘 .microrig 的热点，矩形在 master 画布（896×1280）上（gemini-starcat.microrig 清单的 hit_regions，顺序照抄）。
    static let starcatRig: [StageHitRegion] = [
        StageHitRegion(
            id: "head_pat", label: "猫耳轻抚", x0: 0.3, y0: 0.03, x1: 0.7, y1: 0.16, motionId: "shy_fidget",
            whispers: ["喵呜~ 猫耳尖好痒，星轨信号瞬间拉满啦！", "被摸头了……今天也要一起观测双星轨喵！"]
        ),
        StageHitRegion(
            id: "cheek_poke", label: "轻戳脸颊", x0: 0.36, y0: 0.16, x1: 0.64, y1: 0.27, motionId: "shy_fidget",
            whispers: ["唔呀！突然戳脸颊犯规啦喵~", "异色瞳星光锁定你啦，今天想先做哪件事？"]
        ),
        StageHitRegion(
            id: "star_chest", label: "星徽轻点", x0: 0.34, y0: 0.27, x1: 0.66, y1: 0.56, motionId: "wave_hello",
            whispers: ["双星轨脉冲全速在线，星语猫娘随时待命！", "星盘已校准，随时可以出发哦喵~"]
        ),
        StageHitRegion(
            id: "tail_tap", label: "轻触星尾", x0: 0.54, y0: 0.62, x1: 0.9, y1: 0.88, motionId: "happy_cheer",
            whispers: ["呀！银河尾巴很敏感的啦，星尘都要抖出来咯~", "蹭蹭你的手背，星尾给你充点幸运值喵！"]
        ),
    ]

    /// 星语猫娘：手机立绘 stage/gemini-starcat.png（583×1280）就是 master（896×1280）左右各裁掉 156 像素，
    /// 所以只做 x 平移换算，超出的夹到 [0, 1]。
    static let starcatOnPortrait: [StageHitRegion] = StageTaps.starcatRig.map {
        StageTaps.remap($0, srcW: 896, srcH: 1280, dstW: 583, dstH: 1280, srcAx: 156, srcAy: 0, dstAx: 0, dstAy: 0, k: 1)
    }

    /// 鲸歌：手机立绘 stage/abyssal-biolume.png（768×1024）和 .microrig 的 master（896×1200）是同一角色的两种构图。
    /// 清单矩形照抄，但要换到手机这张图上才点得准——以双眼中点对齐（master (395.5, 203) ↔ 手机 (361.5, 145)），按 0.70 缩放。
    /// 等 MicroRig 接进舞台、显示 master 那张图时，直接用 abyssalRig。
    static let abyssalOnPortrait: [StageHitRegion] = StageTaps.abyssalRig.map {
        StageTaps.remap($0, srcW: 896, srcH: 1200, dstW: 768, dstH: 1024, srcAx: 395.5, srcAy: 203, dstAx: 361.5, dstAy: 145, k: 0.70)
    }

    /// 这个主题的舞台演员热点（第 2 级）。
    static func regionsFor(_ theme: SoulThemeId) -> [StageHitRegion] {
        switch theme {
        case .abyssal: return abyssalOnPortrait
        case .starcat: return starcatOnPortrait
        default: return defaultPortrait
        }
    }

    /// 主题 id → 主题；认几个别名，不认识的按默认主题（深海鲸歌，和外观设置的回退一致）。
    /// iOS 用 StageTaps.themeOf(SoulPalette.id)。
    static func themeOf(_ themeId: String) -> SoulThemeId {
        let s = ktTrim(themeId).lowercased()
        switch s {
        case "gemini_starcat", "starcat": return .starcat
        case "p3r_reload", "p3r": return .p3rReload
        case "tide_letter_r2", "tide-r2": return .tideLetterR2
        default: return SoulThemeId.fromSlug(s) ?? .default
        }
    }

    /// 画布上的点 → 立绘归一化坐标（立绘等比缩放、水平居中、脚底贴底，和舞台画的时候同一套，见 StageMesh.fit）。
    /// 坐标系 y 向下（和 SwiftUI 的点一致）。点在立绘矩形外返回 nil（电脑端这时只放粒子、不说话）。
    static func toPortraitUv(x: Double, y: Double, viewW: Double, viewH: Double, imgW: Double, imgH: Double) -> StageOffset? {
        if !(viewW > 0 && viewH > 0 && imgW > 0 && imgH > 0) { return nil }
        let f = StageMesh.fit(viewW: viewW, viewH: viewH, imgW: imgW, imgH: imgH)
        let nx = (x - f.left) / f.width
        let ny = (y - f.top) / f.height
        return (nx >= 0 && nx <= 1 && ny >= 0 && ny <= 1) ? StageOffset(nx, ny) : nil
    }

    /// 第 2 级命中：按表的顺序找第一块包含这一点的（micro_motion.rs:3043-3058）。
    static func hitRegion(regions: [StageHitRegion], nx: Double, ny: Double) -> StageHitRegion? {
        if !nx.isFinite || !ny.isFinite { return nil }
        return regions.first { $0.contains(nx: nx, ny: ny) }
    }

    /// 第 3 级命中：旧热点（live2d.rs:1079-1094 原样）。
    static func hitLegacy(nx: Double, ny: Double) -> StageHotspot? {
        if !(nx >= 0.10 && nx <= 0.90) || !(ny >= 0.02 && ny <= 0.98) { return nil }
        // 左右鬓发饰（经典左鬓、墨曜蝶影右鬓蓝紫晶蝶发饰）
        if (nx >= 0.14 && nx <= 0.43 && ny >= 0.15 && ny <= 0.34) || (nx >= 0.56 && nx <= 0.72 && ny >= 0.06 && ny <= 0.22) {
            return .hairpinButterfly
        }
        if ny < 0.27 && nx >= 0.24 && nx <= 0.76 { return .headPat }
        return .body
    }

    /// 读屏用户点不准：双击舞台就当摸头，点这个主题 head_pat 那一块的中心。
    static func headCenter(theme: SoulThemeId) -> StageOffset {
        guard let r = regionsFor(theme).first(where: { $0.id == "head_pat" }) else { return StageOffset(0.5, 0.12) }
        return StageOffset((r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2)
    }

    /// 同上，鲸歌 MicroRig 在台上时用演员自己的热点表（actor.hitRegions）；没有 head_pat 返回 nil。
    static func headCenter(regions: [MicroHitRegion]) -> StageOffset? {
        guard let r = regions.first(where: { $0.id == "head_pat" }) else { return nil }
        return StageOffset((r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2)
    }

    /// 把画布（srcW×srcH）上的矩形换到立绘（dstW×dstH）上：像素坐标锚点对齐后按 k 缩放，再归一化、夹到 [0, 1]。
    private static func remap(
        _ r: StageHitRegion,
        srcW: Double,
        srcH: Double,
        dstW: Double,
        dstH: Double,
        srcAx: Double,
        srcAy: Double,
        dstAx: Double,
        dstAy: Double,
        k: Double
    ) -> StageHitRegion {
        func mx(_ n: Double) -> Double { stageClamp((dstAx + k * (n * srcW - srcAx)) / dstW, 0, 1) }
        func my(_ n: Double) -> Double { stageClamp((dstAy + k * (n * srcH - srcAy)) / dstH, 0, 1) }
        return r.with(x0: mx(r.x0), y0: my(r.y0), x1: mx(r.x1), y1: my(r.y1))
    }
}

/// 点按计数：电脑端 Live2DState 的 pat_count、butterfly_count（只增不减）和舞台演员每块热点的 hit_counters。
/// 手机舞台换主题时新建一个（pat_count 也跟着清零，影响只是连击晚一下）。
final class StageTapState {
    /// 摸头计数（live2d.rs:578）。
    private(set) var patCount = 0

    /// 点发饰计数（live2d.rs:579）。
    private(set) var butterflyCount = 0

    private var hitCounts: [String: Int] = [:]

    init() {}

    /// 单击立绘归一化坐标 (nx, ny)。没有反应（点在立绘四周空白处）返回 nil。
    func tap(nx: Double, ny: Double, theme: SoulThemeId) -> StageTapReaction? {
        if !nx.isFinite || !ny.isFinite { return nil }
        if let r = StageTaps.hitRegion(regions: StageTaps.regionsFor(theme), nx: nx, ny: ny) { return onRegion(r) }
        return tapLegacy(nx: nx, ny: ny, theme: theme)
    }

    /// 鲸歌 MicroRig 在台上时的单击：第 2 级交给演员自己的热点（interact 就是 actor.interact：它当场演了动作、记了红晕、
    /// 轮换了轻语），没点中再退到旧热点。返回的反应里演员热点那一种不带动作和红晕（演员已经演了），只带轻语；
    /// 旧热点照常带动作，舞台交给演员去演。
    func tapWithActor(
        nx: Double,
        ny: Double,
        theme: SoulThemeId,
        interact: (Double, Double) -> MicroHitOutcome?
    ) -> StageTapReaction? {
        if !nx.isFinite || !ny.isFinite { return nil }
        if let hit = interact(nx, ny) {
            patCount += 1 // live2d.rs:3011：演员热点也算一次摸头计数
            var lines: [StageTapLine] = []
            if let w = hit.whisper, !ktIsBlank(w) { lines.append(StageTapLine(atSec: 0, text: w)) }
            return StageTapReaction(regionId: hit.regionId, motions: [], dir: 1, blushSec: 0, lines: lines)
        }
        return tapLegacy(nx: nx, ny: ny, theme: theme)
    }

    /// 第 3 级：旧热点（live2d.rs:1079-1175）。
    private func tapLegacy(nx: Double, ny: Double, theme: SoulThemeId) -> StageTapReaction? {
        guard let spot = StageTaps.hitLegacy(nx: nx, ny: ny) else { return nil }
        switch spot {
        case .headPat:
            return onHeadPat(theme)
        case .hairpinButterfly:
            butterflyCount += 1
            // live2d.rs:1134-1156：发饰共鸣，身子往回一缩
            return StageTapReaction(
                regionId: "legacy_hairpin", motions: ["butterfly_twirl"], dir: -1, blushSec: 0,
                lines: [StageTapLine(atSec: 0, text: StageLines.hairpin(theme))]
            )
        case .body:
            return StageTapReaction(
                regionId: "legacy_body", motions: ["body_sway"], dir: 1, blushSec: 0,
                lines: [StageTapLine(atSec: 0, text: StageLines.body(theme))]
            )
        }
    }

    /// 第 2 级：演员热点（micro_motion.rs:3060-3152 + live2d.rs:3010-3023）。
    private func onRegion(_ region: StageHitRegion) -> StageTapReaction {
        let prev = hitCounts[region.id] ?? 0
        let count = prev < Int.max ? prev + 1 : prev
        hitCounts[region.id] = count
        patCount += 1
        let whisper: String? = region.whispers.isEmpty ? nil : region.whispers[(count - 1) % region.whispers.count]
        let id = region.id.lowercased()
        let head = id.contains("head_pat") || id == "head"
        let cheek = !head && (id.contains("cheek") || id.contains("face"))
        let blushSec: Double
        if head {
            blushSec = 2.8
        } else if cheek {
            blushSec = 2.0
        } else {
            blushSec = 0
        }
        return StageTapReaction(
            regionId: region.id,
            motions: [region.motionId ?? "interact_pulse"],
            // 身体弹簧的冲量方向：摸头往右、戳脸往左（micro_motion.rs:3086、3104）
            dir: cheek ? -1 : 1,
            // 摸头 2.8 秒、戳脸 2 秒红晕（micro_motion.rs:3074、3093；live2d.rs:3013-3015 blush_alpha = 1）
            blushSec: blushSec,
            lines: whisper.map { [StageTapLine(atSec: 0, text: $0)] } ?? []
        )
    }

    /// 第 3 级摸头（live2d.rs:1098-1133）：台词按 pat_count 轮换；pat_count ≥ 2 接摸头连击。
    private func onHeadPat(_ theme: SoulThemeId) -> StageTapReaction {
        patCount += 1
        let dir: Double = patCount % 2 == 0 ? 1 : -1
        if patCount >= 2 {
            // 连击编舞第一步的台词立刻顶掉这一句（live2d.rs:1127-1131、1199-1200），所以直接说编舞那三句
            return StageTapReaction(
                regionId: "head_pat_combo", motions: ["shy_fidget", "happy_cheer"], dir: dir, blushSec: 2.8,
                lines: StageLines.headPatCombo
            )
        }
        let lines = StageLines.pat(theme)
        return StageTapReaction(
            regionId: "legacy_head_pat", motions: ["shy_fidget"], dir: dir, blushSec: 2.8,
            lines: [StageTapLine(atSec: 0, text: lines[patCount % lines.count])]
        )
    }
}

/// 舞台要说的一句：text、停留 holdMs 毫秒，voiced 表示嘴要跟着动
/// （电脑端 speak() 会推高 talk_until，show_bubble_silent 不会，live2d.rs:1053-1065）。
struct StageSay: Equatable {
    let text: String
    let holdMs: Int
    let voiced: Bool
}

/// 台词表，逐字照抄电脑端 live2d.rs。
enum StageLines {
    /// 导演自己带的轻语停多久（电脑端 show_bubble_silent(w, 4.4)，main.rs:8218-8221；目前只有待拍板会带）。
    static let directiveWhisperMs = 4400

    /// 一条导演指令在舞台气泡里说什么（电脑端 main.rs:8213-8223、8251-8255）：
    /// - 正在朗读：不冒（有意和电脑端不同：朗读时整条都不冒，免得字幕和语音抢）；
    /// - 回复轻语（whisper 非空、motion 为 nil、action 不是 .alert）：停 StageMood.replyWhisperMs，不张嘴；
    /// - 其余带轻语的（待拍板，action = .alert）：停 directiveWhisperMs，算张嘴；
    /// - 不带轻语：说这个姿态的 7 态台词，按字数停留、张嘴。
    static func forCue(cue: StageCue, theme: SoulThemeId, ttsSpeaking: Bool) -> StageSay? {
        if ttsSpeaking { return nil }
        let w = cue.whisper.map(ktTrim) ?? ""
        if w.isEmpty {
            let line = action(cue.action, theme: theme)
            return StageSay(text: line, holdMs: stageWhisperHoldMs(line), voiced: true)
        }
        if cue.motion == nil && cue.action != .alert {
            return StageSay(text: w, holdMs: StageMood.replyWhisperMs, voiced: false)
        }
        return StageSay(text: w, holdMs: directiveWhisperMs, voiced: true)
    }

    /// 7 态台词（live2d.rs:134-240 Live2DAction::speech_for_theme）：舞台换姿态时说的那句。
    static func action(_ action: StageAction, theme: SoulThemeId) -> String {
        let i: Int
        switch action {
        case .idle: i = 0
        case .happy: i = 1
        case .think: i = 2
        case .focus: i = 3
        case .butterfly: i = 4
        case .alert: i = 5
        case .sleepy: i = 6
        }
        return actionLines(theme)[i]
    }

    /// 顺序：待机、开心、思考、专注、蝶讯、警觉、小憩。
    private static func actionLines(_ theme: SoulThemeId) -> [String] {
        switch theme {
        // 星穹液璃用 default_speech（live2d.rs:134-144）
        case .astral:
            return [
                "星穹液璃已澄澈映照，随时听候调度。",
                "太好了，今天也一起稳稳推进吧。",
                "嗯……让我梳理一下记忆图谱里的线索。",
                "进入专注模式，六层核心指标实时盯守中。",
                "蓝紫晶蝶起翼——跨平台联邦信使待命！",
                "检测到异常波动，请留意体征与双核看护。",
                "夜色静谧……进入轻度休眠巡航。",
            ]
        case .starcat:
            return [
                "午夜星穹已连线，异色双星轨静候你的指令。",
                "星辉在耳畔闪烁——今天也要一起愉快前行！",
                "喵……让我沿着星语星座梳理一下记忆线索。",
                "进入星穹专注态，六层核心遥测实时守望中。",
                "星光双轨共鸣——跨平台记忆信使正在传讯！",
                "星轨捕捉到异常波动，请留意体征与双核看护。",
                "午夜极光轻落……进入轻度星海小憩模式。",
            ]
        case .abyssal:
            return [
                "深海极光水殿已点亮，大肥鱼随时待命！",
                "噗噜噗噜——今天也元气满满地一起探索吧！",
                "唔……让我沿着深海星潮翻找一下记忆贝壳。",
                "进入深潜专注姿态，六层体征指标实时盯守中。",
                "小蓝鲸起跃啦——泡泡信使正穿过星潮传讯！",
                "捕捉到洋流异常波动，请留意体征与双核看护。",
                "海潮轻轻拍打……进入午夜深海巡航小憩。",
            ]
        case .prism:
            return [
                "玄曜棱镜核芯已锁定，零噪战术仪轨待命。",
                "指标全绿，按既定轨迹高效推进。",
                "正在交叉校验记忆拓扑与执行链路……",
                "翡翠棱镜聚焦态已激活，六层遥测实时监控中。",
                "战术信号脉冲已发出，跨端联邦链路同步中。",
                "信号橙告警触发，请立即核查体征与核心负载。",
                "进入低功耗静默值守模式，随时一键唤醒。",
            ]
        case .celadon:
            return [
                "月白宣纸已铺展，青釉清辉伴你静心工作。",
                "清风拂过青瓷案头，今天也顺顺利利！",
                "且停笔思索片刻，梳理眼前脉络与记事。",
                "心澄如影青琉璃，全神贯注守望六层体征。",
                "青瓷玉蝶轻掠案头，灵讯畅通无阻！",
                "案头铃声微响，检测到指标波动，请留意。",
                "茶烟袅袅……暂歇片刻再启程。",
            ]
        case .sunlit:
            return [
                "温室暖阳正落在活页手账上，今天想先从哪一页开始？",
                "花房微风正好，灵感像新芽一样冒出来啦！",
                "翻开燕尾书签记下的那一页，让我帮你理理思路。",
                "阳光静静洒在木桌边，六层状态已安稳守好。",
                "日光花房的信使振翅出发，跨端消息正在同步！",
                "温室风铃轻响，检测到指标有轻微波动，请查看。",
                "午后暖阳正好……泡杯花茶小憩一会儿吧。",
            ]
        case .astrolabe:
            return [
                "黄铜浑天仪轨已完成校准，星穹坐标随时听候测绘。",
                "星轨合相，今天的一切运转皆如精密天文钟般顺畅。",
                "转动星盘刻度……正在推演记忆星图中的隐藏关联。",
                "天文台观测镜已锁定目标，六层核芯遥测持续记录中。",
                "香槟星金脉冲沿天球经纬扩散，联邦信使正在传讯。",
                "星象仪检测到轨道偏移，请留意系统体征告警。",
                "深靛天穹归于静谧……天文台切入夜间低速巡航。",
            ]
        case .dusk:
            return [
                "黄昏电车的暖橘余晖照进书斋，随时陪你慢慢聊。",
                "暮色温柔，今天也把想做的事一件件稳稳收好吧。",
                "伴着窗外夕阳与微声波，让我替你理清思绪。",
                "书斋暖灯点亮，正为你安静盯守六层核心指标。",
                "落日金霞化作轻盈信使，正在同步跨端讯息。",
                "暖灯轻闪提醒：捕获到轻微波动，记得看一眼体征。",
                "晚霞渐入暮云……安心歇息片刻，我一直都在。",
            ]
        case .p3rReload:
            return [
                "午夜电青战术面板已就位，随时听候总攻击指令。",
                "全员同步率极佳，今天也一鼓作气突破目标。",
                "正在交叉检索记忆图谱与战术节点……",
                "冰电青专注态已锁定，六层核心体征全频监守中。",
                "绯红战术信标已触发，跨端联邦链路同步中。",
                "检测到高优先级波动信号，请立即核查体征与双核状态。",
                "午夜钟声渐缓……切入静默值守模式，随时一键唤醒。",
            ]
        case .horizonPorcelain:
            return [
                "视界瓷白晴空已澄明展开，空间工作台随时待命。",
                "清澈通透的节奏正好，今天也一起稳稳推进。",
                "正在沿着星轨梳理记忆脉络与上下文关联……",
                "进入瓷白空间聚焦态，六层核心指标静谧守望中。",
                "光学信使沿轨道掠过，跨端联邦讯息同步中。",
                "轨道检测到异常波动，请留意体征与系统告警。",
                "日光渐柔……暂入低功耗静息巡航。",
            ]
        case .horizonVoid:
            return [
                "事件视界深空环已校准，引力透镜静候你的指令。",
                "吸积盘流光平稳如常，今天的一切运转顺畅。",
                "沿着深空星环检索记忆奇点中的隐含线索……",
                "深空视界聚焦态已开启，六层遥测实时守望中。",
                "蓝移星环脉冲已发射，跨端联邦链路正在传讯。",
                "引力红移告警触发，请立即查看体征与双核看护。",
                "深空归于静谧……切入低功耗轨道巡航模式。",
            ]
        // v4.2.3：live2d.rs:239-247 @v4.2.4-preview.1
        case .tideLetterR2:
            return [
                "海岸邮局信笺已铺好，克莱因蓝刻度线静候来信。",
                "今天的潮汐与航线都恰到好处，邮戳落印清朗。",
                "正在翻阅信纸档案与海图航线，核对线索……",
                "海岸邮局专注态已开启，六层核心指标安静守望。",
                "潮汐信笺正在跨端投递，联邦航线顺畅同步中。",
                "海面观测到异常告警信号，请留意体征与系统状态。",
                "潮水渐退、灯塔微明……暂入低功耗静息巡航。",
            ]
        }
    }

    /// 旧热点摸头的台词（live2d.rs:1114-1125），按 pat_count % 3 轮换。只分鲸歌和其余。
    static func pat(_ theme: SoulThemeId) -> [String] {
        if theme == .abyssal {
            return [
                "呀！呆毛要弹起来啦，再摸就要冒泡泡了！",
                "噗噜噗噜——大肥鱼元气满格，继续一起潜航！",
                "鲸尾都要摇成小螺旋桨啦……谢谢你的鼓励！",
            ]
        }
        return [
            "唔……突然摸头会有点害羞的啦。",
            "头顶信号良好，今天也要一起加油！",
            "星辉有点发烫呢……收到你的鼓励啦。",
        ]
    }

    /// 旧热点鬓边发饰（live2d.rs:1149、1154）。
    static func hairpin(_ theme: SoulThemeId) -> String {
        theme == .abyssal ? "鲸鳍耳饰共鸣——深海小蓝鲸与气泡环跃动传讯！" : "蓝紫晶蝶发饰共鸣中——双螺旋群蝶正环绕传讯！"
    }

    /// 旧热点身体（live2d.rs:1166、1170）。有意和电脑端不同：手机舞台没有姿态条和剧情连招，只留前半句。
    static func body(_ theme: SoulThemeId) -> String {
        theme == .abyssal ? "鲸尾正在悠闲摇晃呢！" : "我在认真值守呢。"
    }

    /// 摸头连击编舞三步的台词（live2d.rs:321-349 ChoreographyId::HeadPatCombo，每步 1.25 / 1.35 / 1.30 秒）。
    static let headPatCombo: [StageTapLine] = [
        StageTapLine(atSec: 0, text: "唔……突然摸头会有点害羞的啦。"),
        StageTapLine(atSec: 1.25, text: "星辉暖暖的……收到你的鼓励，继续加油！"),
        StageTapLine(atSec: 2.6, text: "好啦，重新整理心情，继续为你护航。"),
    ]
}

// ———————————————————————— 按主题选立绘（安卓 SoulStage.kt 里的纯映射） ————————————————————————

/// 单图立绘资源名（安卓 assets/stage/ 下的文件名，带 "stage/" 前缀）。渲染层按这个名字去包里找图。
private let stageAbyssalAsset = "stage/abyssal-biolume.png"
private let stageStarcatAsset = "stage/gemini-starcat.png"
private let stageP3rAsset = "stage/p3r-deepseek-whale.png"

/// 主题 id → 单图立绘资源。鲸歌主题台上优先是 MicroRig（第二期），加载失败才用这张。
func stageAssetFor(_ themeId: String) -> String {
    stageAssetFor(theme: StageTaps.themeOf(themeId))
}

/// 同上，按主题。
func stageAssetFor(theme: SoulThemeId) -> String {
    switch theme {
    case .starcat: return stageStarcatAsset
    // P3R：电脑端找不到专属立绘，落到 Web 头像 avatars/deepseek-whale/base.png
    case .p3rReload: return stageP3rAsset
    default: return stageAbyssalAsset
    }
}

/// 头像（对话页伴随条）从哪张图里裁：鲸歌主题用 deepseek-whale（和 MicroRig 主立绘是同一张画），其余同 stageAssetFor。
func stageAvatarAssetFor(_ themeId: String) -> String {
    let t = StageTaps.themeOf(themeId)
    switch t {
    case .abyssal: return stageP3rAsset
    default: return stageAssetFor(theme: t)
    }
}
