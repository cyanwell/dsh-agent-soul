import Combine
import SwiftUI
import UIKit

/*
 * 对话页伴随灵境（D17，照安卓 ui/stage/CompanionStage.kt）：对话页横幅之下、消息列表之上的一条，收起 / 展开 / 全屏三种形态。
 * 规则（形态、尺寸、轻语清洗和停留、头像裁切）都在逻辑层 CompanionPolicy，这里只管画。
 *
 * - 收起（默认）：一行 48pt。左边圆形头像（立绘上部的头脸，静态）、当前情绪、最近一句轻语（单行，6～8 秒后淡出），
 *   右边「展开」「全屏」。点这一行的空白处也是展开。
 * - 展开：小舞台，高约 200pt、不超过屏高 30%，画 SoulStageView（推镜到上半身，compact）。情绪徽章在左上，「收起」「全屏」在右上，
 *   轻语在底部，播报（诉说）时顶上一道光丝。小舞台上点按出的轻语也进底部这一条。
 * - 全屏：fullScreenCover 里放完整的舞台槽（StageSlot：自带轻语气泡和点按互动），「收起」关掉。全屏盖着时，后面的小舞台停在静止姿态。
 * - 键盘：弹出后剩下的高度不够时整条先藏起来；够的话展开态临时收成一行（偏好不改，收起键盘后恢复）。收起态点「展开」会先收键盘。
 * - 轻语：只收导演指令里非空的那句；朗读时、全屏开着时不冒（后者由全屏里的气泡说，免得同一句出现两次）。
 * - 动效：跟随系统「减弱动态效果」（打开时按 Off：舞台静态、光丝和头像描边不呼吸、展开收起不做动画），静谧跟着动效档。
 *
 * 开关：「设置 → 外观 → 对话页显示伴随灵境」（StagePrefs，CompanionSettingCard），关掉时这里什么都不画。
 * 无障碍标识：整条 companion_stage，展开 / 收起按钮 companion_expand，全屏按钮 companion_fullscreen，全屏里的「收起」companion_close；
 * 另有 companion_mood、companion_whisper、companion_avatar、companion_expanded、companion_sheet。
 *
 * 和安卓不一样的地方：
 * - 安卓展开 / 收起两个状态的按钮共用 testTag companion_toggle；iOS 按任务约定叫 companion_expand。
 * - 全屏：安卓是 Material3 底部弹层，iOS 用 fullScreenCover。
 * - iOS 调色板没有 bgGlassStrong / accentWarm：玻璃底用 ultraThinMaterial，「温情」的颜色用 err（见 stageMoodTint）。
 * - UI 测试（-ui-testing）时光丝和头像描边不呼吸，免得一直有动画、界面测试等不到空闲。
 */

/// UI 测试时不做无限循环的动画。
private let companionUiTesting = ProcessInfo.processInfo.arguments.contains("-ui-testing")

/// 头像边长（pt，同安卓 AVATAR_DP）。
private let companionAvatarPt: CGFloat = 36

/// 当前窗口所在屏幕的大小（pt）。拿不到时给一个常见竖屏尺寸。
@MainActor
private func companionScreenBounds() -> CGRect {
    let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
    let active = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
    return active?.screen.bounds ?? CGRect(x: 0, y: 0, width: 390, height: 844)
}

@MainActor
struct CompanionStageView: View {
    @ObservedObject private var prefs = StagePrefs.shared
    @Environment(\.palette) private var p
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var mood: AffectiveState = StageMood.state.value
    @State private var full = false
    /// 这一行正在显示的轻语；每句单独计时，新的一句顶掉旧的。
    @State private var whisper: CompanionWhisper? = nil
    @State private var whisperOn = false
    /// 小舞台上点按出的轻语：seq 用负数，和导演指令的 seq（从 1 起）错开。
    @State private var tapSeq = -1
    /// 键盘挡住的高度（pt）。
    @State private var imeDp: Double = 0

    private var screenHeightDp: Int {
        Int(companionScreenBounds().height)
    }

    private var form: CompanionForm {
        CompanionPolicy.form(expandedPref: prefs.state.companionExpanded, imeDp: imeDp, screenHeightDp: screenHeightDp)
    }

