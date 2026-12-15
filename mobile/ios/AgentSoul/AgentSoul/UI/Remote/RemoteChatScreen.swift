import SwiftUI

/*
 * 远程模式下的对话页（UI-CONTRACT §1.18，照安卓 RemoteChatScreen.kt）：对话在电脑上的 soul 那边跑，手机只当界面。
 * - 当前会话取 prefs.currentSessionId；进页面时没连上就用记下的地址自动连（store.ensureConnected），
 *   连上后载入当前会话。冷启动在远程模式下也走这条路；
 * - 电脑离线时显示断开、重连倒计时、Paused 和原因，绝不落回本机灵魂（H 节）；要用本机灵魂，用户自己点顶栏的切换；
 * - 只发文字；结果不明时不自动重发，给手动「重发」（同一个 requestId，对方没声明扩展时先确认「可能会重复发送」）。
 * 状态都在 RemoteSoulStore 里，这里只读它、经它做动作。引擎重开时它会清状态并重连，页面跟着 state 走。
 * 会话抽屉、远程灵魂页都从这一页用 sheet 打开（安卓由 AppRoot 管）。
 */

/// 「载入前先列一页会话」最多等多久（单位：0.1 秒）：列不出来也照样载入，缺 cwd 时错误横幅会说明。
private let remoteListWaitTicks = 50

/// 引擎认为表单不合规、什么都没发（§1.18 E）。
private let remoteCodeFormInvalid = "REMOTE_FORM_INVALID"

/// 这个进程里发过的 requestId → 原文，「重发」用（状态中心不记原文）。只留最近 32 条。
@MainActor
enum RemoteSentTexts {
    private static let keep = 32
    private static var texts: [String: String] = [:]
    private static var order: [String] = []

    static func put(_ requestId: String, _ text: String) {
        if texts[requestId] == nil { order.append(requestId) }
        texts[requestId] = text
        while order.count > keep {
            let drop = order.removeFirst()
            texts[drop] = nil
        }
    }

    static func get(_ requestId: String) -> String? {
        texts[requestId]
    }
}

/// 正在送出的一条（会话、requestId）。
private struct RemoteSending: Equatable {
    var sessionId: String
    var requestId: String
}

/// 自动载入的触发条件。
private struct RemoteLoadKey: Equatable {
    var sessionId: String?
    var connected: Bool
    var loaded: Bool
    var canLoad: Bool
}

@MainActor
struct RemoteChatScreen: View {
    @Environment(\.palette) private var p
    @ObservedObject private var store = RemoteSoulStore.shared
    /// 表单的填写状态按 requestKey 留在页面上。
    @StateObject private var forms = RemoteFormBank()

    @State private var input = ""
    /// 正在送出的一条：防连点；没发出去时据此把原文还回输入框。
    @State private var sending: RemoteSending? = nil
    /// 正在答的提问；上一次答失败的提问（失败说明写在那张卡上，卡片留着）。
    @State private var answering: String? = nil
    @State private var failedKey: String? = nil
    /// 用户点过「知道了」的那一轮收尾横幅（按 requestId）。
    @State private var dismissedEnd: String? = nil
    @State private var confirmResend: RemoteTurnResult? = nil
    /// 每次发送、重发都加一：列表跟到底。
    @State private var follow = 0
    /// 只支持 resume 的对方：本页看到的第一次连上时间之后，lastOkAt 变了就是重连过。
    @State private var firstOk: String? = nil
    @State private var gapSeen: String? = nil
    @State private var showSessions = false
    @State private var showConnect = false

    private var sid: String? { store.prefs.currentSessionId }
    private var tl: RemoteTimeline { sid.map { store.state.timeline($0) } ?? RemoteTimeline() }
    private var agentName: String? { store.state.desktopName ?? store.state.status?.agentName }
    /// 还没握手过（info 为空）时按能载入算；两样都不支持的对方只能看本次连接里开的会话（§1.18 B）。
    private var canLoad: Bool {
        guard let i = store.state.info else { return true }
        return i.loadSession || i.resume
    }
    /// 只能接回、不能载入：断线期间的内容看不到（§1.18 F、H）。
    private var resumeOnly: Bool {
        guard let i = store.state.info else { return false }
        return i.resume && !i.loadSession
    }

