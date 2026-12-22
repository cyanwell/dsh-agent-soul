import Combine
import Foundation

/*
 * 远程灵魂（UI-CONTRACT §1.18，FFI 18）：App 作 ACP 客户端，连电脑上的 soul，手机只当界面。
 *
 * 这个文件是界面层的「状态中心」（照安卓 ui/remote/RemoteSoulStore.kt 一比一）：
 * - RemoteSoulStore 收引擎的远程信号（RemoteSignal，适配层把 RemoteObserver 的 11 个回调转成它），
 *   在主线程上归约进 state（RemoteUiState），各页面只读它；
 * - 页面要做的动作（连、断、列会话、载入、发、停、答审批和提问、改配置项）都经它转给引擎，错误落到 error / errorCode；
 * - 「本机灵魂 / 远程灵魂」的显式切换记在 RemoteSoulPrefs，不自动降级（§1.18 H）。
 *
 * 远程会话的内容只在内存里（引擎不落盘，界面这一期也不缓存），App 被杀后重新载入。
 */

/// 一个远程会话在界面上的样子。所有字段都由信号归约而来。
struct RemoteTimeline: Equatable {
    /// 时间线，按 key upsert，保持第一次出现的顺序。
    var items: [RemoteTimelineEntry] = []
    var plan: [RemotePlanStep] = []
    var usage: RemoteContextUsage? = nil
    var config: RemoteSessionConfig? = nil
    /// 挂着的审批卡（同一个 toolKey 引擎只留最新一张）。
    var permissions: [RemoteApproval] = []
    /// 挂着的提问卡。
    var elicitations: [RemoteQuestion] = []
    /// 这台手机发出、还没收尾的回合的 requestId；电脑本机发起的回合引擎不知道（§1.18 C）。
    var inflight: String? = nil
    /// 上一轮收尾的结果（stopReason、错误、结果不明），界面据此显示横幅。
    var lastEnd: RemoteTurnResult? = nil
    /// 这次连接里收到过几次 reset；界面可以用来重置滚动位置。
    var resets: Int = 0
    /// 已经载入过（remoteLoad 或 remoteNewSession 成功过）。
    var loaded: Bool = false

    /// 收起一张卡（审批或提问）。
    mutating func dropRequest(_ requestKey: String) {
        permissions.removeAll { $0.requestKey == requestKey }
        elicitations.removeAll { $0.requestKey == requestKey }
    }
}

/// 远程灵魂的整体状态。
struct RemoteUiState: Equatable {
    var status: RemoteLinkStatus? = nil
    /// 最近一次握手的结果（对方名字、能力、扩展）。断开后保留，供界面判断降级。
    var info: RemoteAgentInfo? = nil
    /// 电脑上的会话（session/list），按页累积。
    var sessions: [RemoteSessionEntry] = []
    var nextCursor: String? = nil
    var sessionsLoaded: Bool = false
    var timelines: [String: RemoteTimeline] = [:]
    /// 不挂在会话上的提问（sessionId 为空，规范允许按请求挂）。
    var looseElicitations: [RemoteQuestion] = []
    /// 电脑端的自家扩展通知（_dev.agentsoul/…），只留最近一条，这一期不接到灵境。
    var lastExtMethod: String? = nil
    var lastExtParams: String? = nil

    func timeline(_ sessionId: String) -> RemoteTimeline {
        timelines[sessionId] ?? RemoteTimeline()
    }

    var connected: Bool { status?.state == .connected }

    /// 界面上「来自 <电脑名>」：电脑名取 agentTitle，没有就用 agentName（§1.18 H）。
    var desktopName: String? {
        guard let i = info else { return nil }
        if let t = i.agentTitle, !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return t }
        return i.agentName
    }

    /// 改一个会话的时间线（没有就先建一份空的）。
    mutating func withTimeline(_ sessionId: String, _ change: (inout RemoteTimeline) -> Void) {
        var t = timeline(sessionId)
        change(&t)
        timelines[sessionId] = t
    }
}

