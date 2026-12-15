import PhotosUI
import SwiftUI

/// 底栏「对话」。
@MainActor
struct ChatScreen: View {
    @EnvironmentObject private var app: AppModel
    /// 远程灵魂（§1.18 H）：对话页按「本机 / 远程」分流。电脑离线也不落回本机灵魂，要用本机由用户自己点切换。
    @AppStorage(RemoteSoulPrefs.Keys.mode) private var remoteMode = false

    var body: some View {
        if remoteMode {
            RemoteChatScreen()
        } else {
            ChatContent(engine: app.engine)
        }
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
    /// 会话级模型弹层（A32 / F05）。
    @State private var showModelSheet = false
    /// 点了线索卡：门牌原文抽屉。
    @State private var echoTarget: ChatEchoTarget? = nil
    /// 已经处理过的跨页面跳转（ChatSessionJump）序号。
    @State private var jumpSerial = 0
    /// 上一轮的上下文统计（三段式肺活量、六槽，U-01 / U-23）。
    @State private var lungStats: ContextSlots? = nil
    /// 换气时间轴弹层（U-24）。
    @State private var showTimeline = false
    /// 聚焦弹层、编译清单弹层（FFI 20 §1.20 A、D）。
    @State private var showFocus = false
    @State private var showCompile = false

    init(engine: EngineApi) {
        _model = StateObject(wrappedValue: ChatModel(engine: engine))
    }

    /// 标题下面一行：这个会话现在用哪个模型（会话单独选的，还是跟随全局）。
    private var modelLine: String {
        if let m = model.sessionModel {
            return "会话：\(m.provider) / \(m.model)" + ChatModelText.think(m.reasoningEffort)
        }
        if let r = model.readiness, r.ready {
            return "跟随全局：\(r.provider) / \(r.model)" + ChatModelText.think(r.reasoningEffort)
        }
        return "模型没配好"
    }

    /// 输入框下面模型胶囊上的字；nil = 模型没配好。
    private var modelChip: String? {
        if let m = model.sessionModel { return "会话：" + m.model }
        if let r = model.readiness, r.ready { return "全局：" + r.model }
        return nil
    }

    /// 当前会话的主动想起线索摆在哪（FFI 17，不落帧）：挂在那一轮用户消息下面；还没对上号的放进行中回合的最上面。
    private var recallPlacement: ChatRecallPlacement {
        guard let sid = model.currentId, let hints = bus.recalls[sid], !hints.isEmpty else { return ChatRecallPlacement() }
        return ChatRecall.place(hints, anchors: model.recallAnchors, items: model.items, liveTurnId: model.liveTurnId)
    }

    /// 某个会话在本机看到的标题（改过名的用本机的）；不在列表里是 nil。
    private func sessionTitle(_ sid: String) -> String? {
        model.sessions.first(where: { $0.id == sid }).map { titles.title($0) }
    }

    private func recallCard(_ h: RecallHint) -> ChatRecallCard {
        let title = h.sessionId.flatMap { sessionTitle($0) }
        return ChatRecallCard(hint: h, meta: ChatRecall.meta(h, ledgerName: model.ledgerName, sessionTitle: title)) {
            echoTarget = ChatEchoTarget(ptr: h.ptr)
        }
    }

    /// 挂在这一条（用户消息）下面的线索。
    private func recalls(under item: ChatItem, _ placed: ChatRecallPlacement) -> [RecallHint] {
        guard case let .single(f) = item, f.kind == "user" else { return [] }
        return placed.under[f.seq] ?? []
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
                // 本机灵魂 / 远程灵魂的显式切换（§1.18 H）：只在记过远程地址或已在远程模式时出现
                SoulModeStrip()
                topBanners
                // 伴随灵境（D17，Stage/Companion/CompanionStageView.swift）：横幅之下、消息列表之上的一条，能展开 / 全屏，外观里能关
                CompanionStageView()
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
                // 标题区：会话名，下面一行是这个会话现在用的模型（A32）
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 0) {
                        Text(model.currentTitle)
                            .font(.headline)
                            .foregroundStyle(p.textPrimary)
                            .lineLimit(1)
                            .accessibilityIdentifier("chat_title")
                        Text(modelLine)
                            .font(.caption2)
                            .foregroundStyle(model.sessionModel != nil ? p.accentSecondary : p.textMuted)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .accessibilityIdentifier("chat_model_line")
                    }
                }
                ToolbarItemGroup(placement: .navigationBarTrailing) {
                    Menu {
                        Button {
                            showModelSheet = true
                        } label: {
                            Label("这个会话用哪个模型…", systemImage: "cpu")
                        }
                        .disabled(model.currentId == nil)
                        .accessibilityIdentifier("chat_menu_model")
                        Button {
                            showSessions = true
                        } label: {
                            Label("检索会话…", systemImage: "magnifyingglass")
                        }
                        .accessibilityIdentifier("chat_menu_search")
                    } label: {
                        Image(systemName: "ellipsis.circle")
                    }
                    .accessibilityLabel("对话菜单")
                    .accessibilityIdentifier("chat_menu")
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
            // 会话级模型（A32 / F05）：菜单「这个会话用哪个模型」或输入框下面的模型胶囊打开
            .sheet(isPresented: $showModelSheet) {
                if let sid = model.currentId {
                    ChatSessionModelSheet(model: model, sessionId: sid) { app.tab = .settings }
                        .soulThemed()
                }
            }
            // 主动想起的线索卡点开：门牌原文抽屉。「到对话里看」就在对话页里切过去，能跳就跳到那一帧
            .sheet(item: $echoTarget) { target in
                EchoOpenSheet(pointer: target.ptr) { sid, seq in
                    Task { await model.openAt(sid, seq: seq) }
                }
                .environmentObject(app)
                .soulThemed()
            }
            .sheet(item: $model.ask) { a in
                AskSheet(prompt: a) { reply in model.answer(a, reply) }
                    .soulThemed()
            }
            // 聚焦 · 目标和约束、这一步怎么拼的（FFI 20 §1.20 A、D）：肺活量条展开后打开
            .sheet(isPresented: $showFocus) {
                if let sid = model.currentId {
                    FocusSheet(engine: model.engine, sessionId: sid).soulThemed()
                }
            }
            .sheet(isPresented: $showCompile) {
                if let sid = model.currentId {
                    CompileManifestsSheet(engine: model.engine, sessionId: sid).soulThemed()
                }
            }
            // 换气时间轴 · 检查点时间旅行（U-24）：肺活量条展开后点「时间轴」打开
            .sheet(isPresented: $showTimeline) {
                if let sid = model.currentId {
                    CheckpointTimelineSheet(engine: model.engine, sessionId: sid, busy: model.live != nil || model.compacting) { title, outcome, hidden in
                        model.didRewind(sessionId: sid, title: title, outcome: outcome, hiddenFrames: hidden)
                    }
                    .soulThemed()
                }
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
                // 审批原因（FFI 21 §1.21 C）：内核写好的中文说明，放在最前面
                Text((req.reason.map { $0 + "\n" } ?? "") + "能力等级 \(req.level) · 工具：\(req.tool)\n\(req.argsPreview)\n\(req.expiresInSec) 秒内有效；批准一次只对这一次调用有效。")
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
            // 别的页面（比如记忆页检索结果的门牌抽屉）点了「到对话里看」：打开那个会话，跳到那一帧
            .onReceive(ChatSessionJump.shared.$request) { req in
                // 同一个请求可能被重新订阅时再送一次：按序号只处理一次
                guard let r = req, r.serial > jumpSerial else { return }
                jumpSerial = r.serial
                Task {
                    ChatSessionJump.shared.consume(r)
                    await model.openAt(r.sessionId, seq: r.seq)
                }
            }
            // 引擎重启过（方舟导回之后）：整页重载；正在看的会话还在就留在它上面
            .onChange(of: bus.generation) { _ in
                showModelSheet = false
                showTimeline = false
                showFocus = false
                showCompile = false
                echoTarget = nil
                Task { await model.engineRestarted() }
            }
        }
    }

