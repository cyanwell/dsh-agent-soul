import Foundation

/// 内核情绪当灵境的「底色」（K-21，FFI 21 §1.21 B），照安卓 ui/stage/EmotionTint.kt：
/// D16 导演照旧管 6 态、动作、轻语、冷却；情绪只把连续调制往上叠一点，静谧时归零。系数是界面层的事，设备上看观感再调。
struct EmotionTint: Equatable {
    /// -1..1
    var valence: Double
    /// 0..1
    var arousal: Double
    var dominant: String
}

enum EmotionBase {
    static let smileK = 0.15
    static let blushK = 0.10

    /// 把底色叠到导演给的调制上；nil 原样返回。
    static func apply(_ m: AffectiveModulation, _ t: EmotionTint?) -> AffectiveModulation {
        guard let t else { return m }
        let v = max(0, min(1, t.valence))
        let a = max(0, min(1, t.arousal))
        return AffectiveModulation(
            gazeX: m.gazeX, gazeY: m.gazeY, nod: m.nod,
            blush: min(1, max(0, m.blush + blushK * v * (1 - a))),
            smile: min(1, max(0, m.smile + smileK * v))
        )
    }

    /// 待机呼吸 / 摆动幅度的倍数；没有底色是 1。
    static func idleAmplitude(_ t: EmotionTint?) -> Double {
        guard let t else { return 1 }
        return 0.85 + 0.3 * max(0, min(1, t.arousal))
    }

    /// 待机时眼睛要不要略眯。
    static func sleepyEyes(_ t: EmotionTint?) -> Bool { t?.dominant == "sleepy" }
}