/// 连电脑上的 soul 要的参数（不含凭证，可以落盘）。
struct RemoteEndpoint: Equatable {
    var url: String
    var pin: String? = nil
    var header: String = RemoteEndpoint.defaultAuthHeader
    var prefix: String = RemoteEndpoint.defaultAuthPrefix
    /// device-token / acp-token / none（none 只给 debug 构建连本机测试）。
    var source: String = RemoteEndpoint.authSourceDevice

    static let defaultAuthHeader = "Authorization"
    static let defaultAuthPrefix = "Bearer "
    static let authSourceDevice = "device-token"
    static let authSourceAcp = "acp-token"
    static let authSourceNone = "none"

    /// 交给引擎的地址（去掉首尾空白）。
    var targetUrl: String { url.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// 交给引擎的 pin：去掉首尾空白，空的当没填。
    var targetPin: String? {
        guard let p = pin?.trimmingCharacters(in: .whitespacesAndNewlines), !p.isEmpty else { return nil }
        return p
    }

    func auth() -> RemoteAuthSpec {
        RemoteAuthSpec(header: header.trimmingCharacters(in: .whitespacesAndNewlines), prefix: prefix, source: source)
    }
}

/// 「本机灵魂 / 远程灵魂」的选择和上次连的地址。只存在 App 自己的 UserDefaults 里，不含凭证。
/// 只在主线程上用（由 RemoteSoulStore 持有）。
final class RemoteSoulPrefs {
    private let defaults = UserDefaults.standard

    /// 值要变之前调（状态中心借它发 objectWillChange，页面跟着刷新）。
    var willChange: (() -> Void)? = nil

    /// true = 对话页走电脑上的灵魂。显式切换，电脑离线也不自动回到本机（§1.18 H）。
    private(set) var remoteMode: Bool
    /// 记过远程地址（连上过一次）。对话页的「本机 / 远程」切换条只在这之后出现，没用过远程灵魂的人看不到它。
    private(set) var hasEndpoint: Bool
    /// 远程模式下当前打开的会话（切换、新建都会变），页面看它。
    private(set) var currentSessionId: String?

    init() {
        remoteMode = defaults.bool(forKey: Keys.mode)
        hasEndpoint = !(defaults.string(forKey: Keys.url) ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        currentSessionId = defaults.string(forKey: Keys.lastSession)
    }

    func setRemoteMode(_ on: Bool) {
        willChange?()
        defaults.set(on, forKey: Keys.mode)
        remoteMode = on
    }

    var endpoint: RemoteEndpoint? {
        get {
            guard let url = defaults.string(forKey: Keys.url), !url.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
            return RemoteEndpoint(
                url: url,
                pin: defaults.string(forKey: Keys.pin),
                header: defaults.string(forKey: Keys.header) ?? RemoteEndpoint.defaultAuthHeader,
                prefix: defaults.string(forKey: Keys.prefix) ?? RemoteEndpoint.defaultAuthPrefix,
                source: defaults.string(forKey: Keys.source) ?? RemoteEndpoint.authSourceDevice
            )
        }
        set {
            willChange?()
            if let v = newValue {
                defaults.set(v.url, forKey: Keys.url)
                defaults.set(v.pin, forKey: Keys.pin)
                defaults.set(v.header, forKey: Keys.header)
                defaults.set(v.prefix, forKey: Keys.prefix)
                defaults.set(v.source, forKey: Keys.source)
            } else {
                for k in [Keys.url, Keys.pin, Keys.header, Keys.prefix, Keys.source] {
                    defaults.removeObject(forKey: k)
                }
            }
            hasEndpoint = newValue != nil
        }
    }

    /// 远程模式下上次打开的会话，回到对话页时接着开它。
    var lastSessionId: String? {
        get { currentSessionId }
        set {
            willChange?()
            defaults.set(newValue, forKey: Keys.lastSession)
            currentSessionId = newValue
        }
    }

    /// UserDefaults 的键（对话页用 @AppStorage 看模式和地址，免得整页跟着远程状态重画）。
    enum Keys {
        static let mode = "remote_soul.remote_mode"
        static let url = "remote_soul.url"
        static let pin = "remote_soul.pin"
        static let header = "remote_soul.auth_header"
        static let prefix = "remote_soul.auth_prefix"
        static let source = "remote_soul.auth_source"
        static let lastSession = "remote_soul.last_session"
    }
}

/// 远程灵魂的状态中心，App 里只有一份（RemoteSoulStore.shared）。
///
/// 引擎的远程回调在 soul-ui-dispatch 线程上，适配层只把它转成 RemoteSignal 塞进这里的 AsyncStream（不阻塞、不回头调引擎，§1.9）；
/// 这里在主线程上按先后取出来归约。所有状态只在主线程上改。
@MainActor
final class RemoteSoulStore: ObservableObject {
    static let shared = RemoteSoulStore()

