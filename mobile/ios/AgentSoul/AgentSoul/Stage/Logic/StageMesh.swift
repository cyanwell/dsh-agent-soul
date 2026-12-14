import Foundation

/*
 * 灵境舞台的网格形变和小动作：照安卓 ui/stage/StageMesh.kt 一比一翻译（纯逻辑，不碰 UIKit / SwiftUI / SpriteKit）。
 *
 * 出处：电脑端 native/agent-soul-desktop/src/stage/micro_motion.rs（v2.6.1 @8dd2015）的 MicroMotionActor::step：
 * - 主网格形变（呼吸、视差、头部侧倾、底边钉死、边缘衰减）：2548-2632 行；常数是 50-52、66-77 行的默认值；
 * - 情绪点头：2415-2417、2559-2563 行；小动作的头部晃动：2569-2574 行；整身上弹：2556-2557、2624 行；
 * - 红晕：2506-2538 行（情绪调制、摸头计时、动作计时三路取最大，再平滑）；动作附带的红晕：2960-3041 行 trigger_motion。
 *
 * 和 Kotlin 不一样的地方（只是语言写法）：
 * - Compose 的 Offset 换成本文件的 StageOffset（x、y）。坐标系照安卓：立绘像素，+x 向右、+y 向下（SpriteKit 要自己翻 y）。
 * - Float 一律 Double；常量小写开头（GRID_COLS → gridCols，ZERO → zero，NONE → none）。
 * - StageMeshOverlay 的 operator plus / times 是 Swift 的 + / *。
 * - object StageMesh / StageMotions 是无成员的 enum（只有静态成员）。
 * - StageMotionPlayer 里 Running.releaseAt 的 Float.NaN 用 nil 表示。
 */

/// 二维点（替代 Compose Offset）。
struct StageOffset: Equatable {
    let x: Double
    let y: Double

    init(_ x: Double, _ y: Double) {
        self.x = x
        self.y = y
    }

    static let zero = StageOffset(0, 0)
}

/// 叠加位移，单位是立绘像素（和立绘宽高同一套），在 StageMesh.displace 里按部位加权：
/// - headDx、headDy：头部平移，乘头部权重（v < 0.10 全量，到 0.36 平滑降到 0）；
/// - tilt：头部侧倾，v = 0 处为全量，往下线性减到脖子（v = 0.34）为 0；
/// - bodyDx、bodyDy：整身平移；底边照样钉死，所以是「身子动、脚不动」。
struct StageMeshOverlay: Equatable {
    let headDx: Double
    let headDy: Double
    let tilt: Double
    let bodyDx: Double
    let bodyDy: Double

    init(headDx: Double = 0, headDy: Double = 0, tilt: Double = 0, bodyDx: Double = 0, bodyDy: Double = 0) {
        self.headDx = headDx
        self.headDy = headDy
        self.tilt = tilt
        self.bodyDx = bodyDx
        self.bodyDy = bodyDy
    }

    static let zero = StageMeshOverlay()

    static func + (a: StageMeshOverlay, o: StageMeshOverlay) -> StageMeshOverlay {
        StageMeshOverlay(
            headDx: a.headDx + o.headDx,
            headDy: a.headDy + o.headDy,
            tilt: a.tilt + o.tilt,
            bodyDx: a.bodyDx + o.bodyDx,
            bodyDy: a.bodyDy + o.bodyDy
        )
    }

    static func * (a: StageMeshOverlay, k: Double) -> StageMeshOverlay {
        StageMeshOverlay(headDx: a.headDx * k, headDy: a.headDy * k, tilt: a.tilt * k, bodyDx: a.bodyDx * k, bodyDy: a.bodyDy * k)
    }
}

/// 立绘在画布里的摆放：等比缩放、水平居中、脚底贴底（电脑端 stage/mod.rs 的 compute_grounded_contain_rect，bottom_reserve = 0）。
struct StagePortraitFit: Equatable {
    let left: Double
    let top: Double
    let scale: Double
    let width: Double
    let height: Double
}

/// 单图立绘的网格形变（micro_motion.rs:2548-2632）。
enum StageMesh {
    /// 网格 12 列 × 16 行（micro_motion.rs:50-52）。顶点数 (12 + 1) × (16 + 1)。
    static let gridCols = 12
    static let gridRows = 16

