import SwiftUI
import UIKit

/// 门牌原文抽屉（同安卓 ui/echo/EchoOpenSheet.kt）：给一个门牌，取回它指的原文和前后文。
/// 对话页的线索卡、记忆页的检索结果都用它（跨页面的固定接口，签名不要改）。
///
/// - 调 echoOpen(pointer:context:)，按段显示，门牌本身指的那段高亮；被截断、会话在归档里时给提示。
/// - 操作：复制门牌、复制这段正文、前后多看一些（3 → 10 → 20）、到对话里看（会话帧门牌，且传了 onOpenSession）。
/// - 打不开时写成人话（PTR_INVALID、NotFound 单独讲）；别的错误可以重试；引擎代数变了（重启过）就重取。
///
/// 用法：放在 `.sheet` 里，自带导航栏和「关闭」。用 `@EnvironmentObject` 取 AppModel（sheet 会继承环境；
/// 宿主也可以显式补一句 `.environmentObject(app)`）。
/// onOpenSession：点「到对话里看」时先关掉抽屉，再回调会话 id 和门牌指的第一帧的 seq（不知道是 nil）。
/// 不在对话页时可以用 `ChatSessionJump.shared.open(sessionId:seq:app:)` 切到对话页并跳到那一帧。
@MainActor
struct EchoOpenSheet: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var bus = EngineBus.shared
    @ObservedObject private var titles = SessionTitles.shared
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss

    let pointer: String
    let onOpenSession: ((_ sessionId: String, _ seq: UInt64?) -> Void)?

    /// 「前后多看一些」的档位；契约上限 20。
    private static let contextSteps: [UInt32] = [3, 10, 20]

    @State private var context: UInt32 = 3
    @State private var loading = false
    @State private var passage: EchoPassage? = nil
    @State private var failure: Failure? = nil
    @State private var sessionTitle: String? = nil
    @State private var notice: String? = nil
    /// 每取一次加一：换门牌、加大前后文时，晚回来的旧结果不盖掉新的。
    @State private var serial = 0

    init(pointer: String, onOpenSession: ((_ sessionId: String, _ seq: UInt64?) -> Void)? = nil) {
        self.pointer = pointer
        self.onOpenSession = onOpenSession
    }

    /// 门牌打不开时给人看的说明。retryable 为 false 的（门牌不对、东西不在了）重试也没用，不给重试。
    struct Failure: Equatable {
        let title: String
        let detail: String
        let retryable: Bool
    }

    /// 门牌打不开的说法：PTR_INVALID 和 NotFound 单独讲清楚（UI-CONTRACT §1.17 A）。
    static func failure(of error: Error) -> Failure {
        guard let e = error as? EngineError else {
            return Failure(title: "没打开", detail: describeError(error), retryable: true)
        }
        switch e.code ?? "" {
        case EngineErrorCode.ptrInvalid:
            return Failure(
                title: "这个门牌打不开",
                detail: "门牌格式不对，或者指向书房以外的地方。能打开的门牌有三种："
                    + "v4log:<会话>#seq=<n>（对话里的一帧）、墨:<行号>（账本的一行）、file:soul/<路径>:<行>（书房文件的一行）。"
                    + "\n引擎的说法：\(e.message)",
                retryable: false
            )
        case EngineErrorCode.notFound:
            return Failure(
                title: "原文已经不在了",
                detail: "门牌格式没错，但它指的东西找不到：会话可能已经删掉了，或者账本、文件里没有这一行。（\(e.message)）",
                retryable: false
            )
        case EngineErrorCode.engineClosed:
            return Failure(title: "引擎刚重启过", detail: "原文要从新引擎上重新取，点「重试」。", retryable: true)
        default:
            return Failure(title: "没打开", detail: e.message, retryable: true)
        }
    }

    private var ledgerName: String {
        let n = app.status?.ledgerName ?? ""
        return n.isEmpty ? defaultLedgerName : n
    }

    /// 前后各几条的单位。
    private func unit(_ o: EchoPassage) -> String {
        o.kind == .frames ? "帧" : "行"
    }

    /// 来源：会话标题（或会话 id 尾巴）、账本第几行、书房文件路径。
    private func sourceLabel(_ o: EchoPassage) -> String {
        switch o.kind {
        case .frames:
            if let t = sessionTitle, !t.isEmpty { return "会话「\(t)」" }
            return "会话 " + String(o.source.suffix(10))
        case .ledger:
            return "\(ledgerName) 第 \(o.source) 行"
        case .file:
            return "书房 · " + ChatEcho.docDisplayPath(o.source)
        }
    }

    /// 下一档前后文；已经最多了是 nil。整个书房文件（门牌没带行号）没有前后文可加。
    private func nextContext(_ o: EchoPassage) -> UInt32? {
        if o.kind == .file && ChatEcho.docOfPtr(o.ptr)?.line == nil { return nil }
        return Self.contextSteps.first(where: { $0 > context })
    }

    /// 门牌指的那几段的正文（「复制这段正文」用）；还没取到是空串。
    private var focusText: String {
        guard let o = passage else { return "" }
        return o.segments.filter { $0.focus }.map { $0.text }.joined(separator: "\n\n")
    }

    /// 「到对话里看」去哪：会话帧门牌拆出会话 id 和第一帧；拆不出来就用来源里的会话 id。不是会话帧是 nil。
    private func sessionTarget(_ o: EchoPassage) -> (sessionId: String, seq: UInt64?)? {
        guard o.kind == .frames else { return nil }
        if let s = ChatEcho.sessionOfPtr(o.ptr) { return s }
        return (o.source, nil)
    }

    var body: some View {
        NavigationStack {
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 10) {
                        header
                        if let f = failure {
                            failureCard(f)
                        }
                        actions
                        Divider()
                        segments
                    }
                    .padding(16)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("echo_sheet")
                }
                // 打开或加大前后文后，滚到门牌指的那段（上面留一段前文）
                .onChange(of: passage) { o in
                    guard let o = o, let i = o.segments.firstIndex(where: { $0.focus }) else { return }
                    let target = "seg-\(max(0, i - 1))"
                    Task { @MainActor in
                        try? await Task.sleep(nanoseconds: 60_000_000)
                        proxy.scrollTo(target, anchor: .top)
                    }
                }
            }
            .background(p.surface0.ignoresSafeArea())
            .navigationTitle("门牌原文")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("关闭") { dismiss() }
                        .accessibilityIdentifier("echo_sheet_close")
                }
                ToolbarItem(placement: .navigationBarTrailing) {
                    if loading {
                        ProgressView()
                            .controlSize(.small)
                    }
                }
            }
            .task { await load(context: Self.contextSteps[0]) }
            // 引擎重启过（方舟导回之后）：从新引擎上重取，取不到就显示原因
            .onChange(of: bus.generation) { _ in
                Task { await load(context: context) }
            }
        }
    }

    // —— 各块 ——

    @ViewBuilder
    private var header: some View {
        // 门牌可以长按选中复制一部分；整条复制用下面的按钮
        Text(passage?.ptr ?? pointer)
            .font(.callout.monospaced())
            .foregroundStyle(p.textPrimary)
            .textSelection(.enabled)
            .accessibilityIdentifier("echo_sheet_ptr")
        if let o = passage {
            let scope = ChatEcho.scope(of: o.kind)
            HStack(spacing: 6) {
                ChatEchoBadge(text: ChatEcho.surfaceLabel(scope), color: ChatEcho.surfaceColor(scope, p))
                if o.archived {
                    ChatEchoBadge(text: "会话在归档里", color: p.warn)
                        .accessibilityIdentifier("echo_sheet_archived")
                }
                ChatEchoBadge(text: "前后各 \(context) \(unit(o))", color: p.textMuted)
            }
            Text(sourceLabel(o))
                .font(.footnote)
                .foregroundStyle(p.textSecondary)
                .accessibilityIdentifier("echo_sheet_source")
            if o.archived {
                Text("这个会话已经收进归档区，原文照样能看。")
                    .font(.caption)
                    .foregroundStyle(p.warn)
            }
            if o.truncated {
                Text("太长了，只显示了一部分。（门牌指的这段最多 12000 字，前后文每段最多 1500 字，合计最多 40000 字；一次最多 50 帧。）")
                    .font(.caption)
                    .foregroundStyle(p.warn)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("echo_sheet_truncated")
            }
        }
        if let n = notice {
            Text(n)
                .font(.caption)
                .foregroundStyle(p.ok)
                .accessibilityIdentifier("echo_sheet_notice")
        }
    }

    private func failureCard(_ f: Failure) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(f.title)
                .font(.subheadline.bold())
                .foregroundStyle(p.err)
            Text(f.detail)
                .font(.footnote)
                .foregroundStyle(p.textPrimary)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if f.retryable {
                Button("重试") {
                    Task { await load(context: context) }
                }
                .buttonStyle(.bordered)
                .disabled(loading)
                .accessibilityIdentifier("echo_sheet_retry")
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 10)
        .padding(.leading, 14)
        .padding(.trailing, 10)
        .background(RoundedRectangle(cornerRadius: 8).fill(p.surface1))
        .overlay(alignment: .leading) {
            Rectangle().fill(p.err).frame(width: 3)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("echo_sheet_error")
    }

    @ViewBuilder
    private var actions: some View {
        let focus = focusText
        HStack(spacing: 8) {
            Button("复制门牌") {
                UIPasteboard.general.string = passage?.ptr ?? pointer
                flash("已复制门牌")
            }
            .accessibilityIdentifier("echo_copy_ptr")
            if !focus.isEmpty {
                Button("复制这段正文") {
                    UIPasteboard.general.string = focus
                    flash("已复制这段正文")
                }
                .accessibilityIdentifier("echo_copy_text")
            }
        }
        .buttonStyle(.bordered)
        .controlSize(.small)
        if let o = passage {
            let next = nextContext(o)
            let session = sessionTarget(o)
            if next != nil || (session != nil && onOpenSession != nil) {
                HStack(spacing: 8) {
                    if let n = next {
                        Button("前后多看一些") {
                            Task { await load(context: n) }
                        }
                        .disabled(loading)
                        .accessibilityIdentifier("echo_more_context")
                    }
                    if let s = session, let go = onOpenSession {
                        Button("到对话里看") {
                            dismiss()
                            go(s.sessionId, s.seq)
                        }
                        .accessibilityIdentifier("echo_goto_chat")
                    }
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }
            if next == nil {
                Text("前后文已经是最多的了（各 \(context) 条）。")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
        }
    }

    @ViewBuilder
    private var segments: some View {
        if let o = passage {
            if o.segments.isEmpty {
                Text("这个门牌下面没有正文。")
                    .font(.footnote)
                    .foregroundStyle(p.textMuted)
                    .padding(.vertical, 10)
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(Array(o.segments.enumerated()), id: \.offset) { i, s in
                        segmentRow(i, s)
                            .id("seg-\(i)")
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("echo_segments")
            }
        } else if loading {
            HStack(spacing: 6) {
                ProgressView()
                    .controlSize(.small)
                Text("正在取原文…")
                    .font(.footnote)
                    .foregroundStyle(p.textMuted)
            }
            .padding(.vertical, 10)
        }
    }

    /// 一段原文：标签（如「#12 · user」）加正文；门牌指的那段左边加色条、底色略亮。正文可以长按选中复制。
    /// 门牌指的那段标识是 echo_seg_focus，别的是 echo_seg_<序号>。
    private func segmentRow(_ i: Int, _ s: EchoPassageSegment) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Text(s.label)
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
                    .lineLimit(2)
                if s.focus {
                    ChatEchoBadge(text: "门牌指的这段", color: p.accentPrimary)
                }
            }
            Text(s.text)
                .font(s.focus ? .body : .footnote)
                .foregroundStyle(s.focus ? p.textPrimary : p.textSecondary)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.leading, 11)
        .padding(.trailing, 10)
        .padding(.vertical, 8)
        .background(s.focus ? p.accentPrimary.opacity(p.isLight ? 0.10 : 0.16) : Color.clear)
        .overlay(alignment: .leading) {
            Rectangle().fill(s.focus ? p.accentPrimary : p.hairline).frame(width: 3)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(s.focus ? "echo_seg_focus" : "echo_seg_\(i)")
    }

    // —— 取原文 ——

    /// 取一次。同一个门牌加大前后文时，先留着已经显示的内容，取回来再换，不闪成空白。
    private func load(context ctx: UInt32) async {
        serial += 1
        let mine = serial
        loading = true
        failure = nil
        let ptr = pointer
        do {
            let o = try await app.engine.echoOpen(pointer: ptr, context: ctx)
            guard mine == serial else { return }
            context = ctx
            if o.kind == .frames {
                sessionTitle = await title(ofSession: o.source)
                guard mine == serial else { return }
            }
            passage = o
            loading = false
        } catch {
            guard mine == serial else { return }
            failure = Self.failure(of: error)
            loading = false
        }
    }

    /// 会话的标题：本机改过名的用本机的，否则用引擎里的；找不到是 nil（来源就写会话 id 尾巴）。
    private func title(ofSession sid: String) async -> String? {
        if let local = titles.titles[sid] { return local }
        // 只是来源上的一个名字：取不到不报错，退回会话 id 尾巴
        guard let list = try? await app.engine.listSessions(),
              let s = list.first(where: { $0.id == sid }) else { return nil }
        return titles.title(s)
    }

    /// 一句短提示，2 秒后收起。
    private func flash(_ text: String) {
        notice = text
        Task { @MainActor in
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            if notice == text { notice = nil }
        }
    }
}