    private var title: String {
        guard let id = sid else { return "远程灵魂" }
        if let t = store.state.sessions.first(where: { $0.sessionId == id })?.title,
           !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return t
        }
        return "电脑上的会话 · \(String(id.suffix(6)))"
    }

    var body: some View {
        let timeline = tl
        let connected = store.state.connected
        let okAt = store.state.status?.lastOkAt
        let liveKeys = Set((timeline.elicitations + store.state.looseElicitations).map { $0.requestKey })
        VStack(spacing: 0) {
            RemoteTopBar(
                title: title,
                from: "来自 \(agentName ?? "电脑")",
                protection: remoteProtectionOf(store.state.status, store.prefs.endpoint),
                busy: store.busy,
                config: timeline.config,
                configEnabled: connected && sid != nil,
                onSetConfig: { configId, value in
                    if let id = sid { store.setConfig(sessionId: id, configId: configId, value: value) }
                },
                onOpenSessions: { showSessions = true },
                onOpenConnect: { showConnect = true }
            )
            RemoteConnectionBanner(status: store.state.status, hasEndpoint: store.prefs.endpoint != nil) {
                showConnect = true
            }
            if resumeOnly && connected, let ok = okAt, let first = firstOk, ok != first, gapSeen != ok {
                RemoteNotice(title: "重新连上了", detail: "这台电脑只支持接回会话、不回放：断线期间的内容要到电脑上看。", color: p.info, id: "remote_gap_notice") {
                    Button("知道了") { gapSeen = ok }
                        .font(.footnote)
                }
            }
            // 不挂在会话上的提问：放在顶上，高度有限，自己滚
            if !store.state.looseElicitations.isEmpty {
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach(store.state.looseElicitations) { e in
                            elicitCard(nil, e)
                        }
                    }
                }
                .frame(maxHeight: 320)
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("remote_loose_elicitations")
            }

            if let id = sid {
                messageList(sessionId: id, timeline: timeline, connected: connected)
                    // 换了会话就换一份列表状态（滚动位置）
                    .id(id)
                    .frame(maxHeight: .infinity)
            } else {
                noSessionHint(connected: connected)
                    .frame(maxHeight: .infinity, alignment: .top)
            }

            RemotePlanCard(entries: timeline.plan)
            if let end = timeline.lastEnd, end.requestId != dismissedEnd {
                RemoteTurnEndBanner(
                    end: end,
                    resendBlocked: resendBlocked(end, timeline: timeline, connected: connected),
                    // 对方没声明扩展时，电脑端不一定认 requestId：先提示「可能会重复发送」
                    onResend: {
                        if store.state.info?.ext == nil {
                            confirmResend = end
                        } else {
                            resend(end)
                        }
                    },
                    onDismiss: { dismissedEnd = end.requestId }
                )
            }
            if let e = store.error {
                HStack(alignment: .top) {
                    Text(e)
                        .font(.footnote)
                        .foregroundStyle(p.err)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .accessibilityIdentifier("remote_error")
                    Button("知道了") { store.dismissError() }
                        .font(.footnote)
                }
                .padding(.horizontal, 12)
            }
            composer(timeline: timeline, connected: connected)
        }
        .background(p.surface0.ignoresSafeArea())
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("remote_chat_page")
        // —— 自动连接、载入当前会话（冷启动也走这里）——
        // 没连上、记过地址就连；已连上 / 在连 / 在重连 / 已暂停时 ensureConnected 什么都不做
        .task(id: store.prefs.remoteMode) {
            if store.prefs.remoteMode { store.ensureConnected() }
        }
        .task(id: RemoteLoadKey(sessionId: sid, connected: connected, loaded: timeline.loaded, canLoad: canLoad)) {
            await autoLoad()
        }
        .onAppear {
            if firstOk == nil, let ok = okAt { firstOk = ok }
        }
        .onChange(of: okAt) { ok in
            if firstOk == nil, let v = ok { firstOk = v }
        }
        // 卡片收起后，它的表单状态也丢掉
        .onChange(of: liveKeys) { keys in forms.retain(keys) }
        // 错误被点掉后，卡片上的说明也收起
        .onChange(of: store.error) { e in
            if e == nil { failedKey = nil }
        }
        .sheet(isPresented: $showSessions) {
            RemoteSessionsSheet { id in
                showSessions = false
                store.openFromSheet(id)
            }
            .soulThemed()
        }
        .sheet(isPresented: $showConnect) {
            RemoteConnectSheet { showConnect = false }
                .soulThemed()
        }
        .alert("可能会重复发送", isPresented: resendShown, presenting: confirmResend) { end in
            Button("仍然重发") {
                confirmResend = nil
                resend(end)
            }
            .accessibilityIdentifier("remote_resend_confirm")
            Button("算了", role: .cancel) { confirmResend = nil }
        } message: { _ in
            Text("电脑端没有声明 AgentSoul 扩展，不一定认得这条消息的编号。如果它其实已经收到了，重发会让它再处理一遍。还要重发吗？")
        }
    }

    private var resendShown: Binding<Bool> {
        Binding(
            get: { confirmResend != nil },
            set: { shown in
                if !shown { confirmResend = nil }
            }
        )
    }

    // —— 自动载入 ——

    /// 会话抽屉可能正在载入它（openFromSheet）：等手上的动作做完再看，免得同一个会话载两遍（引擎报 REMOTE_BUSY）。
    /// 载入要带 cwd：对方支持 session/list、这次还没列过时先列一页，让引擎认得这个会话的 cwd（§1.18 B）。
    private func autoLoad() async {
        guard let id = sid, store.state.connected, !store.state.timeline(id).loaded, canLoad else { return }
        while store.busy {
            try? await Task.sleep(nanoseconds: 100_000_000)
            if Task.isCancelled { return }
        }
        if !store.state.connected || store.state.timeline(id).loaded { return }
        if store.state.info?.listSessions == true && !store.state.sessionsLoaded {
            store.loadSessions()
            var ticks = 0
            while !store.state.sessionsLoaded && ticks < remoteListWaitTicks {
                try? await Task.sleep(nanoseconds: 100_000_000)
                if Task.isCancelled { return }
                ticks += 1
            }
        }
        if !store.state.timeline(id).loaded { store.open(id) }
    }

    // —— 动作 ——

    private func sendText() {
        guard let id = sid else { return }
        let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { return }
        // 每次发送都生成新的 requestId；原文记下来给「重发」用
        let rid = RemoteSoulStore.newRequestId()
        RemoteSentTexts.put(rid, text)
        sending = RemoteSending(sessionId: id, requestId: rid)
        input = ""
        follow += 1
        store.dismissError()
        store.send(sessionId: id, text: text, requestId: rid, onFail: {
            sendFailed(sessionId: id, requestId: rid)
        }, onSent: { _ in
            if sending?.requestId == rid { sending = nil }
        })
    }

    /// 没发出去：明确没发出去（「在跑」标记已撤、也没有收尾结果）时原文还回输入框；发出后结果不明的交给「重发」。
    private func sendFailed(sessionId: String, requestId: String) {
        let t = store.state.timeline(sessionId)
        if t.inflight != requestId && t.lastEnd?.requestId != requestId && input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            input = RemoteSentTexts.get(requestId) ?? ""
        }
        if sending?.requestId == requestId { sending = nil }
    }

    /// 手动重发同一条：用同一个 requestId，电脑端据此去重（§1.18 C）。
    private func resend(_ end: RemoteTurnResult) {
        guard let text = RemoteSentTexts.get(end.requestId) ?? remoteLastUserText(store.state.timeline(end.sessionId)) else { return }
        let rid = end.requestId
        sending = RemoteSending(sessionId: end.sessionId, requestId: rid)
        dismissedEnd = nil
        follow += 1
        store.dismissError()
        store.send(sessionId: end.sessionId, text: text, requestId: rid, onFail: {
            if sending?.requestId == rid { sending = nil }
        }, onSent: { _ in
            if sending?.requestId == rid { sending = nil }
        })
    }

    private func answerElicitation(_ sessionId: String?, _ e: RemoteQuestion, _ action: RemoteElicitReply, _ json: String?) {
        let key = e.requestKey
        store.dismissError()
        failedKey = nil
        answering = key
        store.answerElicitation(sessionId: sessionId, requestKey: key, action: action, contentJson: json, onFail: {
            failedKey = key
            if answering == key { answering = nil }
        }, onDone: {
            if answering == key { answering = nil }
        })
    }

    private func resendBlocked(_ end: RemoteTurnResult, timeline: RemoteTimeline, connected: Bool) -> String? {
        if !connected { return "连上电脑后才能重发" }
        if timeline.inflight != nil || sending != nil { return "等这一轮结束再重发" }
        if RemoteSentTexts.get(end.requestId) == nil && remoteLastUserText(timeline) == nil { return "找不到这条的原文，没法重发" }
        return nil
    }

    private func elicitCard(_ sessionId: String?, _ e: RemoteQuestion) -> some View {
        let failure = failedKey == e.requestKey ? store.error : nil
        // 引擎按 schema 校验没过（REMOTE_FORM_INVALID）时什么都没发：卡片留着，改好再交
        let errText = failure.map { f in
            store.errorCode == remoteCodeFormInvalid ? "没发出去：\(f)。看一遍、改好再提交。" : "没答上：\(f)"
        }
        return RemoteElicitationCard(
            request: e,
            onAnswer: { action, json in answerElicitation(sessionId, e, action, json) },
            error: errText,
            busy: answering == e.requestKey,
            form: forms.form(for: e)
        )
    }

    // —— 时间线 ——

    /// 时间线列表：按 item.key 稳定渲染；挂着的审批卡、提问卡排在末尾。
    /// 新内容、整份重放、发送、新来一张卡时滚到底（iOS 16 拿不到滚动位置，同本机对话页一样一律跟到底）。
    private func messageList(sessionId: String, timeline: RemoteTimeline, connected: Bool) -> some View {
        let items = timeline.items
        let running = timeline.inflight != nil
        let lastKey = items.last?.key
        // 挂着审批或提问的工具调用：高亮
        let waiting = Set(timeline.permissions.compactMap { $0.toolKey } + timeline.elicitations.compactMap { $0.toolKey })
        let pending = timeline.permissions.count + timeline.elicitations.count
        let name = agentName ?? "电脑上的灵魂"
        return ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    ForEach(items) { item in
                        RemoteTimelineItemView(
                            item: item,
                            agentName: name,
                            streaming: running && item.key == lastKey && item.kind != .tool,
                            highlighted: item.kind == .tool && waiting.contains(item.key)
                        )
                        .padding(.horizontal, 12)
                        .id("i:" + item.key)
                    }
                    if items.isEmpty {
                        Text(remoteEmptyHint(connected: connected, loaded: timeline.loaded, canLoad: canLoad, resumeOnly: resumeOnly))
                            .font(.footnote)
                            .foregroundStyle(p.textSecondary)
                            .padding(.horizontal, 20)
                            .padding(.vertical, 24)
                            .accessibilityIdentifier("remote_empty")
                    }
                    ForEach(timeline.permissions) { req in
                        // 有 toolKey 且时间线里有那一项：给「看是哪一步」
                        let locate: (() -> Void)? = req.toolKey.flatMap { k -> (() -> Void)? in
                            guard items.contains(where: { $0.key == k }) else { return nil }
                            return {
                                withAnimation { proxy.scrollTo("i:" + k, anchor: .center) }
                            }
                        }
                        RemotePermissionCard(
                            request: req,
                            onAnswer: { allow in store.answerPermission(sessionId: sessionId, requestKey: req.requestKey, allow: allow) },
                            onLocate: locate
                        )
                        .id("p:" + req.requestKey)
                    }
                    ForEach(timeline.elicitations) { e in
                        elicitCard(sessionId, e)
                            .id("e:" + e.requestKey)
                    }
                    Color.clear
                        .frame(height: 4)
                        .id("bottom")
                }
                .padding(.vertical, 8)
            }
            .scrollDismissesKeyboard(.interactively)
            .onChange(of: items.count) { _ in scrollToEnd(proxy) }
            .onChange(of: items.last?.text.utf8.count ?? 0) { _ in scrollToEnd(proxy) }
            .onChange(of: timeline.resets) { _ in scrollToEnd(proxy) }
            .onChange(of: follow) { _ in scrollToEnd(proxy) }
            // 新来一张卡：回合在等用户，滚过去
            .onChange(of: pending) { _ in scrollToEnd(proxy) }
            .onAppear { scrollToEnd(proxy) }
            .accessibilityIdentifier("remote_chat_list")
        }
    }

    private func scrollToEnd(_ proxy: ScrollViewProxy) {
        proxy.scrollTo("bottom", anchor: .bottom)
        // 懒加载列表刚排好时估高不准，过一会儿再到底一次
        Task { @MainActor in
            try? await Task.sleep(nanoseconds: 80_000_000)
            proxy.scrollTo("bottom", anchor: .bottom)
        }
    }

    /// 还没选会话：提示「打开电脑上的会话」，点了打开会话抽屉。
    private func noSessionHint(connected: Bool) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("打开电脑上的会话")
                .font(.title3.bold())
                .foregroundStyle(p.textPrimary)
            Text("远程模式下，对话在电脑上的 soul 那边跑，手机只当界面。先选一个电脑上的会话，或者在会话列表里新开一个。"
                + (connected ? "" : "（现在还没连上电脑，连上以后才能列出会话。）"))
                .font(.footnote)
                .foregroundStyle(p.textSecondary)
            Button("打开电脑上的会话") { showSessions = true }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("remote_open_sessions")
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 28)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("remote_no_session")
    }

    // —— 输入区 ——

    /// 输入区：只发文字（远程模式下没有附图入口）。在跑时给「停止」。发不了时置灰并写明原因。
    private func composer(timeline: RemoteTimeline, connected: Bool) -> some View {
        let running = timeline.inflight != nil
        let blocked: String? = {
            if sid == nil { return "先打开电脑上的会话" }
            if !connected { return "没连上电脑，发不出去（不会改用本机灵魂回答）" }
            if !timeline.loaded { return canLoad ? "正在载入会话……" : "这个会话这次连接里打不开，先开个新会话" }
            return nil
        }()
        let canSend = blocked == nil && !running && sending == nil && !input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return VStack(alignment: .leading, spacing: 6) {
            if let b = blocked {
                Text(b)
                    .font(.caption2)
                    .foregroundStyle(p.warn)
                    .accessibilityIdentifier("remote_send_blocked")
            }
            TextField(running ? "这一轮还在电脑上跑……" : "发给电脑上的灵魂（只发文字）", text: $input, axis: .vertical)
                .lineLimit(1...8)
                .textFieldStyle(.roundedBorder)
                .accessibilityIdentifier("remote_input")
            HStack(spacing: 8) {
                if let u = timeline.usage {
                    RemoteUsageLine(usage: u)
                }
                Spacer(minLength: 4)
                if running {
                    Button("停止") {
                        if let id = sid { store.cancel(id) }
                    }
                    .buttonStyle(.bordered)
                    .tint(p.err)
                    .accessibilityIdentifier("remote_stop")
                }
                Button("发送") { sendText() }
                    .buttonStyle(.borderedProminent)
                    .disabled(!canSend)
                    .accessibilityIdentifier("remote_send")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(p.surface1)
        .overlay(alignment: .top) {
            Rectangle()
                .fill(running ? p.accentPrimary : p.hairline)
                .frame(height: running ? 1.5 : 1)
        }
    }
}

/// 远程灵魂页的 sheet 版（从对话页打开：连上以后自己收起）。
@MainActor
struct RemoteConnectSheet: View {
    let onClose: () -> Void

    var body: some View {
        NavigationStack {
            RemoteConnectScreen(onConnected: onClose)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("关闭", action: onClose)
                            .accessibilityIdentifier("remote_connect_close")
                    }
                }
        }
    }
}