    let prefs = RemoteSoulPrefs()

    @Published private(set) var state = RemoteUiState()
    /// 最近一次动作失败的人话说明，界面显示后调 dismissError()。
    @Published private(set) var error: String? = nil
    /// 和 error 同时出现的错误码（§1.18 G，比如 LINK_NOT_PAIRED、REMOTE_CWD_REQUIRED），页面按码分支，别比对人话。
    @Published private(set) var errorCode: String? = nil
    /// 有动作在跑。
    @Published private(set) var busy = false

    private var busyCount = 0
    /// 正在跑 remoteConnect（防重入，ensureConnected 用）。
    private var connecting = false
    /// 远程信号：适配层在派发线程上塞进来，pump 在主线程上取。
    private let signals: AsyncStream<RemoteSignal>
    /// 交给 remoteConnect 的闭包（只往流里塞，不阻塞）。
    private let emit: RemoteSignalHandler
    private var pump: Task<Void, Never>? = nil
    private var generationWatch: Task<Void, Never>? = nil

    private init() {
        var captured: AsyncStream<RemoteSignal>.Continuation?
        signals = AsyncStream<RemoteSignal>(bufferingPolicy: .unbounded) { captured = $0 }
        let continuation = captured
        emit = { signal in
            continuation?.yield(signal)
        }
        prefs.willChange = { [weak self] in
            guard let self = self else { return }
            self.objectWillChange.send()
        }
        startPump()
        watchGeneration()
    }

    /// 当前的引擎（AppModel 里那一份）。
    private var engine: EngineApi { AppModel.shared.engine }

    private func startPump() {
        let stream = signals
        pump = Task { [weak self] in
            for await signal in stream {
                guard let self = self else { return }
                self.handle(signal)
            }
        }
    }

    /// 引擎重开（方舟还原）会断开远程连接、旧观察者作废：清掉状态；远程模式下用记下的地址重连。
    private func watchGeneration() {
        generationWatch = Task { [weak self] in
            var seen = EngineBus.shared.generation
            for await g in EngineBus.shared.$generation.values {
                if g == seen { continue }
                seen = g
                guard let self = self else { return }
                self.engineRestarted()
            }
        }
    }

    private func engineRestarted() {
        state = RemoteUiState()
        connecting = false
        if prefs.remoteMode, let ep = prefs.endpoint {
            connect(ep)
        }
    }

    func dismissError() {
        error = nil
        errorCode = nil
    }

    /// 幂等的「保证连着」：已连上、正在连、在重连、已暂停（回前台引擎自己会连）时什么都不做；
    /// 没记过地址也不做。远程对话页进来、模式开关切到远程时都调它，不会两次 remoteConnect 互相顶掉。
    func ensureConnected() {
        if let st = state.status?.state {
            switch st {
            case .connected, .connecting, .reconnecting, .paused:
                return
            case .disconnected:
                break
            }
        }
        guard let ep = prefs.endpoint else { return }
        connect(ep)
    }

    /// 忘掉远程地址（§1.18 H：linkUnpair 会清掉引擎里的远程地址和凭证）：App 这边也忘掉地址、当前会话，切回本机，状态清空。
    /// iOS 这一版没有「连接电脑」（也就没有取消配对），留着给以后接。
    func forget() {
        // 引擎那边记在 config/link.json 的远程地址也忘掉（remoteForget：幂等、不抛错，连着的先断开）
        let e = engine
        Task { await e.remoteForget() }
        prefs.endpoint = nil
        prefs.lastSessionId = nil
        prefs.setRemoteMode(false)
        state = RemoteUiState()
    }

