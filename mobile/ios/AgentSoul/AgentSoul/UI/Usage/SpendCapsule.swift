import SwiftUI

// 花费胶囊（E33，§1.17 D spendSummary；同安卓 ui/usage/SpendCapsule.kt）：「今天 ¥x · 本月 ¥y」。
// 设置与系统子代理把它挂在设置首页「用量与花费」那一行上（点那一行进用量页，胶囊自己不响应点击）。
// 进页面读一次，之后每个回合结束、引擎重启各读一次。读不到就一直显示上一次的数：它只是个摘要。

enum SpendCapsuleText {
    /// 一段：有币种和花费写钱；没有价目（或混了币种）写 token；连 token 都没有写请求数。
    static func part(_ t: UsageSum, currency: String?) -> String {
        if let cur = currency, let cost = t.cost {
            return UsageFmt.money(cost, cur)
        }
        let tokens = UsageFmt.tokenSum(t)
        if tokens > 0 { return UsageFmt.tokens(tokens) + " token" }
        return "\(t.requests) 次请求"
    }

    static func line(_ s: SpendReport) -> String {
        "今天 \(part(s.today, currency: s.currency)) · 本月 \(part(s.month, currency: s.currency))"
    }
}

@MainActor
struct SpendCapsule: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    @State private var summary: SpendReport? = nil

    init() {}

    private func load() async {
        summary = await app.engine.spendSummary()
    }

    var body: some View {
        let text = summary.map(SpendCapsuleText.line) ?? "用量读取中…"
        Text(text)
            .font(.caption.weight(.medium))
            .foregroundStyle(p.textPrimary)
            .lineLimit(1)
            .truncationMode(.tail)
            .minimumScaleFactor(0.85)
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .background(Capsule().fill(p.accentPrimary.opacity(p.isLight ? 0.10 : 0.16)))
            .overlay(Capsule().stroke(p.hairline, lineWidth: 1))
            .accessibilityLabel("花费：" + text)
            .accessibilityIdentifier("spend_capsule")
            .task { await load() }
            // 回合结束：这一轮的请求记上了，重读
            .onReceive(bus.turnEnded) { _ in
                Task { await load() }
            }
            // 引擎重启：用量跟着数据根走，重读
            .onChange(of: bus.generation) { _ in
                Task { await load() }
            }
    }
}