// —— 顶栏 ——

/// 顶栏：切会话、标题和「来自 <电脑名>」、保护等级、本机 / 远程切换；下面一行是配置项。
@MainActor
struct RemoteTopBar: View {
    @Environment(\.palette) private var p
    let title: String
    let from: String
    let protection: RemoteProtectionLevel?
    let busy: Bool
    let config: RemoteSessionConfig?
    let configEnabled: Bool
    let onSetConfig: (String, String) -> Void
    let onOpenSessions: () -> Void
    let onOpenConnect: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Button(action: onOpenSessions) {
                    Image(systemName: "list.bullet")
                        .font(.system(size: 18))
                        .foregroundStyle(p.textSecondary)
                        .frame(width: 44, height: 44)
                }
                .accessibilityLabel("切换电脑上的会话")
                .accessibilityIdentifier("remote_sessions_button")
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Text(title)
                            .font(.headline)
                            .foregroundStyle(p.textPrimary)
                            .lineLimit(1)
                            .accessibilityIdentifier("remote_title")
                        if busy {
                            RemoteBusyDot()
                                .accessibilityIdentifier("remote_busy")
                        }
                    }
                    HStack(spacing: 6) {
                        Text(from)
                            .font(.caption2)
                            .foregroundStyle(p.textMuted)
                            .lineLimit(1)
                            .accessibilityIdentifier("remote_from")
                        RemoteProtectionBadge(protection: protection)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                // 电脑名长时别把标题挤没：开关最宽 220，里面的电脑名自己省略
                SoulModeSwitch(onOpenConnect: onOpenConnect)
                    .frame(maxWidth: 220)
                    .padding(.trailing, 6)
            }
            .padding(.horizontal, 4)
            .padding(.vertical, 2)
            if protection == .plaintext {
                Text("局域网明文传输：只在自己信得过的网络里用")
                    .font(.caption2)
                    .foregroundStyle(p.warn)
                    .padding(.leading, 52)
                    .padding(.trailing, 12)
                    .padding(.bottom, 4)
                    .accessibilityIdentifier("remote_plaintext_hint")
            }
            if let c = config {
                RemoteConfigRow(config: c, enabled: configEnabled, onSet: onSetConfig)
            }
            Rectangle()
                .fill(p.hairline)
                .frame(height: 1)
        }
        .background(p.surface1)
        .accessibilityElement(children: .contain)
    }
}