    // 下面几个照 micro_motion.rs:66-77 的默认值
    static let breathAmpY: Double = 0.0052
    static let breathAmpX: Double = 0.0065
    static let breathPeriodSec: Double = 3.8
    static let parallaxPxX: Double = 13.5
    static let parallaxPxY: Double = 8.5

    /// 底部羽化：最下面 8.5% 渐隐（电脑端 feather_uv 0.085）。
    static let featherUv: Double = 0.085

    /// 把 imgW×imgH 的立绘放进 viewW×viewH 的画布：等比缩放、水平居中、脚底贴底。
    static func fit(viewW: Double, viewH: Double, imgW: Double, imgH: Double) -> StagePortraitFit {
        let fit = min(viewW / imgW, viewH / imgH)
        let dw = imgW * fit
        let dh = imgH * fit
        return StagePortraitFit(left: (viewW - dw) / 2, top: viewH - dh, scale: fit, width: dw, height: dh)
    }

    /// 立绘上一点的位移（立绘像素，还没乘缩放）。u、v 是立绘归一化坐标（v 向下），可以是任意点，不限网格顶点。
    /// - cw、ch：立绘宽高（像素）；
    /// - breathPhase：呼吸相位（弧度，0..2π）；
    /// - gazeX、gazeY：平滑后的视线，+x 向右、+y 向上，大致在 [-1, 1]；
    /// - scale：动效系数，Full 1、Reduced 0.35、Off 0；
    /// - overlay：叠加位移（调用方已乘动效系数）。
    static func displace(
        u: Double,
        v: Double,
        cw: Double,
        ch: Double,
        breathPhase: Double,
        gazeX: Double,
        gazeY: Double,
        scale: Double,
        overlay: StageMeshOverlay = .zero
    ) -> StageOffset {
        // 非对称胸廓呼吸波形（吸气快、呼气慢），乘动效系数
        let raw = sin(breathPhase - 0.24 * sin(breathPhase))
        let breath = raw * scale
        let pxX = parallaxPxX * scale
        let pxY = parallaxPxY * scale
        // 底边 v ∈ [0.86, 1] 平滑钉死，立绘落地不漂
        let pinBottom = 1 - smoothstep(e0: 0.86, e1: 1, x: v)
        // 胸肩呼吸纵向包络（峰值在 v = 0.34）
        let dvChest = (v - 0.34) / 0.19
        let chestVEnv = exp(-dvChest * dvChest)
        // 头部权重：v < 0.10 全量，到 0.36 平滑降到 0
        let headEnv = 1 - smoothstep(e0: 0.10, e1: 0.36, x: v)
        // 胸廓横向包络（中心 u = 0.49，略带侧身）
        let duChest = (u - 0.49) / 0.28
        let chestW = chestVEnv * exp(-duChest * duChest)
        // 四周边缘衰减，视差不拉扯画布外框
        let borderSoft = 0.45 + 0.55 * sqrt(stageClamp(4 * u * (1 - u), 0, 1))
        let dxBreath = (u - 0.49) * cw * breathAmpX * chestW * breath
        let dyBreath = -ch * breathAmpY * (0.78 * chestW + 0.32 * headEnv) * breath
        // 2.5D 伪深度视差
        let depthFocus = (0.35 + 0.65 * (1 - min(hypot(u - 0.5, (v - 0.28) * 0.8), 1))) * borderSoft
        let dxPar = gazeX * 0.65 * pxX * depthFocus
        let dyPar = -gazeY * 0.65 * pxY * depthFocus
        // 头部随视线侧倾：离脖子越高偏得越多
        let neck = max(0.34 - v, 0)
        let headTilt = neck * gazeX * (cw * 0.008) * borderSoft * scale
        // 叠加位移放在最后加：全为 0 时加的是 +0，不改变前面的和
        let ox = overlay.headDx * headEnv + overlay.tilt * (neck / 0.34) * borderSoft + overlay.bodyDx
        let oy = overlay.headDy * headEnv + overlay.bodyDy
        return StageOffset((dxBreath + dxPar + headTilt + ox) * pinBottom, (dyBreath + dyPar + oy) * pinBottom)
    }

    static func smoothstep(e0: Double, e1: Double, x: Double) -> Double {
        let t = stageClamp((x - e0) / (e1 - e0), 0, 1)
        return t * t * (3 - 2 * t)
    }
}

