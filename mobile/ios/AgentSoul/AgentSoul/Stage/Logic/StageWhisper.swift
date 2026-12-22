import Combine
import Foundation

/*
 * 灵境轻语气泡的状态部分：照安卓 ui/stage/StageWhisper.kt 翻译，只翻非界面的部分
 * （StageWhisper、stageWhisperHoldMs、StageWhisperState）。气泡视图（安卓 StageWhisperBubble）归渲染层。
 *
 * 气泡的表现照电脑端 live2d.rs:6299-6369 draw_speech_bubble：0.24 秒缓动淡入并微微上浮，到点前 0.35 秒淡出；
 * 手机按字数停留 2.5–4 秒，最多两行。
 *
 * 和 Kotlin 不一样的地方：
 * - StageWhisperState.current 在安卓是 Compose 的 mutableStateOf；这里 StageWhisperState 是 ObservableObject，current 是 @Published。
 *   rememberStageWhisperState 是 Composable，不翻（SwiftUI 里用 @StateObject 持有一个即可）。
 * - show 的 holdMs 默认值不能引用前一个参数，改成可选：nil 表示按字数 stageWhisperHoldMs(text)。
 * - Long 一律 Int（毫秒）。
 */

/// 一条轻语。seq 单调递增：同一句话再说一次也要重新淡入、重新计时。
struct StageWhisper: Equatable {
    let seq: Int
    let text: String
    let holdMs: Int
}

/// 轻语停留时长：按字数 2.5–4 秒（1.6 秒打底，每个字 0.08 秒）。字数按 Unicode 码点。
func stageWhisperHoldMs(_ text: String) -> Int {
    let n = text.unicodeScalars.count
    return stageClamp(1600 + 80 * n, 2500, 4000)
}

/// 气泡的状态：舞台（SoulStageView 的轻语回调）往里塞，气泡视图显示。只在主线程用。
final class StageWhisperState: ObservableObject {
    @Published private(set) var current: StageWhisper?
    private var seq = 0

    init() {}

    /// 换成这一句（新的一句顶掉旧的，和电脑端 speak() 一样）；空白不显示。holdMs 为 nil 时按字数 stageWhisperHoldMs。
    func show(_ text: String, holdMs: Int? = nil) {
        let t = ktTrim(text)
        if t.isEmpty { return }
        seq += 1
        current = StageWhisper(seq: seq, text: t, holdMs: holdMs ?? stageWhisperHoldMs(text))
    }

    /// 这一句播完了：还是它就收起（中途换了新的一句就不动）。
    func dismiss(_ seq: Int) {
        if current?.seq == seq { current = nil }
    }
}