/// 在跑时一闪一闪的小圆点。
struct RemoteBusyDot: View {
    @Environment(\.palette) private var p
    @State private var on = false

    var body: some View {
        RemoteDot(color: p.accentPrimary, size: 6)
            .opacity(on ? 1 : 0.35)
            .onAppear {
                withAnimation(.easeInOut(duration: 0.6).repeatForever(autoreverses: true)) { on = true }
            }
    }
}

/// 当前地址的保护等级：引擎给的优先；还没问过引擎时按记下的地址推（ws 明文、wss 带 pin 已钉、否则公共证书）。
func remoteProtectionOf(_ status: RemoteLinkStatus?, _ endpoint: RemoteEndpoint?) -> RemoteProtectionLevel? {
    if let p = status?.protection { return p }
    guard let e = endpoint else { return nil }
    return remoteGuessProtection(e.url, e.pin ?? "")
}

// —— 配置项（模型、思考档位）——

/// 配置项的一个可选值。boolean 项合成「开 / 关」两项（值是 "true" / "false"）。
struct RemoteChoiceView: Equatable {
    var value: String
    var name: String
    var description: String?
    var group: String?
}

func remoteChoicesOf(_ o: RemoteConfigItem) -> [RemoteChoiceView] {
    if o.kind == "boolean" {
        return [RemoteChoiceView(value: "true", name: "开"), RemoteChoiceView(value: "false", name: "关")]
    }
    return o.choices.map { RemoteChoiceView(value: $0.value, name: $0.name, description: $0.description, group: $0.group) }
}

