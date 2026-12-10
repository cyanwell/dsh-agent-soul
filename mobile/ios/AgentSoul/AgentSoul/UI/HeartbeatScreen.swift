import SwiftUI

// 设置 → 心跳（O-02，同安卓 Pages.kt DoctorScreen 的「立即心跳」和 Settings.kt 灵魂机制里的「心跳」卡）。
// - 「立即心跳」只用 manual（界面只用这一种，其余由 App 自己发），显示每一步的结果；「跳过」不等于通过。
// - 定时心跳：显示引擎的排期参数、系统周期任务排上没有，并写明 iOS 不保证准时（K1）。

@MainActor
struct HeartbeatScreen: View {
    let engine: EngineApi
    @ObservedObject private var scheduler = HeartbeatScheduler.shared
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    @State private var plan: HeartbeatPlan? = nil
    @State private var result: HeartbeatResult? = nil
    @State private var running = false

    private func run() {
        running = true
        Task {
            result = await engine.heartbeat(.manual, deadlineMs: nil)
            running = false
        }
    }

    private func statusLabel(_ s: String) -> String {
        switch s {
        case "ok": return "通过"
        case "warn": return "注意"
        case "error": return "出错"
        case "pending": return "跳过"
        case "info": return "信息"
        default: return s
        }
    }

    private func statusColor(_ s: String) -> Color {
        switch s {
        case "ok": return p.ok
        case "warn": return p.warn
        case "error": return p.err
        case "info": return p.info
        default: return p.textMuted
        }
    }

    /// 一行总结（同安卓「心跳：S1 ok，S2 ok」），UI 测试也看它。
    private func summary(_ r: HeartbeatResult) -> String {
        guard r.ran else { return "心跳跳过：\(r.skipped ?? "原因不明")" }
        let steps = r.steps.map { "\($0.step) \(statusLabel($0.status))" }.joined(separator: "，")
        var s = "心跳：" + (steps.isEmpty ? "没有要跑的步骤" : steps)
        if r.resumed { s += "（接着上次没跑完的继续）" }
        return s
    }

    private func autonomyLine(_ a: AutonomyResult) -> String {
        (a.acted ? "自主：动了一次" : "自主：没动") + "（\(a.reason)）"
    }

    private static let timeFormat: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "M月d日 HH:mm"
        return f
    }()

    @ViewBuilder
    private func resultRows(_ r: HeartbeatResult) -> some View {
        Text(summary(r))
            .font(.footnote)
            .foregroundStyle(r.ran ? p.textPrimary : p.warn)
            .accessibilityIdentifier("heartbeat_result")
        ForEach(r.steps.indices, id: \.self) { i in
            let s = r.steps[i]
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    Text(s.step)
                        .font(.footnote)
                        .foregroundStyle(p.textPrimary)
                    Spacer()
                    Text("\(statusLabel(s.status)) · \(s.ms) 毫秒")
                        .font(.caption)
                        .foregroundStyle(statusColor(s.status))
                }
                if !s.note.isEmpty {
                    Text(s.note)
                        .font(.caption2)
                        .foregroundStyle(p.textMuted)
                }
            }
        }
        if let a = r.autonomy {
            Text(autonomyLine(a))
                .font(.caption)
                .foregroundStyle(p.textSecondary)
        }
    }

    var body: some View {
        List {
            Section {
                Button(running ? "正在跑…" : "立即心跳") { run() }
                    .disabled(running)
                    .accessibilityIdentifier("heartbeat_now")
                if let r = result {
                    resultRows(r)
                } else if let last = bus.lastHeartbeat {
                    Text("最近一次（可能是 App 自己发的）")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                    resultRows(last)
                }
            } header: {
                Text("手动")
            } footer: {
                Text("跑一次 S1–S7：体检、读收件箱、账本校验等。状态「跳过」表示这一步没跑，不等于通过。")
            }
            Section {
                if let pl = plan ?? scheduler.plan {
                    Text("定时心跳每 \(pl.periodicMinutes) 分钟（弹性 \(pl.flexMinutes) 分钟），回到前台时距上次超过 10 分钟会补做一次；没有「错过」这回事，不追补。")
                        .font(.footnote)
                        .foregroundStyle(p.textSecondary)
                    Text(pl.autonomyEnabled ? "自主已打开：后台约每 \(pl.autonomyPeriodicMinutes) 分钟看一次（只跑 S8）。" : "自主关着（默认关闭），后台只跑定时心跳；在「设置 → 灵魂机制」里打开。")
                        .font(.footnote)
                        .foregroundStyle(p.textSecondary)
                }
                Text(scheduler.heartbeatScheduled ? "系统周期任务：已排上" : "系统周期任务：没排上")
                    .font(.footnote)
                    .foregroundStyle(scheduler.heartbeatScheduled ? p.ok : p.warn)
                    .accessibilityIdentifier("heartbeat_scheduled")
                if let e = scheduler.earliest, scheduler.heartbeatScheduled {
                    Text("下一次最早在 \(Self.timeFormat.string(from: e)) 之后（不是准点）")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                }
                if let why = scheduler.problem, !scheduler.heartbeatScheduled {
                    Text(why)
                        .font(.caption)
                        .foregroundStyle(p.warn)
                }
                if let note = scheduler.refreshStatusNote {
                    Text(note)
                        .font(.caption)
                        .foregroundStyle(p.warn)
                }
                if let w = scheduler.lastWake {
                    Text("这次打开以来，系统在 \(Self.timeFormat.string(from: w)) 叫醒过一次")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                }
            } header: {
                Text("定时心跳")
            } footer: {
                Text("iOS 由系统决定什么时候在后台叫醒 App：只能给一个「最早不早于」的时间，实际可能晚几个小时；开着低电量模式、关了「后台 App 刷新」、或者很久没打开 App 时，可能整天都不跑。每次最多跑约 25 秒，到点停在步骤边界上，下次接着做。")
            }
        }
        .scrollContentBackground(.hidden)
        .background(p.surface0)
        .navigationTitle("心跳")
        .navigationBarTitleDisplayMode(.inline)
        // 进页读一次排期；引擎重启（代数变了）重读，旧引擎上那次手动心跳的结果作废
        .task(id: bus.generation) {
            plan = await engine.heartbeatPolicy()
        }
        .onChange(of: bus.generation) { _ in result = nil }
    }
}
