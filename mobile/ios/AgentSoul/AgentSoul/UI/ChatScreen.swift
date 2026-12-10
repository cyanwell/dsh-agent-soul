import SwiftUI

/// 底栏「对话」。
@MainActor
struct ChatScreen: View {
    @EnvironmentObject private var app: AppModel

    var body: some View {
        ChatContent(engine: app.engine)
    }
}

@MainActor
struct ChatContent: View {
    @EnvironmentObject private var app: AppModel
    @StateObject private var model: ChatModel
    @ObservedObject private var titles = SessionTitles.shared
    @Environment(\.palette) private var p
    @State private var showSessions = false

    init(engine: EngineApi) {
        _model = StateObject(wrappedValue: ChatModel(engine: engine))
    }

    private var approvalShown: Binding<Bool> {
        Binding(
            get: { model.approval != nil },
            set: { shown in
                if !shown { model.approval = nil }
            }
        )
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                if let r = model.readiness, !r.ready {
                    NotReadyBanner(reason: r.reason) { app.tab = .settings }
                }
                messages
                if let l = model.live {
                    Text(phaseLabel(l.phase))
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 12)
                        .accessibilityIdentifier("chat_phase")
                }
                ErrorLine(text: model.error) { model.error = nil }
                    .padding(.horizontal, 12)
                composer
            }
            .background(p.surface0.ignoresSafeArea())
            .navigationTitle(model.currentTitle)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .navigationBarLeading) {
                    Button {
                        showSessions = true
                    } label: {
                        Image(systemName: "list.bullet")
                    }
                    .accessibilityLabel("会话列表")
                    .accessibilityIdentifier("chat_sessions")
                }
                ToolbarItem(placement: .navigationBarTrailing) {
                    Button {
                        Task { await model.newSession() }
                    } label: {
                        Image(systemName: "square.and.pencil")
                    }
                    .disabled(model.live != nil)
                    .accessibilityLabel("新会话")
                    .accessibilityIdentifier("chat_new_session")
                }
            }
            .sheet(isPresented: $showSessions) {
                SessionListView(model: model)
                    .soulThemed()
            }
            .sheet(item: $model.ask) { a in
                AskSheet(prompt: a) { reply in model.answer(a, reply) }
                    .soulThemed()
            }
            .alert("需要你批准", isPresented: approvalShown, presenting: model.approval) { req in
                Button("批准") { model.approve(req, true) }
                    .accessibilityIdentifier("approve_button")
                Button("拒绝", role: .cancel) { model.approve(req, false) }
            } message: { req in
                Text("能力等级 \(req.level) · 工具：\(req.tool)\n\(req.argsPreview)\n\(req.expiresInSec) 秒内有效；批准一次只对这一次调用有效。")
            }
            .task { await model.start() }
        }
    }

    private var messages: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    if model.items.isEmpty && model.live == nil {
                        Text("新对话空间")
                            .font(.callout)
                            .foregroundStyle(p.textMuted)
                            .frame(maxWidth: .infinity)
                            .padding(.top, 40)
                    }
                    ForEach(model.items) { item in
                        ChatItemView(item: item)
                            .id(item.id)
                    }
                    if let l = model.live {
                        LiveTurnView(live: l)
                            .id("live")
                    }
                    Color.clear
                        .frame(height: 1)
                        .id("bottom")
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
            }
            .scrollDismissesKeyboard(.interactively)
            .onChange(of: model.items.count) { _ in
                proxy.scrollTo("bottom", anchor: .bottom)
            }
            .onChange(of: model.live?.text.count ?? -1) { _ in
                proxy.scrollTo("bottom", anchor: .bottom)
            }
            .onChange(of: model.live?.tools.count ?? -1) { _ in
                proxy.scrollTo("bottom", anchor: .bottom)
            }
            .accessibilityIdentifier("chat_list")
        }
    }

    private var composer: some View {
        let ready = model.readiness?.ready ?? false
        let isLive = model.live != nil
        let placeholder = !ready ? "模型没配好" : (isLive ? "插话纠偏……" : "说点什么")
        let empty = model.input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return HStack(alignment: .bottom, spacing: 8) {
            TextField(placeholder, text: $model.input, axis: .vertical)
                .lineLimit(1...5)
                .textFieldStyle(.roundedBorder)
                .disabled(!ready)
                .accessibilityIdentifier("chat_input")
            if isLive {
                Button("停止") { model.stop() }
                    .buttonStyle(.bordered)
                    .tint(p.err)
                    .accessibilityIdentifier("chat_stop")
            }
            Button(isLive ? "插话" : "发送") { model.send() }
                .buttonStyle(.borderedProminent)
                .disabled(!ready || empty)
                .accessibilityIdentifier("chat_send")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(p.surface1)
    }
}