    // —— 动作 ——

    /// 连上并握手。成功后引擎负责断线重连（§1.18 F）；地址等参数记进 prefs（不含凭证）。
    /// onDone 在主线程上调。同一时间只跑一次 remoteConnect。
    func connect(_ endpoint: RemoteEndpoint, onDone: ((Bool) -> Void)? = nil) {
        if connecting { return }
        connecting = true
        let emit = self.emit
        act(onFail: {
            self.connecting = false
            self.refreshStatus()
            onDone?(false)
        }) { e in
            let info = try await e.remoteConnect(url: endpoint.targetUrl, pin: endpoint.targetPin, auth: endpoint.auth(), onSignal: emit)
            self.connecting = false
            self.prefs.endpoint = endpoint
            let status = await e.remoteStatus()
            self.state.info = info
            self.state.status = status
            onDone?(true)
        }
    }

    /// 断开并停掉自动重连。电脑上在跑的回合照常跑完。
    func disconnect() {
        act { e in
            await e.remoteDisconnect()
            let status = await e.remoteStatus()
            self.state.status = status
        }
    }

    /// 不联网，读一次当前连接状态（页面进来时用）。
    func refreshStatus() {
        act(quiet: true) { e in
            let status = await e.remoteStatus()
            self.state.status = status
        }
    }

    /// 存或清 ACP 专用凭证（auth.source = acp-token 时用）。明文只经过这一次调用。
    func setToken(_ token: String?, onDone: (() -> Void)? = nil) {
        let t = token.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : $0 }
        act { e in
            try await e.remoteSetToken(t)
            onDone?()
        }
    }

    /// 电脑上的会话列表；more 为 true 时接着上一页的游标往下取。
    func loadSessions(more: Bool = false) {
        act { e in
            let cursor = more ? self.state.nextCursor : nil
            if more && cursor == nil { return }
            let page = try await e.remoteSessions(cursor: cursor)
            if more {
                var merged = self.state.sessions
                for s in page.items where !merged.contains(where: { $0.sessionId == s.sessionId }) {
                    merged.append(s)
                }
                self.state.sessions = merged
            } else {
                self.state.sessions = page.items
            }
            self.state.nextCursor = page.nextCursor
            self.state.sessionsLoaded = true
        }
    }

    /// 开新会话，它成为「当前会话」。cwd 不填用电脑端给的默认目录。
    func newSession(cwd: String? = nil, onOpened: ((String) -> Void)? = nil) {
        let dir = cwd.flatMap { c -> String? in
            let t = c.trimmingCharacters(in: .whitespacesAndNewlines)
            return t.isEmpty ? nil : t
        }
        act { e in
            let info = try await e.remoteNewSession(cwd: dir)
            self.prefs.lastSessionId = info.sessionId
            let cfg = await e.remoteConfig(sessionId: info.sessionId)
            self.state.sessions = [info] + self.state.sessions.filter { $0.sessionId != info.sessionId }
            self.state.withTimeline(info.sessionId) { t in
                t.loaded = true
                t.config = cfg
            }
            onOpened?(info.sessionId)
        }
    }

    /// 载入一个会话的历史，它成为「当前会话」。对方声明了扩展、时间线里已经有带 seq 的项时增量补拉，
    /// 否则整份重放（引擎先发 reset）。
    func open(_ sessionId: String) {
        act { e in
            self.prefs.lastSessionId = sessionId
            let s = self.state
            let afterSeq: UInt64? = s.info?.ext != nil ? s.timeline(sessionId).items.compactMap { $0.seq }.max() : nil
            _ = try await e.remoteLoad(sessionId: sessionId, afterSeq: afterSeq)
            let cfg = await e.remoteConfig(sessionId: sessionId)
            self.state.withTimeline(sessionId) { t in
                t.loaded = true
                if let c = cfg { t.config = c }
            }
        }
    }