    /// 顶部：模型没配好、续跑 / 放弃（G01）、肺活量条（G07）。
    @ViewBuilder
    private var topBanners: some View {
        // 这个会话单独选了模型（A32）时，全局没配好不影响它
        if let r = model.readiness, !r.ready, model.sessionModel == nil {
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
            ChatLungBar(vitals: v, compacting: model.compacting, busy: model.live != nil, onCompact: { useModel in
                model.compact(useModel: useModel)
            }, stats: lungStats, onTimeline: { showTimeline = true }, onFocus: { showFocus = true }, onCompile: { showCompile = true })
            // 体征一变（估算 token 变了、换了会话）就重读一次上一轮的上下文统计（三段式肺活量）
            .task(id: "\(model.currentId ?? "")#\(v.estimatedTokens)") {
                lungStats = nil
                if let sid = model.currentId { lungStats = await app.engine.contextStats(sessionId: sid) }
            }
        }
    }

    /// 列表和输入框之间：步数到顶横幅、回合状态、短提示、错误、视觉门禁、附件条。
    @ViewBuilder
    private var bottomStrips: some View {
        // 刚回溯过（U-24）：给「撤销」
        if let done = model.rewound, done.sessionId == model.currentId {
            RewoundStrip(done: done, onUndo: { model.undoRewind() }, onDismiss: { model.dismissRewound() })
        }
        // 步数到顶（A31）：回合跑完才给「继续执行」，放在输入框正上方，不会被列表滚走
        if model.live == nil, let hit = model.stepLimit, hit.sessionId == model.currentId {
            ChatStepLimitBanner(
                hit: hit,
                enabled: !model.compacting,
                onContinue: { steps in model.continueAfterLimit(maxSteps: steps) },
                onDismiss: { model.dismissStepLimit() }
            )
        }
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
        let placed = recallPlacement
        return ScrollViewReader { proxy in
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
                        // 主动想起的线索卡和这条用户消息放在同一项里：列表项数不变，跳转、滚到底的目标都不受影响
                        VStack(alignment: .leading, spacing: 6) {
                            ChatItemView(item: item, images: imageSource) { seq, index in
                                if let sid = model.currentId {
                                    viewing = ViewedImage(sessionId: sid, seq: seq, index: index)
                                }
                            }
                            ForEach(recalls(under: item, placed)) { h in
                                recallCard(h)
                            }
                        }
                        // 检索、门牌抽屉跳过来的那一项淡淡地标一下
                        .background(
                            RoundedRectangle(cornerRadius: 8)
                                .fill(model.flashItemId == item.id ? p.accentPrimary.opacity(0.12) : Color.clear)
                        )
                        // 被回溯跳过的帧（U-24）：照常显示、画灰，原话不删
                        .opacity(model.rewoundSeqs.contains(item.startSeq) ? 0.45 : 1)
                        .id(item.id)
                    }
                    if let l = model.live {
                        LiveTurnView(live: l, blocks: model.liveBlocks, recalls: placed.live) { h in
                            recallCard(h)
                        }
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
        // 这个会话单独选了模型（A32）也算能对话
        let ready = model.canChat
        let isLive = model.live != nil
        let placeholder = !ready ? "模型没配好" : (isLive ? "插话纠偏……" : "说点什么")
        let empty = model.input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        // 只有图也能发（回合在跑时插话只收文字）；换气期间对同一会话开回合会报正忙，发送置灰
        let hasContent = !empty || (!isLive && !model.attachments.isEmpty)
        let canSend = ready && !model.compacting && hasContent
        let chip = modelChip
        return VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .bottom, spacing: 8) {
                attachButton(ready: ready, isLive: isLive)
                TextField(placeholder, text: $model.input, axis: .vertical)
                    .lineLimit(1...5)
                    .textFieldStyle(.roundedBorder)
                    .disabled(!ready)
                    .accessibilityIdentifier("chat_input")
                // 语音输入（H-12，设置里打开了才显示）：识别出的文字追加进输入框，不自动发送
                VoiceMicButton { model.input += $0 }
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
            // 底下一排：模型胶囊（点开会话级模型）、本轮步数（回合在跑时发的是插话，用不上，收起来）
            HStack(spacing: 8) {
                Button {
                    if model.currentId != nil {
                        showModelSheet = true
                    } else {
                        app.tab = .settings
                    }
                } label: {
                    ChatChipLabel(
                        text: chip ?? "模型没配好",
                        color: chip == nil ? p.warn : (model.sessionModel != nil ? p.accentSecondary : p.accentPrimary)
                    )
                }
                .buttonStyle(.plain)
                .accessibilityLabel("这个会话用的模型：\(chip ?? "模型没配好")")
                .accessibilityIdentifier("chat_model_chip")
                if !isLive {
                    ChatStepCapMenu(cap: model.stepCap) { model.setStepCap($0) }
                }
                Spacer(minLength: 0)
            }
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
            // 历史帧的思考（FFI 17）：默认折叠的「思考过程」；同一轮各步的思考已由 chatAttachReasoning 攒到这条回复上
            if let r = frame.reasoning, !r.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    ReasoningBlock(text: r, live: false)
                    AssistantText(text: frame.text)
                }
            } else {
                AssistantText(text: frame.text)
            }
        case "error":
            NoticeCard(title: "出错了", text: frame.text, color: p.err)
        case "summary":
            CheckpointCard(text: frame.text)
        case "event":
            NoticeCard(title: eventLabel(frame.subKind), text: frame.text, color: p.info)
        case "rewind":
            if let r = frame.rewind {
                RewindDivider(label: r.label, hiddenFrames: r.hiddenFrames)
            }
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

/// 思考块：默认折叠（同安卓 ReasoningBlock）。进行中的回合写「推理中」，历史帧写「推理过程」，和安卓、电脑端同一个说法。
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

/// 进行中的回合：用户这句（续跑、接回时那一句已经在历史里，不再显示）、主动想起的线索卡、思考、工具、流式回复。
struct LiveTurnView: View {
    @Environment(\.palette) private var p
    let live: LiveState
    /// 后台解析好的 Markdown 块；还没解析出来时按原文显示。
    var blocks: [MdBlock] = []
    /// 这一轮还没对上用户帧的主动想起线索：摆在用户消息下面、回复上面。
    var recalls: [RecallHint] = []
    let recallCard: (RecallHint) -> ChatRecallCard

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
            ForEach(recalls) { h in
                recallCard(h)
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