    var body: some View {
        let mode = stageMotionMode(reduceMotion: reduceMotion)
        let f = form
        // 展开 / 收起：电脑端 HERO_MORPH 弹簧；动效关闭时瞬切
        let morph: Animation? = mode == .off ? nil : Animation.spring(response: 0.35, dampingFraction: 0.86)
        let fade: Animation? = mode == .off ? nil : Animation.easeInOut(duration: 0.2)
        let enter: AnyTransition = mode == .off
            ? AnyTransition.identity
            : AnyTransition.opacity.combined(with: AnyTransition.move(edge: .top))
        VStack(spacing: 0) {
            if prefs.state.companionInChat && f != .hidden {
                card(form: f, mode: mode)
                    .transition(enter)
            }
        }
        .animation(morph, value: f)
        .animation(fade, value: prefs.state.companionInChat)
        // 静谧跟着动效档走（同灵境页 StageSlot）：对话页是导演最忙的地方，不能等进了灵境页才同步
        .onAppear { StageMood.setZen(mode == .off) }
        .onChange(of: reduceMotion) { on in StageMood.setZen(stageMotionMode(reduceMotion: on) == .off) }
        .onReceive(StageMood.state.receive(on: DispatchQueue.main)) { s in mood = s }
        .onReceive(StageMood.cues.receive(on: DispatchQueue.main)) { cue in
            // 朗读时不冒（电脑端导演轻语、回复轻语只在没有语音播放时显示）；全屏开着时由全屏里的气泡说，这一行不重复同一句
            if !prefs.state.companionInChat || StageMood.ttsSpeaking.value || full { return }
            whisper = CompanionPolicy.nextWhisper(current: whisper, cue: cue)
        }
        .task(id: whisper?.seq) {
            guard let w = whisper else { return }
            whisperOn = true
            try? await Task.sleep(nanoseconds: UInt64(CompanionPolicy.whisperHoldMs(w.text)) * 1_000_000)
            if Task.isCancelled { return }
            whisperOn = false
        }
        // 打开全屏时把这一行正在显示的收掉，关上以后也不再冒出旧的那句
        .onChange(of: full) { on in
            if on { whisperOn = false }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillChangeFrameNotification)) { n in
            guard let end = (n.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue else { return }
            let screenH = companionScreenBounds().height
            imeDp = max(0, Double(screenH - end.minY))
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in
            imeDp = 0
        }
        .fullScreenCover(isPresented: $full) {
            CompanionFullSheet { full = false }
                .soulThemed()
        }
    }

    private func card(form f: CompanionForm, mode: MotionMode) -> some View {
        let shape = RoundedRectangle(cornerRadius: p.cardRadius)
        return ZStack(alignment: .top) {
            if f == .expanded {
                expanded(mode: mode)
            } else {
                collapsed
            }
        }
        .frame(maxWidth: .infinity)
        .background(stageMix(p.surface1, p.accentPrimary, 0.04))
        .clipShape(shape)
        .overlay(shape.stroke(p.hairline, lineWidth: 1))
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("companion_stage")
    }

    /// 收起：一行（头像、情绪、轻语、展开、全屏）。
    private var collapsed: some View {
        let canExpand = CompanionPolicy.canExpand(screenHeightDp)
        return HStack(spacing: 10) {
            CompanionAvatar(themeId: p.id, mood: mood)
                .frame(width: companionAvatarPt, height: companionAvatarPt)
            CompanionMoodBadge(mood: mood, glass: false)
            CompanionWhisperText(line: whisper, on: whisperOn && !full, maxLines: 1, pill: false)
                .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 0) {
                CompanionIconButton(
                    systemName: "chevron.down", label: "展开灵境", id: "companion_expand",
                    enabled: canExpand, glass: false, action: toggle
                )
                CompanionIconButton(
                    systemName: "arrow.up.left.and.arrow.down.right", label: "全屏灵境", id: "companion_fullscreen",
                    enabled: true, glass: false, action: { full = true }
                )
            }
        }
        .padding(.leading, 8)
        .frame(height: CGFloat(CompanionPolicy.collapsedHeightDp))
        .contentShape(Rectangle())
        // 点这一行的空白处也是展开
        .onTapGesture {
            if canExpand { toggle() }
        }
    }

    /// 展开：半身小舞台，情绪左上、按钮右上、轻语底部，播报时顶上一道光丝。
    /// 无障碍：companion_expanded 只包舞台层（立绘、光丝、情绪徽章），按钮和轻语是它的兄弟，直接挂在 companion_stage 下。
    /// 不能让 companion_expanded 成为 companion_stage 唯一的子容器：两层叠在同一个节点上时外层标识会盖掉里层，UI 测试就找不到 companion_expanded。
    private func expanded(mode: MotionMode) -> some View {
        ZStack(alignment: .top) {
            // 点按出的轻语进底部那条（导演指令的轻语伴随条自己收，舞台这里不再往外交，免得重复）；
            // 全屏盖着时，后面这个小舞台停在静止姿态
            ZStack(alignment: .topLeading) {
                SoulStageView(
                    themeId: p.id,
                    motionScale: full ? 0 : CompanionPolicy.motionScale(mode),
                    onWhisper: { text, _ in onTapWhisper(text) },
                    cueWhispers: false,
                    compact: true
                )
                if mood == .speaking {
                    CompanionSpeakingStrip()
                        .allowsHitTesting(false)
                }
                CompanionMoodBadge(mood: mood, glass: true)
                    .padding(10)
                    .allowsHitTesting(false)
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("companion_expanded")
            HStack(alignment: .top, spacing: 0) {
                Spacer(minLength: 0)
                CompanionIconButton(
                    systemName: "chevron.up", label: "收起灵境", id: "companion_expand",
                    enabled: true, glass: true, action: toggle
                )
                CompanionIconButton(
                    systemName: "arrow.up.left.and.arrow.down.right", label: "全屏灵境", id: "companion_fullscreen",
                    enabled: true, glass: true, action: { full = true }
                )
            }
            VStack(spacing: 0) {
                Spacer(minLength: 0)
                CompanionWhisperText(line: whisper, on: whisperOn && !full, maxLines: 2, pill: true)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
            }
            .allowsHitTesting(false)
        }
        .frame(height: CGFloat(CompanionPolicy.expandedHeightDp(screenHeightDp)))
    }

    private func toggle() {
        if form == .expanded {
            prefs.setCompanionExpanded(false)
        } else {
            // 键盘开着时点「展开」：先收键盘（键盘收下去以后小舞台才放得下）
            if imeDp > 0.5 {
                _ = UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
            }
            prefs.setCompanionExpanded(true)
        }
    }

    private func onTapWhisper(_ text: String) {
        if let w = CompanionPolicy.tapWhisper(seq: tapSeq, raw: text) { whisper = w }
        tapSeq = tapSeq > Int.min ? tapSeq - 1 : -1
    }
}