/// 模型没配好时的横幅（同安卓「还不能对话 · 模型没配好 · 去设置」）。
struct NotReadyBanner: View {
    @Environment(\.palette) private var p
    let reason: String?
    let onGo: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text("还不能对话")
                    .font(.subheadline.bold())
                Text(reason ?? "模型没配好")
                    .font(.caption)
            }
            .foregroundStyle(p.warn)
            Spacer()
            Button("去设置", action: onGo)
                .buttonStyle(.bordered)
                .accessibilityIdentifier("chat_go_settings")
        }
        .padding(10)
        .background(p.surface2)
        .accessibilityIdentifier("chat_not_ready")
    }
}

struct ChatItemView: View {
    let item: ChatItem

    var body: some View {
        switch item {
        case let .single(f):
            FrameRow(frame: f)
        case let .tools(_, calls):
            ToolGroupView(calls: calls)
        }
    }
}

struct FrameRow: View {
    @Environment(\.palette) private var p
    let frame: FrameItem

    var body: some View {
        switch frame.kind {
        case "user":
            UserBubble(text: frame.text, steer: frame.steer)
        case "assistant":
            AssistantText(text: frame.text)
        case "error":
            NoticeCard(title: "出错了", text: frame.text, color: p.err)
        case "summary":
            CheckpointCard(text: frame.text)
        case "event":
            NoticeCard(title: eventLabel(frame.subKind), text: frame.text, color: p.info)
        default:
            EmptyView()
        }
    }
}

struct UserBubble: View {
    @Environment(\.palette) private var p
    let text: String
    var steer = false

    var body: some View {
        HStack {
            Spacer(minLength: 40)
            VStack(alignment: .trailing, spacing: 2) {
                if steer {
                    Text("实时插话")
                        .font(.caption2)
                        .foregroundStyle(p.textMuted)
                }
                Text(text)
                    .font(.body)
                    .foregroundStyle(p.isLight ? Color.white : p.surface0)
                    .textSelection(.enabled)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(RoundedRectangle(cornerRadius: 14).fill(p.accentPrimary))
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("user_bubble")
    }
}

struct AssistantText: View {
    @Environment(\.palette) private var p
    let text: String
    var streaming = false

    var body: some View {
        Text(markdownText(text))
            .font(.body)
            .foregroundStyle(p.textPrimary)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(RoundedRectangle(cornerRadius: 14).fill(p.surface1))
            .accessibilityIdentifier(streaming ? "assistant_streaming" : "assistant_text")
    }
}

struct NoticeCard: View {
    @Environment(\.palette) private var p
    let title: String
    let text: String
    let color: Color

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.footnote.bold())
                .foregroundStyle(color)
            if !text.isEmpty {
                Text(text)
                    .font(.footnote)
                    .foregroundStyle(p.textSecondary)
                    .textSelection(.enabled)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(RoundedRectangle(cornerRadius: 10).fill(p.surface1))
        .overlay(alignment: .leading) {
            Rectangle().fill(color).frame(width: 3)
        }
        .accessibilityIdentifier("notice_card")
    }
}

/// 换气检查点：默认折叠（同安卓 CheckpointCard）。
struct CheckpointCard: View {
    @Environment(\.palette) private var p
    let text: String
    @State private var expanded = false

    var body: some View {
        DisclosureGroup(isExpanded: $expanded) {
            Text(text)
                .font(.footnote)
                .foregroundStyle(p.textSecondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, 4)
        } label: {
            Text("检查点 · 上下文换气整理（\(text.count) 字）")
                .font(.footnote)
                .foregroundStyle(p.textPrimary)
        }
        .padding(10)
        .background(RoundedRectangle(cornerRadius: 10).fill(p.surface1))
        .accessibilityIdentifier("checkpoint_card")
    }
}

/// 一组工具调用：默认折叠，标题是「执行耗时 … · N 次工具调用」。
struct ToolGroupView: View {
    @Environment(\.palette) private var p
    let calls: [ToolRun]
    @State private var expanded = false

