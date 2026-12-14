import SwiftUI
import UIKit

/*
 * 灵境轻语气泡（照安卓 ui/stage/StageWhisper.kt 的 StageWhisperBubble；状态 StageWhisperState 在逻辑层）。
 * 舞台上方显示最近一条轻语，来源是情绪指令或点按。对应电脑端 live2d.rs:6299-6369 draw_speech_bubble：
 * 0.24 秒缓动淡入并微微上浮，停 holdMs 后 0.35 秒淡出；底色半透明、主题色描边、左侧一道强调条，字用主文字色，最多两行。
 *
 * 动效档：Full 淡入 + 上浮 6pt；Reduced 90 毫秒线性淡入淡出、不上浮；Off 直接出现、直接消失。
 * 不接收触摸（点按穿过它落到立绘上）。VoiceOver 开着时新的一句用公告念出来（安卓 liveRegion = Polite）。
 * 和安卓不一样：iOS 调色板没有 bgGlassStrong，底色用 surface1 叠一层 ultraThinMaterial。
 */
@MainActor
struct StageWhisperBubble: View {
    @ObservedObject var state: StageWhisperState
    @Environment(\.palette) private var p
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let enterSec: Double = 0.24
    private static let exitSec: Double = 0.35
    private static let reducedSec: Double = 0.09
    private static let liftPt: CGFloat = 6

    var body: some View {
        let mode = stageMotionMode(reduceMotion: reduceMotion)
        ZStack {
            if let w = state.current {
                bubble(w)
                    .id(w.seq)
                    .transition(Self.transition(mode))
            }
        }
        .animation(Self.animation(mode), value: state.current?.seq)
        // 新的一句从头计时（同一句话再说一次 seq 也会变）；到点收起，收起时按上面的过渡淡出
        .task(id: state.current?.seq) {
            guard let w = state.current else { return }
            if UIAccessibility.isVoiceOverRunning {
                UIAccessibility.post(notification: .announcement, argument: w.text)
            }
            try? await Task.sleep(nanoseconds: UInt64(max(0, w.holdMs)) * 1_000_000)
            if Task.isCancelled { return }
            state.dismiss(w.seq)
        }
        .allowsHitTesting(false)
    }

    private func bubble(_ w: StageWhisper) -> some View {
        let accent = p.accentPrimary
        let radius: CGFloat = p.cardRadius <= 4 ? p.cardRadius : 14
        let shape = RoundedRectangle(cornerRadius: radius)
        return Text(w.text)
            .font(.caption)
            .foregroundStyle(p.textPrimary)
            .lineLimit(2)
            .truncationMode(.tail)
            .padding(.leading, 14)
            .padding(.trailing, 12)
            .padding(.vertical, 7)
            .background(alignment: .leading) {
                ZStack(alignment: .leading) {
                    Rectangle().fill(.ultraThinMaterial)
                    p.surface1.opacity(0.82)
                    // 左侧强调条（电脑端 left_bar）
                    Rectangle().fill(accent).frame(width: 3)
                }
            }
            .clipShape(shape)
            .overlay(shape.stroke(stageMix(p.hairline, accent, 0.45), lineWidth: 1))
            .frame(maxWidth: 320)
            .accessibilityIdentifier("stage_whisper")
    }

    private static func transition(_ mode: MotionMode) -> AnyTransition {
        switch mode {
        case .full:
            return .asymmetric(
                insertion: AnyTransition.opacity.combined(with: .offset(y: liftPt)).animation(.easeOut(duration: enterSec)),
                removal: AnyTransition.opacity.animation(.easeInOut(duration: exitSec))
            )
        case .reduced:
            return AnyTransition.opacity.animation(.linear(duration: reducedSec))
        case .off:
            return .identity
        }
    }

    private static func animation(_ mode: MotionMode) -> Animation? {
        switch mode {
        case .full: return .easeOut(duration: enterSec)
        case .reduced: return .linear(duration: reducedSec)
        case .off: return nil
        }
    }
}