/// 单图能近似的小动作：电脑端的 3D / 分层动作在网格层面的替身。durationSec 都 ≤ 1.5 秒，结束时位移回到 0。
enum StageMotionKind: CaseIterable {
    /// think_chin：头微侧、视线上抬。
    case think
    /// wave_hello / happy_cheer：轻快上弹两下。
    case hop
    /// heart_hands / shy_fidget / wink_playful：左右轻晃（红晕另记）。
    case sway
    /// point_explain：头往前点一下。
    case point
    /// 警觉（指令的 action 是 Alert）：快速小幅抖一下。
    case shake
    /// butterfly_twirl（点发饰）：发饰轻颤，头部快速小晃。
    case twirl
    /// 点身体（电脑端旧热点 Body）：身子轻晃、小弹一下。
    case bodySway

    var durationSec: Double {
        switch self {
        case .think: return 1.5
        case .hop: return 0.7
        case .sway: return 1.4
        case .point: return 0.6
        case .shake: return 0.5
        case .twirl: return 1.0
        case .bodySway: return 1.2
        }
    }
}

/// 小动作某一时刻的样子：叠加位移（立绘像素，没乘动效系数）和额外的视线偏置（+y 向上）。
struct StageMotionSample: Equatable {
    let overlay: StageMeshOverlay
    let gazeX: Double
    let gazeY: Double

    init(overlay: StageMeshOverlay, gazeX: Double = 0, gazeY: Double = 0) {
        self.overlay = overlay
        self.gazeX = gazeX
        self.gazeY = gazeY
    }

    /// Kotlin StageMotionSample.NONE。用的时候写全 `StageMotionSample.none`，别在可选值的上下文里写 `.none`。
    static let none = StageMotionSample(overlay: .zero)
}

/// 动作 id → 小动作；动作附带的红晕。动作 id 照电脑端（affective.rs、micro_motion.rs:2960-3041）。
enum StageMotions {
    private static let hopSec: Double = 0.35

    private static func norm(_ motionId: String?) -> String {
        guard let m = motionId else { return "" }
        return ktTrim(m).lowercased()
    }

    /// 动作 id → 小动作；回正指令和不认识的 id 返回 nil（契约：舞台不认识的就不演）。
    static func kindOf(_ motionId: String?) -> StageMotionKind? {
        switch norm(motionId) {
        case "think_chin", "think", "think_curious": return .think
        case "wave_hello", "happy_cheer", "happy", "bow_greet": return .hop
        case "heart_hands", "shy_fidget", "shy", "wink_playful", "wink", "head_pat", "cheek_poke": return .sway
        case "point_explain": return .point
        case "alert", "alert_spark": return .shake
        case "butterfly_twirl", "butterfly": return .twirl
        case "body_sway": return .bodySway
        default: return nil
        }
    }

    /// 回正：free_idle（电脑端进入静谧时下发），以及 micro_motion.rs:2953 认的 idle / reset。
    static func isReset(_ motionId: String?) -> Bool {
        ["free_idle", "idle", "reset"].contains(norm(motionId))
    }

    /// 动作附带的「摸头红晕」秒数（micro_motion.rs:2971-2974：shy_fidget → pat_blush_timer 2.8）。
    static func patBlushSec(_ motionId: String?) -> Double {
        switch norm(motionId) {
        case "shy_fidget", "shy": return 2.8
        default: return 0
        }
    }

    /// 动作附带的「动作红晕」秒数（happy_cheer / wave_hello 1.8；wink_playful 1.5；手机按「比心 → 红晕」给 heart_hands 1.8）。
    static func actionBlushSec(_ motionId: String?) -> Double {
        switch norm(motionId) {
        case "happy_cheer", "happy", "wave_hello", "heart_hands": return 1.8
        case "wink_playful", "wink": return 1.5
        default: return 0
        }
    }