func remoteConfigValueLabel(_ o: RemoteConfigItem) -> String {
    remoteChoicesOf(o).first(where: { $0.value == o.current })?.name ?? o.current
}

/// 按分组排（分组按第一次出现的先后）。
func remoteGroupChoices(_ list: [RemoteChoiceView]) -> [(group: String?, items: [RemoteChoiceView])] {
    var out: [(group: String?, items: [RemoteChoiceView])] = []
    for c in list {
        if let i = out.firstIndex(where: { $0.group == c.group }) {
            out[i].items.append(c)
        } else {
            out.append((group: c.group, items: [c]))
        }
    }
    return out
}

/// 配置项一行：模型、思考档位（按 modelOptionId / thoughtLevelOptionId 找）各一个选择器，
/// 其余 select / boolean 项收进「更多设置」；电脑端会话模式只显示（§1.18 I：这一期手机不能改）。
@MainActor
struct RemoteConfigRow: View {
    @Environment(\.palette) private var p
    let config: RemoteSessionConfig
    let enabled: Bool
    let onSet: (String, String) -> Void
    @State private var more = false

    var body: some View {
        let model = config.modelOptionId.flatMap { id in config.options.first(where: { $0.id == id }) }
        let thought = config.thoughtLevelOptionId.flatMap { id in config.options.first(where: { $0.id == id }) }
        let others = config.options.filter { o in
            o.id != model?.id && o.id != thought?.id && (o.kind == "select" || o.kind == "boolean")
        }
        let mode = config.mode
        if model != nil || thought != nil || !others.isEmpty || mode != nil {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    if let m = model {
                        RemoteConfigPicker(option: m, label: "模型", enabled: enabled, onSet: onSet)
                            .accessibilityIdentifier("remote_config_model")
                    }
                    if let t = thought {
                        RemoteConfigPicker(option: t, label: "思考", enabled: enabled, onSet: onSet)
                            .accessibilityIdentifier("remote_config_thought")
                    }
                    if !others.isEmpty {
                        RemoteChip(label: "更多设置（\(others.count)）") { more = true }
                            .accessibilityIdentifier("remote_config_more")
                    }
                    if let md = mode {
                        RemoteBadge(text: "模式：\(md)", color: p.accentSecondary)
                            .accessibilityIdentifier("remote_config_mode")
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
            }
            .sheet(isPresented: $more) {
                RemoteMoreConfigSheet(options: others, mode: mode, enabled: enabled, onSet: onSet) { more = false }
                    .soulThemed()
            }
        }
    }
}