    var body: some View {
        DisclosureGroup(isExpanded: $expanded) {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(calls) { c in
                    ToolRow(call: c)
                }
            }
            .padding(.top, 6)
        } label: {
            Text(toolGroupSummary(calls))
                .font(.footnote)
                .foregroundStyle(p.textSecondary)
        }
        .padding(10)
        .background(RoundedRectangle(cornerRadius: 10).fill(p.surface1))
        .accessibilityIdentifier("tool_group")
    }
}

struct ToolRow: View {
    @Environment(\.palette) private var p
    let call: ToolRun

    private var statusColor: Color {
        switch call.status {
        case .running: return p.info
        case .ok, .done: return p.ok
        case .failed: return p.err
        case .denied: return p.warn
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(call.name)
                    .font(.footnote.monospaced())
                    .foregroundStyle(p.textPrimary)
                Spacer()
                Text(toolStatusLabel(call.status))
                    .font(.caption2)
                    .foregroundStyle(statusColor)
            }
            if !call.args.isEmpty {
                Text("入参：" + call.args)
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
                    .lineLimit(3)
            }
            if let r = call.result, !r.isEmpty {
                Text("摘要：" + r)
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
                    .lineLimit(4)
            }
            if let level = call.level {
                Text("能力等级 \(level)")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
        }
    }
}

/// 思考过程：默认折叠（同安卓 ReasoningBlock）。
struct ReasoningBlock: View {
    @Environment(\.palette) private var p
    let text: String
    let live: Bool
    @State private var expanded = false

    private var title: String {
        "深度思考 · " + (live ? "推理中" : "推理过程") + "（\(text.count) 字）"
    }

    var body: some View {
        DisclosureGroup(isExpanded: $expanded) {
            Text(text)
                .font(.footnote)
                .foregroundStyle(p.textMuted)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, 4)
        } label: {
            Text(title)
                .font(.footnote)
                .foregroundStyle(p.textSecondary)
        }
        .padding(10)
        .background(RoundedRectangle(cornerRadius: 10).fill(p.surface1))
        .accessibilityIdentifier("reasoning_block")
    }
}

/// 进行中的回合：用户这句、思考、工具、流式回复。
struct LiveTurnView: View {
    @Environment(\.palette) private var p
    let live: LiveState

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            UserBubble(text: live.userText)
            if !live.reasoning.isEmpty {
                ReasoningBlock(text: live.reasoning, live: true)
            }
            if !live.tools.isEmpty {
                ToolGroupView(calls: live.tools)
            }
            if live.text.isEmpty {
                HStack(spacing: 6) {
                    ProgressView()
                        .controlSize(.small)
                    Text("正在组织回复")
                        .font(.footnote)
                        .foregroundStyle(p.textMuted)
                }
            } else {
                AssistantText(text: live.text, streaming: true)
            }
        }
        .accessibilityIdentifier("live_turn")
    }
}

/// 灵魂问你（ask_user）：选项、自定义回答、不回答。
@MainActor
struct AskSheet: View {
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    let prompt: AskPrompt
    let onReply: (AskReply) -> Void
    @State private var custom = ""

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Text(prompt.question)
                        .font(.body)
                        .foregroundStyle(p.textPrimary)
                } header: {
                    Text("待你拍板 · ask_user")
                }
                if !prompt.options.isEmpty {
                    Section {
                        ForEach(Array(prompt.options.enumerated()), id: \.offset) { i, option in
                            Button(option) {
                                onReply(.choice(i))
                                dismiss()
                            }
                            .accessibilityIdentifier("ask_option_\(i)")
                        }
                    }
                }
                if prompt.allowFreeText || prompt.options.isEmpty {
                    Section {
                        TextField("输入自定义回答…", text: $custom, axis: .vertical)
                            .lineLimit(1...4)
                            .accessibilityIdentifier("ask_text")
                        Button("回答") {
                            onReply(.text(custom))
                            dismiss()
                        }
                        .disabled(custom.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        .accessibilityIdentifier("ask_submit")
                    }
                }
            }
            .navigationTitle("等你回答")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("不回答") {
                        onReply(.dismissed)
                        dismiss()
                    }
                }
            }
        }
        .interactiveDismissDisabled()
    }
}