    /// 动作开始后 t 秒的样子；dir = ±1 决定先往哪边。t 超出时长返回 StageMotionSample.none。
    static func sample(kind: StageMotionKind, t: Double, cw: Double, ch: Double, dir: Double = 1) -> StageMotionSample {
        if !(t >= 0) || t >= kind.durationSec { return StageMotionSample.none }
        let s: Double = dir < 0 ? -1 : 1
        let tau = 2 * Double.pi
        switch kind {
        case .think:
            let env = StageMesh.smoothstep(e0: 0, e1: 0.3, x: t) * (1 - StageMesh.smoothstep(e0: 0.9, e1: 1.5, x: t))
            return StageMotionSample(overlay: StageMeshOverlay(tilt: -s * cw * 0.006 * env), gazeY: 0.35 * env)
        case .hop:
            let h = t < hopSec ? sin(Double.pi * t / hopSec) : 0.6 * sin(Double.pi * (t - hopSec) / hopSec)
            return StageMotionSample(overlay: StageMeshOverlay(bodyDy: -ch * 0.0075 * h))
        case .sway:
            let env = 1 - StageMesh.smoothstep(e0: 0.35, e1: 1.4, x: t)
            return StageMotionSample(overlay: StageMeshOverlay(headDx: s * cw * 0.008 * sin(tau * t / 0.7) * env))
        case .point:
            return StageMotionSample(overlay: StageMeshOverlay(headDy: ch * 0.006 * sin(Double.pi * t / 0.6)))
        case .shake:
            return StageMotionSample(overlay: StageMeshOverlay(bodyDx: s * cw * 0.004 * sin(tau * t / 0.11) * (1 - t / 0.5)))
        case .twirl:
            let env = 1 - StageMesh.smoothstep(e0: 0.2, e1: 1.0, x: t)
            return StageMotionSample(overlay: StageMeshOverlay(headDx: s * cw * 0.005 * sin(tau * t / 0.4) * env))
        case .bodySway:
            let sway = s * cw * 0.006 * sin(tau * t / 0.9) * (1 - StageMesh.smoothstep(e0: 0.3, e1: 1.2, x: t))
            let hop = t < 0.45 ? -ch * 0.004 * sin(Double.pi * t / 0.45) : 0
            return StageMotionSample(overlay: StageMeshOverlay(bodyDx: sway, bodyDy: hop))
        }
    }
}

/// 一帧的结果：叠加位移（已乘动效系数）、视线偏置（情绪调制 + 小动作，+y 向上，未夹）、红晕 [0, 1]。
struct StageMotionFrame: Equatable {
    let overlay: StageMeshOverlay
    let gazeX: Double
    let gazeY: Double
    let blush: Double
}

/// 舞台上的小动作、情绪点头和红晕：点按和情绪指令共用一套。只在主线程用。
/// 时钟只在 step 里走；动效关闭时舞台不逐帧调 step，什么都不演。
final class StageMotionPlayer {
    private final class Running {
        let kind: StageMotionKind
        let start: Double
        let dir: Double
        let fromCue: Bool
        /// Kotlin 是 Float.NaN 表示「没在收」。
        var releaseAt: Double?

        init(kind: StageMotionKind, start: Double, dir: Double, fromCue: Bool) {
            self.kind = kind
            self.start = start
            self.dir = dir
            self.fromCue = fromCue
        }
    }

    /// 红晕计时（秒）：摸头类 pat（最后 0.65 秒淡出）、动作类 action（最后 0.5 秒淡出，峰值 0.85）——micro_motion.rs:2510-2511。
    private final class BlushTimers {
        var pat: Double = 0
        var action: Double = 0

        func tick(_ dt: Double) {
            pat = max(0, pat - dt)
            action = max(0, action - dt)
        }

        func level() -> Double {
            max(StageMesh.smoothstep(e0: 0, e1: 0.65, x: pat), StageMesh.smoothstep(e0: 0, e1: 0.5, x: action) * 0.85)
        }

        /// 只留淡出段：剩下的时间截到淡出段的长度，自然收掉。
        func settle() {
            pat = min(pat, 0.65)
            action = min(action, 0.5)
        }

        func clear() {
            pat = 0
            action = 0
        }
    }

    private static let maxRunning = 4
    private static let releaseSec: Double = 0.25
    private static let nodRadPerSec: Double = 3.5
    private static let tau: Double = 2 * Double.pi

    private var running: [Running] = []
    private let tapBlush = BlushTimers()
    private let cueBlush = BlushTimers()
    private var clock: Double = 0
    private var mod = AffectiveModulation.zero
    private var nodPhase: Double = 0
    private var blushLevel: Double = 0

    init() {}

    /// 正在演的动作数。
    var runningCount: Int { running.count }

    /// 按动作 id 演一次：回正指令收掉所有动作；不认识的 id 不演。fromCue 区分情绪指令和点按（回到待机时只收前者）。
    func play(motionId: String?, dir: Double = 1, fromCue: Bool = false) {
        if StageMotions.isReset(motionId) {
            release()
            return
        }
        if let kind = StageMotions.kindOf(motionId) {
            play(kind: kind, dir: dir, fromCue: fromCue)
        }
        let timers = fromCue ? cueBlush : tapBlush
        timers.pat = max(timers.pat, StageMotions.patBlushSec(motionId))
        timers.action = max(timers.action, StageMotions.actionBlushSec(motionId))
    }

