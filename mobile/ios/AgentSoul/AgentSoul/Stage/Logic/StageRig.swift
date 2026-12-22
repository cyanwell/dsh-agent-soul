import Foundation

/*
 * 口型和「导演指令 / 情绪态 → 演员每帧输入」的纯逻辑：照安卓 ui/stage/StageRig.kt 一比一翻译。
 * 画法、加载、手势在渲染层；演员本身（MicroRig）是第二期。
 *
 * 和 Kotlin 不一样的地方：
 * - 安卓 microrig/MicroRigMotion.kt 的 MicroRigInput（StageRigDriver.frame 的返回值）iOS 还没有（MicroRig 是第二期），
 *   先在本文件定义一份同名同字段同默认值的；第二期接演员时可挪走。
 * - var x private set → private(set) var；fingerX / fingerY 的 Float? → Double?。Float 一律 Double。
 */

/// 口型开合 0..1（电脑端 live2d.rs 的 mouth_val，交给演员当 lip_energy）。两路来源，照电脑端：
/// 1. 流式说话 / 朗读（step 的 streaming = true）：live2d.rs:886-923 的多频音节包络（主音节 8.2、次共振峰 13.7、语流起伏 2.55 弧度/秒），
///    能量用电脑端「能量未知」时的兜底值 0.62（手机拿不到正文增量能量，也拿不到系统 TTS 的电平）；
/// 2. 说台词：talk(seconds) 把嘴动的截止推到最多 2.6 秒后，期间按 live2d.rs:1624-1630 的包络开合；
///    不张嘴的轻语（show_bubble_silent）不调 talk。
/// 静谧 / 动效 Off：舞台不推进、口型为 0（调 reset）。
final class StageLipSync {
    /// 电脑端 drive_streaming_lip_sync 在能量未知（≤ 0.01）时用的值（live2d.rs:890-898）。
    private static let speechEnergyFallback: Double = 0.62

    /// 当前开合 0..1。
    private(set) var mouth: Double = 0

    private var energy: Double = 0
    private var phase: Double = 0
    private var clock: Double = 0
    private var talkUntil: Double = 0

    init() {}

    /// 说一句台词：嘴跟着动 seconds 秒，至少 1.2、最多 2.6（live2d.rs:1054-1055）。
    func talk(_ seconds: Double) {
        if !seconds.isFinite { return }
        talkUntil = max(talkUntil, clock + min(max(seconds, 1.2), 2.6))
    }

    /// 推进 dt 秒，返回本帧开合。streaming 为 true 表示正在流式说话或朗读。
    func step(dt: Double, streaming: Bool) -> Double {
        let d = (dt.isFinite && dt > 0) ? stageClamp(dt, 0.001, 0.05) : 1.0 / 60.0
        clock += d
        if streaming {
            // live2d.rs:889-912
            energy += (StageLipSync.speechEnergyFallback - energy) * (1 - exp(-d * 12))
            phase += d
            let syllable = sin(phase * 8.2) * 0.5 + 0.5
            let overtone = sin(phase * 13.7 + 0.9) * 0.5 + 0.5
            let cadence = 0.35 + 0.65 * pow(sin(phase * 2.55 + 0.4) * 0.5 + 0.5, 0.65)
            let target = stageClamp(energy * cadence * (0.28 + 0.52 * syllable + 0.20 * overtone), 0.06, 0.96)
            mouth += (target - mouth) * (1 - exp(-d * 16.5))
        } else {
            let decay = 1 - exp(-d * 13.5)
            energy += (0 - energy) * decay
            if clock < talkUntil {
                // live2d.rs:1624-1630：说台词时的开合
                let p = clock
                let env = (0.35 + 0.65 * (sin(p * 3.1) * 0.5 + 0.5)) *
                    (0.34 + 0.46 * (sin(p * 9.8) * 0.5 + 0.5) + 0.20 * (cos(p * 15.2) * 0.5 + 0.5))
                mouth += (stageClamp(env, 0.08, 0.88) - mouth) * (1 - exp(-d * 14.5))
            } else {
                mouth += (0 - mouth) * decay
                if mouth < 0.005 { mouth = 0 }
            }
        }
        // 闭上嘴、也不在说的时候把相位和秒表归零，免得长时间运行后浮点精度不够（电脑端不归零）
        if !streaming && mouth == 0 && clock >= talkUntil {
            phase = 0
            clock = 0
            talkUntil = 0
        }
        return mouth
    }

