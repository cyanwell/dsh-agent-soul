import Combine
import SwiftUI

/*
 * 底栏「灵境」页（照安卓 ui/StageScreen.kt）：上面是舞台（StageSlot：SoulStageView + 轻语气泡），下面是遥测卡「灵魂遥测」。
 * - 舞台高度：竖屏按 3:4，不超过可视高度的 60%、不超过 520pt，最少 160pt。
 * - 动效：跟随系统「减弱动态效果」，打开时按 Off（静态立绘），并让情绪导演进静谧（StageMood.setZen）。
 * - 遥测：安卓 StageVm 取 status / 会话数 / 内核版本；iOS 同样从引擎取这几样，正在跑的回合、待续跑、未读、只读、体检从 EngineBus 取
 *   （全局状态，不在对话页时也准）。回合开始 / 结束、引擎重启时重取一次。情绪读数绑 StageMood.state。
 * 无障碍标识：整页 stage_page，舞台槽 stage_slot，舞台 soul_stage，气泡 stage_whisper，遥测卡 stage_telemetry。
 */

/// 灵境页的遥测数据（安卓 StageTelemetry；只取 iOS 引擎有的）。
struct StageTelemetry: Equatable {
    let coreVersion: String
    let llm: Readiness
    let ledgerName: String
    let ledgerRows: UInt64
    let sessions: Int
    let archived: Int
}