    /// 会话抽屉里选中（或刚新建）一个会话后调：一般就是 open（载入，成为「当前会话」）。
    /// 两种情况不再载入，只把它记成当前会话：
    /// - 刚新建的：newSession 已经把它设成当前会话、标了已载入，再 load 一次是白跑，对方不支持 load 时还会报错；
    /// - 对方既不能载入也不能接回（§1.18 B）：本次连接里开过、内存里已有的会话，直接看内存里的。
    func openFromSheet(_ sessionId: String) {
        let inMemory = state.timeline(sessionId).loaded
        let cannotLoad = state.info.map { !$0.loadSession && !$0.resume } ?? false
        if inMemory && (prefs.lastSessionId == sessionId || cannotLoad) {
            prefs.lastSessionId = sessionId
        } else {
            open(sessionId)
        }
    }

    /// 发一轮（发出即返回，过程和结果走信号）。手动「重发」同一条时把原来的 requestId 传回来。
    /// 结果不明时绝不自动重发（§1.18 C）。onFail、onSent 在主线程上调。
    func send(sessionId: String, text: String, requestId: String, onFail: (() -> Void)? = nil, onSent: ((String) -> Void)? = nil) {
        act(onFail: onFail) { e in
            self.state.withTimeline(sessionId) { t in
                t.inflight = requestId
                t.lastEnd = nil
            }
            do {
                try await e.remotePrompt(sessionId: sessionId, text: text, requestId: requestId)
            } catch {
                // 没发出去：撤掉「在跑」标记；发出后结果不明（Network AfterSend）的，等 turnEnded(unconfirmed) 来定
                if !remoteIsAfterSend(error) {
                    self.state.withTimeline(sessionId) { t in
                        if t.inflight == requestId { t.inflight = nil }
                    }
                }
                throw error
            }
            self.prefs.lastSessionId = sessionId
            onSent?(requestId)
        }
    }

    /// 停下这个会话的回合；挂着的审批、提问由引擎一并按取消答掉。
    func cancel(_ sessionId: String) {
        act { e in
            try await e.remoteCancel(sessionId: sessionId)
        }
    }

    /// 答审批。手机只给「允许一次 / 拒绝」；对方没给「拒绝一次」（canReject = false）时，
    /// 拒绝由引擎走「停下这一轮」（§1.18 E）。返回 false 表示没送出去（已答、已撤回、已断线），卡片照样收起。
    func answerPermission(sessionId: String, requestKey: String, allow: Bool) {
        act { e in
            _ = await e.remoteAnswerPermission(requestKey: requestKey, allow: allow)
            self.state.withTimeline(sessionId) { t in
                t.permissions.removeAll { $0.requestKey == requestKey }
            }
        }
    }

    /// 答提问。表单模式 accept 时带 contentJson（引擎按 schema 校验，不合规什么都不发）。
    func answerElicitation(sessionId: String?, requestKey: String, action: RemoteElicitReply, contentJson: String?, onFail: (() -> Void)? = nil, onDone: (() -> Void)? = nil) {
        act(onFail: onFail) { e in
            _ = try await e.remoteAnswerElicitation(requestKey: requestKey, action: action, contentJson: contentJson)
            self.dropElicitation(sessionId: sessionId, requestKey: requestKey)
            onDone?()
        }
    }

    /// 设一个配置项（模型、思考档位）。值只能从 choices 里选，引擎不发列表外的值。
    func setConfig(sessionId: String, configId: String, value: String) {
        act { e in
            let c = try await e.remoteSetConfig(sessionId: sessionId, configId: configId, value: value)
            self.state.withTimeline(sessionId) { t in
                t.config = c
            }
        }
    }

    // —— 远程信号（RemoteObserver 的 11 个回调，§1.18 F），主线程上归约 ——