/// 「更多设置」：其余的 select / boolean 配置项。
@MainActor
struct RemoteMoreConfigSheet: View {
    @Environment(\.palette) private var p
    let options: [RemoteConfigItem]
    let mode: String?
    let enabled: Bool
    let onSet: (String, String) -> Void
    let onClose: () -> Void

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(options, id: \.id) { o in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(o.name)
                                .font(.body.bold())
                                .foregroundStyle(p.textPrimary)
                            if let d = o.description {
                                Text(d)
                                    .font(.caption2)
                                    .foregroundStyle(p.textMuted)
                            }
                            if o.kind == "boolean" {
                                Toggle(o.name, isOn: Binding(
                                    get: { o.current == "true" },
                                    set: { on in onSet(o.id, on ? "true" : "false") }
                                ))
                                .labelsHidden()
                                .disabled(!enabled)
                                .accessibilityIdentifier("remote_config_\(o.id)")
                            } else {
                                RemoteConfigPicker(option: o, label: o.name, enabled: enabled, onSet: onSet)
                                    .accessibilityIdentifier("remote_config_\(o.id)")
                            }
                        }
                    }
                    if let m = mode {
                        Text("电脑端会话模式「\(m)」只能在电脑上改。")
                            .font(.caption2)
                            .foregroundStyle(p.textMuted)
                    }
                    Text("这些设置作用在电脑上的这个会话，只能从电脑给的选项里选。")
                        .font(.caption2)
                        .foregroundStyle(p.textMuted)
                }
                .padding(16)
            }
            .background(p.surface1.ignoresSafeArea())
            .navigationTitle("更多设置")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("关闭", action: onClose)
                }
            }
        }
    }
}