    func reset() {
        mouth = 0
        energy = 0
        phase = 0
        clock = 0
        talkUntil = 0
    }
}

/// 演员每帧输入（安卓 microrig MicroRigInput，同名同字段同默认值）。
struct MicroRigInput: Equatable {
    let gazeX: Double
    let gazeY: Double
    let speechEnergy: Double
    let speaking: Bool
    let modulation: AffectiveModulation
    let action: StageAction
    let affectiveState: AffectiveState
    let motionScale: Double

    init(
        gazeX: Double = 0,
        gazeY: Double = 0,
        speechEnergy: Double = 0,
        speaking: Bool = false,
        modulation: AffectiveModulation = .zero,
        action: StageAction = .idle,
        affectiveState: AffectiveState = .idle,
        motionScale: Double = 1
    ) {
        self.gazeX = gazeX
        self.gazeY = gazeY
        self.speechEnergy = speechEnergy
        self.speaking = speaking
        self.modulation = modulation
        self.action = action
        self.affectiveState = affectiveState
        self.motionScale = motionScale
    }
}

/// 情绪导演 → 鲸歌演员的每帧输入（电脑端 main.rs:8227-8248 sync_companion_input：导演的调制 + 立绘姿态 + 情绪态）。只在主线程用。
final class StageRigDriver {
    /// 立绘姿态：取最近一条指令的（电脑端 live2d_state.action 由 set_action(dir.action) 设）。
    private(set) var action: StageAction = .idle

    /// 平滑后的情绪调制（导演给的是目标值，切态时会跳；用 AffectiveModulation.approach 平滑）。
    private(set) var modulation: AffectiveModulation = .zero

    let lip = StageLipSync()

    init() {}

    /// 收到一条导演指令：记下姿态，返回要交给 actor.triggerMotion 的动作 id（没有就 nil）。
    /// - 回正指令（free_idle 等）不交给演员：鲸歌没有姿态差分，演员把不认识的 id 当成「眨一下 + 轻晃」，回正反而会动一下；
    /// - 待拍板（.alert）没带动作时（导演动作冷却中）交 "alert"：演员走通用分支，当作「警觉」。
    func onCue(_ cue: StageCue) -> String? {
        action = cue.action
        let m = cue.motion.map(ktTrim) ?? ""
        if !m.isEmpty { return StageMotions.isReset(m) ? nil : m }
        if cue.action == .alert { return "alert" }
        return nil
    }

    /// 情绪态变了（开始朗读、回到待机只改 state、不发指令）。回到待机时姿态也回待机（有意和电脑端不同）。
    func onState(_ state: AffectiveState) {
        if state == .idle { action = .idle }
    }

    /// 推进一帧，给出演员输入。
    /// - target：StageMood.modulation() 这一帧的目标值；state：StageMood.state.value；ttsSpeaking：正在朗读；
    /// - fingerX / fingerY：长按跟手时手指对应的视线（-1..1，+y 向上），nil 表示没在跟手。跟手时以手指为准，
    ///   不叠导演的视线偏置；没跟手时视线目标是 0，演员自己加上调制里的偏置再平滑；
    /// - scale：动效系数。0 时口型清零（舞台 Off 档本来就不逐帧推进）。
    func frame(
        dt: Double,
        target: AffectiveModulation,
        state: AffectiveState,
        ttsSpeaking: Bool,
        fingerX: Double?,
        fingerY: Double?,
        scale: Double
    ) -> MicroRigInput {
        modulation = modulation.approach(target, dt: dt)
        let streaming = state == .speaking || ttsSpeaking
        let mouth: Double
        if scale > 0 {
            mouth = lip.step(dt: dt, streaming: streaming)
        } else {
            lip.reset()
            mouth = 0
        }
        let m = modulation
        var gx: Double = 0
        var gy: Double = 0
        var mod = m
        if let fx = fingerX, let fy = fingerY {
            gx = fx
            gy = fy
            mod = AffectiveModulation(gazeX: 0, gazeY: 0, nod: m.nod, blush: m.blush, smile: m.smile)
        }
        return MicroRigInput(
            gazeX: gx,
            gazeY: gy,
            speechEnergy: mouth,
            // 电脑端 from_live2d：speaking = streaming_speaking || mouth_val > 0.015
            speaking: (streaming && scale > 0) || mouth > 0.015,
            modulation: mod,
            action: action,
            affectiveState: state,
            motionScale: scale
        )
    }
}