    private func handle(_ signal: RemoteSignal) {
        switch signal {
        case let .connection(status):
            state.status = status
        case let .item(sessionId, item, _):
            state.withTimeline(sessionId) { t in
                if let i = t.items.firstIndex(where: { $0.key == item.key }) {
                    t.items[i] = item
                } else {
                    t.items.append(item)
                }
            }
        case let .reset(sessionId):
            state.withTimeline(sessionId) { t in
                t.items = []
                t.plan = []
                t.resets += 1
            }
        case let .plan(sessionId, entries):
            state.withTimeline(sessionId) { t in
                t.plan = entries
            }
        case let .usage(sessionId, usage):
            state.withTimeline(sessionId) { t in
                t.usage = usage
            }
        case let .config(sessionId, config):
            state.withTimeline(sessionId) { t in
                t.config = config
            }
        case let .permission(sessionId, request):
            state.withTimeline(sessionId) { t in
                t.permissions.removeAll { $0.requestKey == request.requestKey }
                t.permissions.append(request)
            }
        case let .elicitation(sessionId, request):
            if let sid = sessionId {
                state.withTimeline(sid) { t in
                    t.elicitations.removeAll { $0.requestKey == request.requestKey }
                    t.elicitations.append(request)
                }
            } else {
                state.looseElicitations.removeAll { $0.requestKey == request.requestKey }
                state.looseElicitations.append(request)
            }
        case let .withdrawn(sessionId, requestKey):
            if let sid = sessionId {
                state.withTimeline(sid) { t in
                    t.dropRequest(requestKey)
                }
            } else {
                // 不知道挂在哪个会话：每个会话都找一遍
                var s = state
                s.looseElicitations.removeAll { $0.requestKey == requestKey }
                for key in Array(s.timelines.keys) {
                    s.timelines[key]?.dropRequest(requestKey)
                }
                state = s
            }
        case let .turnEnded(end):
            state.withTimeline(end.sessionId) { t in
                if t.inflight == end.requestId { t.inflight = nil }
                t.lastEnd = end
            }
        case let .ext(method, paramsJson):
            state.lastExtMethod = method
            state.lastExtParams = paramsJson
        }
    }

    // —— 内部 ——

    private func dropElicitation(sessionId: String?, requestKey: String) {
        if let sid = sessionId {
            state.withTimeline(sid) { t in
                t.elicitations.removeAll { $0.requestKey == requestKey }
            }
        } else {
            state.looseElicitations.removeAll { $0.requestKey == requestKey }
        }
    }

    /// 在主线程上起一个任务调引擎（引擎方法自己会到后台线程上去）；失败的人话落到 error（quiet 时不报）。
    private func act(quiet: Bool = false, onFail: (() -> Void)? = nil, _ block: @escaping (EngineApi) async throws -> Void) {
        let e = engine
        Task<Void, Never> {
            self.busyCount += 1
            self.busy = true
            do {
                try await block(e)
            } catch {
                if !quiet {
                    self.errorCode = remoteErrorCode(error)
                    self.error = remoteErrorText(error)
                }
                onFail?()
            }
            self.busyCount -= 1
            self.busy = self.busyCount > 0
        }
    }