    /// 演一个小动作；同一种正在演就从头再来（电脑端换播也是从头），不叠两份。
    func play(kind: StageMotionKind, dir: Double = 1, fromCue: Bool = false) {
        running.removeAll { $0.kind == kind }
        if running.count >= StageMotionPlayer.maxRunning { running.removeFirst() }
        running.append(Running(kind: kind, start: clock, dir: dir < 0 ? -1 : 1, fromCue: fromCue))
    }

    /// 摸头 / 戳脸的红晕（电脑端 pat_blush_timer，micro_motion.rs:3074、3093）。
    func blush(_ seconds: Double) {
        if seconds > 0 { tapBlush.pat = max(tapBlush.pat, seconds) }
    }

    /// 回正（free_idle）：所有动作 0.25 秒内淡出，红晕计时清零（显示中的红晕照常平滑褪去）。
    func release() {
        for r in running where r.releaseAt == nil { r.releaseAt = clock }
        tapBlush.clear()
        cueBlush.clear()
    }

    /// 情绪回到待机（只改 state、不发指令）：情绪指令带来的动作淡出、红晕走完淡出段；点按的反应照常演完。
    func settle() {
        for r in running where r.fromCue && r.releaseAt == nil { r.releaseAt = clock }
        cueBlush.settle()
    }

    /// 全部清掉（动效关成 Off 时）。
    func clear() {
        running.removeAll()
        tapBlush.clear()
        cueBlush.clear()
        mod = .zero
        nodPhase = 0
        blushLevel = 0
    }

    /// 推进 dt 秒。target 是 StageMood.modulation() 当前给的目标值（切态时会跳，这里自己平滑）；
    /// cw、ch 是立绘宽高（像素）；scale 是动效系数，叠加位移整体乘它（Reduced 0.35）。
    func step(dt: Double, target: AffectiveModulation, cw: Double, ch: Double, scale: Double) -> StageMotionFrame {
        let d = dt.isFinite ? stageClamp(dt, 0, 0.1) : 0
        // 没有动作在演时把秒表归零，免得长时间运行后浮点精度不够
        if running.isEmpty { clock = 0 }
        clock += d
        tapBlush.tick(d)
        cueBlush.tick(d)
        // 导演给的是目标值，切态时会跳：用导演提供的 approach 平滑（电脑端 soulrig_stage.rs:3647-3658，7.5/秒）
        mod = mod.approach(target, dt: d)
        // 情绪点头（micro_motion.rs:2415-2417：nod_phase 每秒 3.5 弧度）
        if mod.nod > 0.01 {
            nodPhase = (nodPhase + StageMotionPlayer.nodRadPerSec * d).truncatingRemainder(dividingBy: StageMotionPlayer.tau)
        }
        var ov = StageMeshOverlay.zero
        var gx = mod.gazeX
        var gy = mod.gazeY
        var kept: [Running] = []
        for r in running {
            let fade: Double
            if let at = r.releaseAt {
                fade = 1 - StageMesh.smoothstep(e0: 0, e1: StageMotionPlayer.releaseSec, x: clock - at)
            } else {
                fade = 1
            }
            let t = clock - r.start
            if t >= r.kind.durationSec || fade <= 0 { continue }
            kept.append(r)
            let s = StageMotions.sample(kind: r.kind, t: t, cw: cw, ch: ch, dir: r.dir)
            ov = ov + s.overlay * fade
            gx += s.gazeX * fade
            gy += s.gazeY * fade
        }
        running = kept
        // 点头幅度 nod × ch × 0.0038，乘头部权重（micro_motion.rs:2559-2563、2622）
        if mod.nod > 0.01 { ov = ov + StageMeshOverlay(headDy: mod.nod * (ch * 0.0038) * sin(nodPhase)) }
        // 红晕：情绪调制、点按、情绪指令三路取最大，再按 1 − e^(−10·dt) 平滑（micro_motion.rs:2506-2538）
        let want = max(stageClamp(mod.blush, 0, 1), tapBlush.level(), cueBlush.level())
        blushLevel += (want - blushLevel) * (1 - exp(-10 * d))
        return StageMotionFrame(overlay: ov * scale, gazeX: gx, gazeY: gy, blush: blushLevel)
    }
}