/// 一个配置项的选择器：胶囊写当前值，点开菜单只列电脑给的选项（按分组），绝不填列表外的值。
@MainActor
struct RemoteConfigPicker: View {
    @Environment(\.palette) private var p
    let option: RemoteConfigItem
    let label: String
    let enabled: Bool
    let onSet: (String, String) -> Void

    var body: some View {
        let groups = remoteGroupChoices(remoteChoicesOf(option))
        Menu {
            ForEach(Array(groups.enumerated()), id: \.offset) { _, g in
                if let name = g.group {
                    Section(name) { choiceButtons(g.items) }
                } else {
                    choiceButtons(g.items)
                }
            }
        } label: {
            Text("\(label)：\(remoteConfigValueLabel(option))")
                .font(.footnote)
                .foregroundStyle(enabled ? p.textPrimary : p.textMuted)
                .lineLimit(1)
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .frame(minHeight: 34)
                .background(Capsule().fill(p.surface2))
                .overlay(Capsule().stroke(p.hairline, lineWidth: 1))
        }
        .disabled(!enabled)
    }

    private func choiceButtons(_ items: [RemoteChoiceView]) -> some View {
        ForEach(Array(items.enumerated()), id: \.offset) { _, c in
            let selected = c.value == option.current
            Button {
                if !selected { onSet(option.id, c.value) }
            } label: {
                if selected {
                    Label(c.name, systemImage: "checkmark")
                } else {
                    Text(c.name)
                }
                if let d = c.description {
                    Text(d)
                }
            }
            .accessibilityIdentifier("remote_choice_\(option.id)_\(c.value)")
        }
    }
}

// —— 横幅 ——

/// 连接横幅：没连上时常驻（断开、连接中、重连倒计时、Paused、错误原因），给「去设置」。
/// 远程模式下绝不落回本机灵魂（§1.18 H），这里写明白。连上了就不画。
@MainActor
struct RemoteConnectionBanner: View {
    @Environment(\.palette) private var p
    let status: RemoteLinkStatus?
    let hasEndpoint: Bool
    let onOpenConnect: () -> Void

    var body: some View {
        if status?.state != .connected {
            RemoteRetryClock(status: status) { left in
                let t = texts(left)
                RemoteNotice(title: t.title, detail: t.detail, color: t.color, id: "remote_conn_banner") {
                    Text("远程模式下不会改用本机灵魂回答；要用本机灵魂，点顶上的「本机灵魂」切回去。")
                        .font(.caption2)
                        .foregroundStyle(p.textMuted)
                    Button("去设置", action: onOpenConnect)
                        .font(.footnote)
                        .accessibilityIdentifier("remote_conn_settings")
                }
            }
        }
    }

