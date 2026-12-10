import PhotosUI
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
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    @State private var showSessions = false
    @State private var picked: [PhotosPickerItem] = []
    @State private var viewing: ViewedImage? = nil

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

    /// 当前会话待处理的中断（G01）；有回合在跟时不显示。
    private var pending: PendingTurn? {
        guard model.live == nil, let id = model.currentId else { return nil }
        return bus.pendingInterrupts.first { $0.sessionId == id }
    }

    /// 当前模型明确不收图片（不知道时按能收处理，发出去由引擎拦）。
    private var noVision: Bool {
        model.profile?.supportsVision == false
    }

    private var imageSource: FrameImageSource? {
        guard let sid = model.currentId else { return nil }
        return FrameImageSource(engine: model.engine, sessionId: sid)
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                topBanners
                messages
                bottomStrips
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
                    // 回合在跑时也能开新会话：原来那个回合照常跑，只是不再跟着显示（G05）
                    Button {
                        Task { await model.newSession() }
                    } label: {
                        Image(systemName: "square.and.pencil")
                    }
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
            .sheet(item: $viewing) { target in
                ChatImageViewer(engine: model.engine, target: target)
                    .soulThemed()
            }
            .alert("需要你批准", isPresented: approvalShown, presenting: model.approval) { req in
                Button("批准") { model.approve(req, true) }
                    .accessibilityIdentifier("approve_button")
                Button("拒绝", role: .cancel) { model.approve(req, false) }
            } message: { req in
                Text("能力等级 \(req.level) · 工具：\(req.tool)\n\(req.argsPreview)\n\(req.expiresInSec) 秒内有效；批准一次只对这一次调用有效。")
            }
            .onChange(of: picked) { items in
                guard !items.isEmpty else { return }
                model.addPhotos(items)
                picked = []
            }
            .task { await model.start() }
            .onDisappear { model.pageHidden() }
            // 点了后台通知（G13）：AppModel 记下要打开的会话，这里打开后清掉
            .onReceive(app.$chatSessionRequest) { req in
                guard let id = req else { return }
                app.chatSessionRequest = nil
                Task { await model.open(id) }
            }
        }
    }

    /// 顶部：模型没配好、续跑 / 放弃（G01）、肺活量条（G07）。
    @ViewBuilder
    private var topBanners: some View {
        if let r = model.readiness, !r.ready {
            NotReadyBanner(reason: r.reason) { app.tab = .settings }
        }
        if let pend = pending {
            ChatPendingBanner(
                pending: pend,
                busy: model.resolving,
                onResume: { model.resolve(.resume) },
                onAbandon: { model.resolve(.abandon) }
            )
        }
        if let v = model.vitals, v.windowTokens > 0 {
            ChatLungBar(vitals: v, compacting: model.compacting, busy: model.live != nil) { useModel in
                model.compact(useModel: useModel)
            }
        }
    }

    /// 列表和输入框之间：回合状态、短提示、错误、视觉门禁、附件条。
    @ViewBuilder
    private var bottomStrips: some View {
        if let l = model.live {
            Text(phaseLabel(l.phase))
                .font(.caption)
                .foregroundStyle(p.textMuted)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 12)
                .accessibilityIdentifier("chat_phase")
        }
        ChatNoticeLine(text: model.notice)
        ErrorLine(text: model.error) { model.error = nil }
            .padding(.horizontal, 12)
        if noVision && (model.visionGateShown || !model.attachments.isEmpty) {
            ChatVisionGate(
                modelName: model.profile?.name ?? "当前模型",
                onOpenSettings: {
                    model.visionGateShown = false
                    app.tab = .settings
                },
                onClose: { model.visionGateShown = false }
            )
        }
        if !model.attachments.isEmpty {
            ChatAttachmentStrip(images: model.attachments) { id in
                model.removeAttachment(id)
            }
        }
    }

    private var messages: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    if model.hasMore && model.frameCount < ChatModel.maxFrames {
                        earlierButton
                            .id("earlier")
                    }
                    if model.items.isEmpty && model.live == nil && !model.hasMore {
                        Text("新对话空间")
                            .font(.callout)
                            .foregroundStyle(p.textMuted)
                            .frame(maxWidth: .infinity)
                            .padding(.top, 40)
                    }
                    ForEach(model.items) { item in
                        ChatItemView(item: item, images: imageSource) { seq, index in
                            if let sid = model.currentId {
                                viewing = ViewedImage(sessionId: sid, seq: seq, index: index)
                            }
                        }
                        .id(item.id)
                    }
                    if let l = model.live {
                        LiveTurnView(live: l, blocks: model.liveBlocks)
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
            // 只在末尾有新内容时跟到底：往前翻（加载更早）时最后一条不变，不会被拽下去。
            // 刚打开会话时懒加载列表还没排好，过一会儿再到底一次
            .onChange(of: model.items.last?.id) { _ in
                proxy.scrollTo("bottom", anchor: .bottom)
                Task { @MainActor in
                    try? await Task.sleep(nanoseconds: 80_000_000)
                    proxy.scrollTo("bottom", anchor: .bottom)
                }
            }
            .onChange(of: model.live?.text.utf8.count ?? -1) { _ in
                proxy.scrollTo("bottom", anchor: .bottom)
            }
            .onChange(of: model.live?.tools.count ?? -1) { _ in
                proxy.scrollTo("bottom", anchor: .bottom)
            }
            .onChange(of: model.scrollRequest) { request in
                guard let target = request?.target else { return }
                // 加载更早：等这一轮布局排好再滚回原来那条；懒加载列表的估高不准，过一会儿再对一次
                Task { @MainActor in
                    try? await Task.sleep(nanoseconds: 30_000_000)
                    proxy.scrollTo(target, anchor: .top)
                    try? await Task.sleep(nanoseconds: 150_000_000)
                    proxy.scrollTo(target, anchor: .top)
                }
            }
            .accessibilityIdentifier("chat_list")
        }
    }

    /// 列表顶部「加载更早」（G04）。
    private var earlierButton: some View {
        let label: String = model.loadingEarlier ? "加载中……" : "加载更早的历史（当前 \(model.frameCount) 帧）"
        return Button {
            Task { await model.loadEarlier() }
        } label: {
            Text(label)
                .font(.footnote)
        }
        .buttonStyle(.bordered)
        .controlSize(.small)
        .disabled(model.loadingEarlier)
        .frame(maxWidth: .infinity)
        .padding(.vertical, 4)
        .accessibilityIdentifier("chat_load_earlier")
    }

    private var composer: some View {
        let ready = model.readiness?.ready ?? false
        let isLive = model.live != nil
        let placeholder = !ready ? "模型没配好" : (isLive ? "插话纠偏……" : "说点什么")
        let empty = model.input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        // 只有图也能发（回合在跑时插话只收文字）；换气期间对同一会话开回合会报正忙，发送置灰
        let hasContent = !empty || (!isLive && !model.attachments.isEmpty)
        let canSend = ready && !model.compacting && hasContent
        return HStack(alignment: .bottom, spacing: 8) {
            attachButton(ready: ready, isLive: isLive)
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
                .disabled(!canSend)
                .accessibilityIdentifier("chat_send")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(p.surface1)
    }

    /// 附件入口（G06）。当前模型不收图片时置灰，点了只显示视觉门禁，不打开相册（§1.10：不能只靠捕获错误）。
    @ViewBuilder
    private func attachButton(ready: Bool, isLive: Bool) -> some View {
        if noVision {
            Button {
                model.visionGateShown = true
            } label: {
                Image(systemName: "photo")
                    .font(.system(size: 20))
                    .foregroundStyle(p.textMuted.opacity(0.45))
            }
            .padding(.bottom, 6)
            .accessibilityLabel("贴图（这个模型不收图片）")
            .accessibilityIdentifier("chat_attach")
        } else {
            PhotosPicker(
                selection: $picked,
                maxSelectionCount: max(1, ImageLimits.maxCount - model.attachments.count),
                matching: .images
            ) {
                Image(systemName: model.loadingImages ? "hourglass" : "photo")
                    .font(.system(size: 20))
            }
            .disabled(!ready || isLive || model.loadingImages || model.attachments.count >= ImageLimits.maxCount)
            .padding(.bottom, 6)
            .accessibilityLabel("贴图")
            .accessibilityIdentifier("chat_attach")
        }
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
    /// 取历史帧里的图用；没有就不显示缩略图。
    var images: FrameImageSource? = nil
    /// 点了历史帧里的第几张图（帧号、从 0 开始的序号）。
    var onImage: (UInt64, Int) -> Void = { _, _ in }

    var body: some View {
        switch item {
        case let .single(f):
            FrameRow(frame: f, images: images, onImage: onImage)
        case let .tools(_, calls):
            ToolGroupView(calls: calls)
        }
    }
}

struct FrameRow: View {
    @Environment(\.palette) private var p
    let frame: FrameItem
    var images: FrameImageSource? = nil
    var onImage: (UInt64, Int) -> Void = { _, _ in }

    var body: some View {
        switch frame.kind {
        case "user":
            VStack(alignment: .trailing, spacing: 6) {
                if !frame.text.isEmpty || frame.images == 0 {
                    UserBubble(text: frame.text, steer: frame.steer)
                }
                if frame.images > 0, let src = images {
                    ChatFrameImages(source: src, seq: frame.seq, count: Int(frame.images)) { index in
                        onImage(frame.seq, index)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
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

/// 助手回复：块级 Markdown（G03）。历史消息按原文解析（有缓存）；流式回复用后台解析好的块。
struct AssistantText: View {
    @Environment(\.palette) private var p
    let text: String
    /// 流式回复已经在后台解析好的块；nil 就按 text 现解析。
    var blocks: [MdBlock]? = nil
    var streaming = false

    var body: some View {
        MarkdownBody(blocks: blocks ?? MarkdownCache.blocks(text))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(RoundedRectangle(cornerRadius: 14).fill(p.surface1))
            .accessibilityElement(children: .contain)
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
            // 检查点正文是 Markdown 风格的纯文本（§1.11）
            MarkdownBody(blocks: MarkdownCache.blocks(text))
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

/// 进行中的回合：用户这句（续跑、接回时那一句已经在历史里，不再显示）、思考、工具、流式回复。
struct LiveTurnView: View {
    @Environment(\.palette) private var p
    let live: LiveState
    /// 后台解析好的 Markdown 块；还没解析出来时按原文显示。
    var blocks: [MdBlock] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if !live.userText.isEmpty {
                UserBubble(text: live.userText)
            }
            if live.imageCount > 0 {
                Text("附 \(live.imageCount) 张图")
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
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
                AssistantText(
                    text: live.text,
                    blocks: blocks.isEmpty ? [MdBlock.paragraph(live.text)] : blocks,
                    streaming: true
                )
            }
        }
        .accessibilityElement(children: .contain)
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