@MainActor
struct StageScreen: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    @State private var tel: StageTelemetry? = nil
    @State private var err: String? = nil
    @State private var mood: AffectiveState = StageMood.state.value

    var body: some View {
        NavigationStack {
            GeometryReader { geo in
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        StageSlot()
                            .frame(maxWidth: .infinity)
                            .frame(height: Self.stageHeight(geo.size))
                        ErrorLine(text: err) { err = nil }
                        if let t = tel {
                            telemetry(t)
                        }
                        // 性格和情绪底色（FFI 21 §1.21 B）：UI/Ffi21/Ffi21Views.swift
                        PersonalitySection(engine: app.engine)
                            .id(bus.generation)
                    }
                    .padding(16)
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("stage_page")
            }
            .background(p.surface0.ignoresSafeArea())
            .navigationTitle("灵境")
            .navigationBarTitleDisplayMode(.inline)
            // 每次回到这一页、引擎重启（代数变了）都重取一次
            .task(id: bus.generation) { await refresh() }
            .onReceive(bus.turnStarted) { _ in
                Task { await refresh() }
            }
            .onReceive(bus.turnEnded) { _ in
                Task { await refresh() }
            }
            // StageMood 在调用方的线程上发，切回主线程
            .onReceive(StageMood.state.receive(on: DispatchQueue.main)) { s in mood = s }
        }
    }

    /// 舞台高度：竖屏按 3:4，但不超过可视高度的 60%（横屏时人物只露一截、一滑就从头跳到脚），最少 160。
    private static func stageHeight(_ size: CGSize) -> CGFloat {
        max(min((size.width - 32) * 4 / 3, size.height * 0.6, 520), 160)
    }

    private func refresh() async {
        do {
            let s = try await app.engine.status()
            let list = try await app.engine.listSessions()
            let about = await app.engine.about()
            let archived = list.filter { $0.archived }.count
            tel = StageTelemetry(
                coreVersion: about.coreVersion,
                llm: s.llm,
                ledgerName: s.ledgerName.isEmpty ? defaultLedgerName : s.ledgerName,
                ledgerRows: s.ledgerRows,
                sessions: list.count - archived,
                archived: archived
            )
        } catch {
            err = describeError(error)
        }
    }

    private func modelLine(_ llm: Readiness) -> String {
        if llm.ready { return "\(llm.provider) / \(llm.model)" }
        let why = (llm.reason?.isEmpty ?? true) ? "没配好" : (llm.reason ?? "")
        return "还不能对话：\(why)"
    }

    private func doctorColor(_ overall: String) -> Color {
        switch overall {
        case "ok": return p.ok
        case "warn": return p.warn
        case "error": return p.err
        default: return p.textMuted
        }
    }

    private func telemetry(_ t: StageTelemetry) -> some View {
        let running = bus.activeTurns.count
        let pending = bus.pendingCount
        return SoulCard(accent: bus.readOnly != nil ? p.err : p.accentPrimary) {
            Text("灵魂遥测")
                .font(.headline)
                .foregroundStyle(p.textPrimary)
            Group {
                StageReading(label: "Core", value: "在线 · v\(t.coreVersion)", color: p.ok)
                StageReading(label: "模型", value: modelLine(t.llm), color: t.llm.ready ? p.ok : p.warn)
                StageReading(label: "情绪", value: mood.labelZh, color: stageMoodTint(mood, p))
            }
            StageReading(
                label: "会话",
                value: "\(t.sessions) 个活动" + (t.archived > 0 ? " · \(t.archived) 个归档" : ""),
                color: p.accentSecondary
            )
            StageReading(
                label: "正在跑的回合",
                value: "\(running)" + (pending > 0 ? " · 待续跑 \(pending)" : ""),
                color: running > 0 ? p.ok : p.textMuted
            )
            StageReading(label: t.ledgerName, value: "\(t.ledgerRows) 行", color: p.accentHighlight)
            StageReading(
                label: "收件箱",
                value: bus.unreadInbox > 0 ? "\(bus.unreadInbox) 条未读" : "没有未读",
                color: bus.unreadInbox > 0 ? p.warn : p.textMuted
            )
            if let d = bus.lastDoctor {
                StageReading(label: "体检", value: "ok \(d.ok) / warn \(d.warn) / error \(d.error)（\(d.at)）", color: doctorColor(d.overall))
            }
            if let ro = bus.readOnly {
                StageReading(label: "只读", value: "\(ro.code)：\(ro.reason)", color: p.err)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("stage_telemetry")
    }
}

/// 遥测卡的一行：色点、标签、读数（安卓 Reading，标签占 38%、读数占 62%）。
private struct StageReading: View {
    @Environment(\.palette) private var p
    let label: String
    let value: String
    let color: Color

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Circle()
                .fill(color)
                .frame(width: 8, height: 8)
            Text(label)
                .font(.caption)
                .foregroundStyle(p.textSecondary)
                .frame(width: 96, alignment: .leading)
            Text(value)
                .font(.body)
                .foregroundStyle(p.textPrimary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// 舞台槽（安卓 StageSlot）：SoulStageView + 上方的轻语气泡，点按和情绪指令的轻语都显示在这里。
/// 灵境页和伴随条的「全屏」都用它。动效档换算成 motion_scale（Full 1 / Off 0）；静谧跟着动效档。
@MainActor
struct StageSlot: View {
    @Environment(\.palette) private var p
    @Environment(\.soulStill) private var reduceMotion
    @StateObject private var whisper = StageWhisperState()

    var body: some View {
        let mode = stageMotionMode(reduceMotion: reduceMotion)
        let w = whisper
        ZStack(alignment: .top) {
            SoulStageView(
                themeId: p.id,
                motionScale: CompanionPolicy.motionScale(mode),
                onWhisper: { text, holdMs in w.show(text, holdMs: holdMs) }
            )
            StageWhisperBubble(state: whisper)
                .padding(.top, 12)
                .padding(.horizontal, 16)
        }
        .background(stageMix(p.surface1, p.accentPrimary, 0.04))
        .clipShape(RoundedRectangle(cornerRadius: p.cardRadius))
        // 静谧：动效关闭时情绪导演不发动作、调制全 0（电脑端 affective.rs set_zen_mode）
        .onAppear { StageMood.setZen(mode == .off) }
        .onChange(of: reduceMotion) { on in StageMood.setZen(stageMotionMode(reduceMotion: on) == .off) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("stage_slot")
    }
}