    /// App 生成的 requestId：字母、数字、-，36 个字符（§1.18 C 要求 1..=64）。
    static func newRequestId() -> String {
        UUID().uuidString
    }
}

/// 发出后断线或超时、结果不明（Network AfterSend）。
func remoteIsAfterSend(_ error: Error) -> Bool {
    if case let .network(afterSend, _)? = (error as? EngineError)?.remote { return afterSend }
    return false
}

/// 异常里的错误码（没有码的类型返回 nil）。
func remoteErrorCode(_ error: Error) -> String? {
    guard let f = (error as? EngineError)?.remote else { return nil }
    switch f {
    case let .invalid(code, _): return code
    case let .gate(code, _): return code
    case let .notConfigured(code, _): return code
    case let .busy(code, _): return code
    case let .readOnly(code, _): return code
    case .notFound, .network, .http, .tls, .cancelled, .other:
        return nil
    }
}

/// 远程灵魂的错误 → 人话（§1.18 G）。别处没有的码原样带上，便于排查。
func remoteErrorText(_ error: Error) -> String {
    guard let e = error as? EngineError else { return "出错了：\(error.localizedDescription)" }
    // 不是引擎抛的（比如演示模式）：适配层已经写好了人话
    guard let f = e.remote else { return e.message }
    switch f {
    case let .invalid(code, detail): return remoteCodeText(code, detail)
    case let .gate(code, detail): return remoteCodeText(code, detail)
    case let .notConfigured(code, detail): return remoteCodeText(code, detail)
    case let .busy(code, detail): return remoteCodeText(code, detail)
    case let .readOnly(_, detail): return "数据整体只读，这一项存不了：\(detail)"
    case let .notFound(what): return "电脑上没有这个会话了（\(what)）"
    case let .network(afterSend, detail):
        return afterSend ? "已经发出，但连接断了或超时，结果不明。重连后看结果，先别重发" : "连不上电脑：\(detail)"
    case let .http(status, detail): return "电脑那边拒绝了连接（HTTP \(status)）：\(detail)"
    case let .tls(detail): return "证书对不上：\(detail)。用了隧道的话，看看地址和证书指纹（pin）是不是填对了"
    case .cancelled: return "已取消"
    case let .other(detail): return "出错了：\(detail)"
    }
}

/// 回调里的错误码（RemoteLinkStatus.errorCode、RemoteTurnResult.error.code）也用这一套。
func remoteCodeText(_ code: String?, _ detail: String?) -> String {
    let d: String? = {
        guard let v = detail, !v.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        return v
    }()
    let text: String?
    switch code ?? "" {
    case "LINK_URL_INVALID": text = "地址不对：要写成 ws://局域网IP:端口/api/acp/ws 或 wss://主机名/api/acp/ws，不能带用户名密码、问号参数"
    case "LINK_ADDRESS_NOT_LAN": text = "ws:// 只能连局域网地址；跨网请用隧道的 wss:// 地址"
    case "LINK_PIN_INVALID": text = "证书指纹不对：要 base64 的 SHA-256（可带 sha256/ 前缀），ws:// 不用填"
    case "REMOTE_AUTH_INVALID": text = "鉴权设置不对"
    case "REMOTE_TOKEN_MISSING": text = "选了「专用凭证」，但还没存凭证"
    case "LINK_KIND_MISMATCH": text = "连接类型不对"
    case "LINK_NOT_PAIRED": text = "这台手机还没和电脑配对：先在「连接电脑」里配对"
    case "LINK_UNPAIRED": text = "电脑那边取消了这台手机，或者凭证解不开了：要重新配对"
    case "LINK_FORBIDDEN": text = "电脑拒绝了这台手机（403）：看看电脑上的远程灵魂设置有没有放行这台设备"
    case "REMOTE_NOT_AVAILABLE": text = "电脑上的 soul 没开远程灵魂（ACP）端点，或者版本太旧"
    case "LINK_HOST_REJECTED": text = "电脑拒绝了这个主机名（Host 不在允许列表里）"
    case "LINK_TLS": text = "证书对不上"
    case "LINK_UNREACHABLE": text = "连不上电脑：看看电脑开着没有、在不在同一个网络、地址对不对"
    case "ACP_CLOSED": text = "还没连上电脑，消息没有发出去（不会改由本机灵魂回答）"
    case "ACP_RPC": text = "电脑那边报错"
    case "ACP_AUTH_REQUIRED": text = "电脑上这个后端要先登录：请在电脑上登录后再试"
    case "ACP_DECODE": text = "电脑回的内容看不懂（协议对不上）"
    case "ACP_VERSION": text = "电脑上的 soul 协议版本对不上，两边要升级到同一代"
    case "ACP_UNSUPPORTED": text = "电脑那边不支持这个操作"
    case "ACP_INVALID": text = "这个值电脑那边不接受"
    case "REMOTE_CWD_REQUIRED": text = "电脑没给默认工作目录：先刷新一次会话列表，或者手动填一个目录"
    case "REMOTE_BUSY": text = "这个会话正在载入，稍等一下"
    case "TURN_ACTIVE": text = "这个会话上一轮还没结束"
    case "REMOTE_FORM_INVALID": text = "表单没填完整或格式不对"
    case "REMOTE_NO_IMAGES": text = "远程灵魂这一期只能发文字"
    case "INVALID_INPUT": text = "输入不合规"
    default: text = nil
    }
    guard let t = text else {
        let joined = [code, d].compactMap { $0 }.joined(separator: "：")
        return joined.isEmpty ? "出错了" : joined
    }
    guard let dd = d else { return t }
    return "\(t)（\(dd)）"
}