/// 全屏：完整的灵境舞台槽（StageSlot）。
@MainActor
private struct CompanionFullSheet: View {
    let onClose: () -> Void
    @Environment(\.palette) private var p
    @State private var mood: AffectiveState = StageMood.state.value

    var body: some View {
        GeometryReader { geo in
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 10) {
                    Text("灵境")
                        .font(.title3.bold())
                        .foregroundStyle(p.textPrimary)
                    CompanionMoodBadge(mood: mood, glass: false)
                    Spacer(minLength: 0)
                    Button("收起", action: onClose)
                        .accessibilityIdentifier("companion_close")
                }
                StageSlot()
                    .frame(maxWidth: .infinity)
                    .frame(height: CGFloat(CompanionPolicy.sheetStageHeightDp(
                        screenWidthDp: Int(geo.size.width), screenHeightDp: Int(geo.size.height)
                    )))
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 16)
            .padding(.top, 12)
            .padding(.bottom, 16)
        }
        .background(p.surface1.ignoresSafeArea())
        .onReceive(StageMood.state.receive(on: DispatchQueue.main)) { s in mood = s }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("companion_sheet")
    }
}

/// 外观页里的开关「对话页显示伴随灵境」（默认开）。写成一个组件，设置页只加一行调用。
@MainActor
struct CompanionSettingCard: View {
    @ObservedObject private var prefs = StagePrefs.shared

    var body: some View {
        SettingToggleRow(
            title: "对话页显示伴随灵境",
            detail: "对话页消息上方的一条：立绘头像、当前情绪、最近一句轻语；能展开成小舞台，或点「全屏」看完整灵境。关掉只影响对话页，灵境页照常。",
            isOn: Binding(
                get: { prefs.state.companionInChat },
                set: { on in prefs.setCompanionInChat(on) }
            ),
            id: "appearance_companion"
        )
    }
}

/// 圆形头像：立绘上部的头脸（静态）；描边是情绪色，播报时描边跟着呼吸。
@MainActor
private struct CompanionAvatar: View {
    let themeId: String
    let mood: AffectiveState
    @Environment(\.palette) private var p
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var image: CGImage? = nil

    var body: some View {
        let tint = stageMoodTint(mood, p)
        ZStack {
            Circle().fill(p.surface2)
            if let img = image {
                Image(decorative: img, scale: 1)
                    .resizable()
                    .scaledToFill()
            }
        }
        .clipShape(Circle())
        .overlay {
            if mood == .speaking {
                CompanionPulse(still: reduceMotion) { pulse in
                    Circle().strokeBorder(tint.opacity(0.45 + 0.55 * pulse), lineWidth: 1.6)
                }
            } else {
                Circle().strokeBorder(tint.opacity(0.55), lineWidth: 1.2)
            }
        }
        // 鲸歌主题的头像从 deepseek-whale 裁（见 stageAvatarAssetFor）；换主题时重读，读之前先看缓存
        .task(id: themeId) {
            let asset = stageAvatarAssetFor(themeId)
            image = await Task.detached(priority: .userInitiated) { loadStageAvatar(asset) }.value
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("灵境角色头像")
        .accessibilityIdentifier("companion_avatar")
    }
}

/// 当前情绪的徽章；glass 为 true 时垫一层玻璃底（叠在立绘上也看得清）。
private struct CompanionMoodBadge: View {
    let mood: AffectiveState
    let glass: Bool
    @Environment(\.palette) private var p