    private func texts(_ left: Int64?) -> (title: String, detail: String, color: Color) {
        let reason: String? = status.flatMap { s in s.errorCode.map { remoteCodeText($0, s.errorDetail) } }
        if !hasEndpoint {
            return ("还没设置电脑地址", "到「设置 → 远程灵魂」填电脑上 soul 的地址，连上后才能对话。", p.warn)
        }
        guard let state = status?.state else {
            return ("没连上电脑", reason ?? "还没连上。", reason != nil ? p.err : p.warn)
        }
        switch state {
        case .connecting:
            return ("正在连接电脑……", "", p.info)
        case .reconnecting:
            let wait: String
            if let l = left, l > 0 {
                wait = "\(l) 秒后再试一次。"
            } else {
                wait = "正在重试。"
            }
            return ("连接断了，正在重连", wait + (reason.map { "上次的原因：\($0)" } ?? ""), p.warn)
        case .paused:
            return ("连接已暂停", "切到后台时断开了，回到前台会自动重连。", p.info)
        case .disconnected:
            return ("没连上电脑", reason ?? "还没连上。", reason != nil ? p.err : p.warn)
        case .connected:
            return ("已连上", "", p.ok)
        }
    }
}

/// stopReason 的中文说明；正常收尾（end_turn）和没有时不出横幅。
func remoteStopReasonInfo(_ reason: String?, _ p: SoulPalette) -> (String, Color)? {
    guard let r = reason else { return nil }
    switch r {
    case "end_turn": return nil
    case "max_tokens": return ("回复到了长度上限，后面被截断了", p.warn)
    case "max_turn_requests": return ("这一轮的请求次数到了电脑端的上限", p.warn)
    case "refusal": return ("对方拒绝回答这一轮", p.warn)
    case "cancelled": return ("这一轮已停下", p.info)
    default: return ("这一轮结束了（\(r)）", p.info)
    }
}

/// 上一轮收尾的横幅（lastEnd）：结果不明 → 「已发出，结果不明，重连后看结果」+ 手动「重发」（不自动重发）；
/// 出错 → 错误码的人话；其余按 stopReason 说明。resendBlocked 是现在不能重发的原因；nil 表示可以。
@MainActor
struct RemoteTurnEndBanner: View {
    @Environment(\.palette) private var p
    let end: RemoteTurnResult
    let resendBlocked: String?
    let onResend: () -> Void
    let onDismiss: () -> Void

    var body: some View {
        let error = end.error.map { remoteCodeText($0.code, $0.detail) }
        if end.unconfirmed {
            RemoteNotice(
                title: "已发出，结果不明，重连后看结果",
                detail: "这条已经发出去了，但连接断了或超时，不知道电脑收没收到、跑完没有。不会自动重发：重连后先看时间线里有没有结果，再决定要不要重发。"
                    + (error.map { "（\($0)）" } ?? ""),
                color: p.warn,
                id: "remote_unconfirmed"
            ) {
                HStack(spacing: 8) {
                    Button("重发", action: onResend)
                        .buttonStyle(.borderedProminent)
                        .disabled(resendBlocked != nil)
                        .accessibilityIdentifier("remote_resend")
                    Button("知道了", action: onDismiss)
                        .font(.footnote)
                }
                if let b = resendBlocked {
                    Text(b)
                        .font(.caption2)
                        .foregroundStyle(p.textMuted)
                }
            }
        } else if let e = error {
            RemoteNotice(title: "这一轮出错了", detail: e, color: p.err, id: "remote_turn_end") {
                Button("知道了", action: onDismiss)
                    .font(.footnote)
            }
        } else if let info = remoteStopReasonInfo(end.stopReason, p) {
            RemoteNotice(title: info.0, detail: "", color: info.1, id: "remote_turn_end") {
                Button("知道了", action: onDismiss)
                    .font(.footnote)
            }
        }
    }
}

func remoteLastUserText(_ t: RemoteTimeline) -> String? {
    t.items.last(where: { $0.kind == .user })?.text
}

func remoteEmptyHint(connected: Bool, loaded: Bool, canLoad: Bool, resumeOnly: Bool) -> String {
    if loaded && resumeOnly { return "电脑端只接回会话、不回放历史：以前的内容要到电脑上看。在下面说点什么接着聊。" }
    if loaded { return "这个会话还没有内容，在下面说点什么。" }
    if !canLoad { return "电脑上的 agent 不能载入会话：只能看这次连接里开的会话。点左上角开个新会话。" }
    if !connected { return "连上电脑后显示这个会话。" }
    return "正在载入会话……"
}