    var body: some View {
        let tint = stageMoodTint(mood, p)
        Text(mood.labelZh)
            .font(.caption2.weight(.semibold))
            .foregroundStyle(tint)
            .lineLimit(1)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(Capsule().fill(tint.opacity(0.14)))
            .overlay(Capsule().stroke(tint.opacity(0.4), lineWidth: 1))
            .background {
                if glass {
                    Capsule().fill(.ultraThinMaterial)
                }
            }
            .fixedSize()
            .accessibilityIdentifier("companion_mood")
    }
}

/// 轻语：到了淡入（160ms），停一会儿淡出（400ms，CompanionPolicy.whisperFadeMs；淡出时还显示原来的字）。
/// pill 为 true 时是叠在立绘上的玻璃条。
private struct CompanionWhisperText: View {
    let line: CompanionWhisper?
    let on: Bool
    let maxLines: Int
    let pill: Bool
    @Environment(\.palette) private var p
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let anim: Animation? = reduceMotion
            ? nil
            : .easeInOut(duration: on ? 0.16 : Double(CompanionPolicy.whisperFadeMs) / 1000)
        ZStack {
            if on, let l = line {
                styled(l.text)
                    .transition(.opacity)
            }
        }
        .animation(anim, value: on)
        .animation(anim, value: line?.seq)
    }

    @ViewBuilder
    private func styled(_ text: String) -> some View {
        let base = Text(text)
            .font(.caption)
            .foregroundStyle(p.textPrimary)
            .lineLimit(maxLines)
            .truncationMode(.tail)
        if pill {
            base
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(Capsule().fill(.ultraThinMaterial))
                .background(Capsule().fill(p.surface1.opacity(0.6)))
                .overlay(Capsule().stroke(p.hairline, lineWidth: 1))
                .frame(maxWidth: 520)
                .accessibilityIdentifier("companion_whisper")
        } else {
            base
                .accessibilityIdentifier("companion_whisper")
        }
    }
}

/// 伴随条上的小图标按钮（44pt 触控区，图标约 20pt）。glass 为 true 时垫圆形玻璃底。
private struct CompanionIconButton: View {
    let systemName: String
    let label: String
    let id: String
    let enabled: Bool
    let glass: Bool
    let action: () -> Void
    @Environment(\.palette) private var p

    var body: some View {
        Button(action: action) {
            ZStack {
                if glass {
                    Circle().fill(.ultraThinMaterial)
                    Circle().fill(p.surface1.opacity(0.5))
                }
                Image(systemName: systemName)
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(enabled ? p.textSecondary : p.textMuted.opacity(0.5))
            }
            .frame(width: 34, height: 34)
            .frame(width: 44, height: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityLabel(label)
        .accessibilityIdentifier(id)
    }
}

/// 播报光丝（电脑端 right_inspector.rs:1248-1264）：舞台顶上居中一道 2.2 高的强调色细条，
/// 宽度在 45%～80% 之间呼吸（motion_pulse 5.2），透明度跟着变。动效关闭时恒定，光丝静止。
private struct CompanionSpeakingStrip: View {
    @Environment(\.palette) private var p
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        GeometryReader { geo in
            CompanionPulse(still: reduceMotion) { pulse in
                let w = geo.size.width * CGFloat(0.45 + 0.35 * pulse)
                RoundedRectangle(cornerRadius: 1)
                    .fill(p.accentPrimary.opacity((155 + 95 * pulse) / 255))
                    .frame(width: w, height: 2.2)
                    .position(x: geo.size.width / 2, y: 1.5)
            }
        }
        .frame(height: 4)
    }
}

/// 呼吸脉冲 0..1（安卓 motionPulse(5.2)：周期 2π / 5.2 秒）。still（动效关闭）或 UI 测试时恒定 0.68、不起动画。
private struct CompanionPulse<Content: View>: View {
    let still: Bool
    @ViewBuilder let content: (Double) -> Content

    private static var speed: Double { 5.2 }

    var body: some View {
        if still || companionUiTesting {
            content(0.68)
        } else {
            TimelineView(.animation(minimumInterval: 1.0 / 30, paused: false)) { ctx in
                let t = ctx.date.timeIntervalSinceReferenceDate
                content(0.5 - 0.5 * cos(t * Self.speed))
            }
        }
    }
}
