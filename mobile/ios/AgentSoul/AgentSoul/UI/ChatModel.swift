import Combine
import PhotosUI
import SwiftUI
import UIKit

/// 会话的本地改名（同安卓 SessionPrefs：只存这台手机，不改引擎里的会话标题）。
@MainActor
final class SessionTitles: ObservableObject {
    static let shared = SessionTitles()

    @Published private(set) var titles: [String: String]
    private let defaults: UserDefaults
    private static let key = "session_titles_local"

    private init() {
        // UI 测试用单独的存储，每次启动清空，免得上一次改的名字带进来
        let d: UserDefaults
        if ProcessInfo.processInfo.arguments.contains("-ui-testing") {
            d = UserDefaults(suiteName: "dev.agentsoul.uitesting") ?? .standard
            d.removeObject(forKey: SessionTitles.key)
        } else {
            d = .standard
        }
        defaults = d
        titles = (d.dictionary(forKey: SessionTitles.key) as? [String: String]) ?? [:]
    }

    /// 界面上显示的标题：改过名的用改的，否则用引擎里的标题，都没有就「会话 + id 尾巴」。
    func title(_ s: SessionItem) -> String {
        titles[s.id] ?? s.title ?? "会话 \(String(s.id.suffix(10)))"
    }

    /// 空串 = 恢复原标题。最多 40 字、去掉换行。
    func rename(_ id: String, _ raw: String) {
        let t = String(raw.replacingOccurrences(of: "\n", with: " ").trimmingCharacters(in: .whitespaces).prefix(40))
        titles[id] = t.isEmpty ? nil : t
        defaults.set(titles, forKey: SessionTitles.key)
    }

    /// 会话被删掉时把本地记录一起清掉。
    func forget(_ id: String) {
        titles[id] = nil
        defaults.set(titles, forKey: SessionTitles.key)
    }
}

/// 进行中的回合在界面上的样子。续跑、接回的回合 userText 是空的（那一句已经在历史帧里）。
struct LiveState: Equatable {
    var userText: String
    /// 用户这句带了几张图（只用来显示）。
    var imageCount = 0
    var phase: TurnPhase = .queued
    var text = ""
    var reasoning = ""
    var tools: [ToolRun] = []
}

/// 让列表滚到某一条（加载更早以后滚回原来最上面那条）。serial 每次加一，同一条也能再滚一次。
struct ChatScrollRequest: Equatable {
    let serial: Int
    let target: String
}

/// 对话页：当前会话、历史帧（能往前翻）、进行中的回合、提问和审批、续跑 / 放弃、水位和换气、贴图。
/// 红线（同安卓）：结果不明永不自动重发；一个会话同时只有一个回合，回合进行中再发是插话。
///
/// 回合的显示只有一条路：发消息（startTurn）、续跑（resolveInterrupted 选 resume）、接回（attachTurn）
/// 都进 follow(sessionId:opening:)。那里争取后台时间、接着推更新，结束时统一收尾（重读帧、水位、会话列表）。
/// 切会话、页面消失时只停止跟随，不取消回合。
@MainActor
final class ChatModel: ObservableObject {
    let engine: EngineApi
    private let titles = SessionTitles.shared
    private let bus = EngineBus.shared

    /// 一页帧数和最多保留的帧数（同安卓：100 / 2000）。
    static let pageSize: UInt32 = 100
    static let maxFrames = 2000

    @Published var sessions: [SessionItem] = []
    @Published var currentId: String? = nil
    @Published var items: [ChatItem] = []
    @Published var live: LiveState? = nil
    /// 流式回复解析好的 Markdown 块（后台解析，比 live.text 慢一拍；空的时候界面先按原文显示）。
    @Published private(set) var liveBlocks: [MdBlock] = []
    @Published var error: String? = nil
    /// 一句短提示（换气完成之类），几秒后自己收起。
    @Published var notice: String? = nil
    @Published var readiness: Readiness? = nil
    @Published var input = ""
    @Published var ask: AskPrompt? = nil
    @Published var approval: ApprovalPrompt? = nil
    /// 前面还有更早的帧（「加载更早」按钮）。
    @Published private(set) var hasMore = false
    @Published private(set) var loadingEarlier = false
    /// 现在手里有几帧（按钮上显示）。
    @Published private(set) var frameCount = 0
    @Published private(set) var scrollRequest: ChatScrollRequest? = nil
    /// 正在续跑 / 放弃：横幅按钮置灰。
    @Published private(set) var resolving = false
    /// 当前会话的上下文水位（肺活量条）；取不到是 nil，不显示。
    @Published private(set) var vitals: ContextUsage? = nil
    /// 当前选中模型的能力（附件入口按 supportsVision 置灰）；取不到是 nil，当作不知道。
    @Published private(set) var profile: ModelProfile? = nil
    @Published private(set) var compacting = false
    /// 选好、还没发的图。
    @Published var attachments: [ChatAttachment] = []
    @Published private(set) var loadingImages = false
    /// 显示视觉门禁（当前模型不收图片时点了附件入口，或者带图发送被拦下）。
    @Published var visionGateShown = false

    /// 回合从哪来。
    private enum Opening {
        case send(text: String, images: [ChatAttachment])
        case resume
        case attach(turnId: String)
    }

    /// 正在跟的回合（同一时间只跟一个）。token 认「还是不是这一次跟随」：被换下来的那次什么都不做。
    private struct Following {
        let token: UUID
        let sessionId: String
        var turnId: String? = nil
        var task: Task<Void, Never>? = nil
    }

    private var following: Following? = nil
    private var control: TurnControl? = nil
    private var frames: [FrameItem] = []
    private var started = false
    /// 对话页在屏幕上（切到别的底栏页时为 false，这时不接回）。
    private var visible = false
    /// 回合进行中切到后台时争取把这一轮跑完。只在 follow() 里 begin。
    private let background = BackgroundTurnGuard()
    /// 停止跟随时还在跑的回合：后台时间留到总线报它结束再还。
    private var guardedTurnId: String? = nil
    /// 最近跟过的回合（它结束时自己已经收过尾，总线再报就不重读了）。
    private var lastFollowedTurnId: String? = nil
    private var scrollSerial = 0
    private var mdTask: Task<Void, Never>? = nil
    private var mdDirty = false
    private var mdGeneration = 0
    private var vitalsTask: Task<Void, Never>? = nil
    private var noticeTask: Task<Void, Never>? = nil
    private var subscriptions = Set<AnyCancellable>()

    init(engine: EngineApi) {
        self.engine = engine
        // 总线在主线程上发；这里再显式切一次主线程，免得依赖推断
        bus.turnEnded
            .sink { [weak self] e in
                guard let self = self else { return }
                Task { @MainActor in self.onTurnEnded(e) }
            }
            .store(in: &subscriptions)
        bus.turnStarted
            .sink { [weak self] t in
                guard let self = self else { return }
                Task { @MainActor in self.onTurnStarted(t) }
            }
            .store(in: &subscriptions)
    }

    var currentTitle: String {
        guard let id = currentId, let s = sessions.first(where: { $0.id == id }) else { return "对话" }
        return titles.title(s)
    }

    /// 进页面（每次出现都调）：读模型状态。第一次打开最近的会话（一个都没有就新建一个）；
    /// 之后重读当前会话、重取水位和模型能力（可能刚在设置里换过模型），有回合在跑就接回。
    func start() async {
        visible = true
        await refreshReadiness()
        if !started {
            started = true
            await reloadSessions()
            if currentId == nil {
                if let first = sessions.first {
                    await open(first.id)
                } else {
                    await newSession()
                }
            }
            return
        }
        await reloadSessions()
        if let id = currentId {
            await open(id)
        }
    }

    /// 页面不在了（切到别的底栏页）：停止跟随，回合照常跑。
    func pageHidden() {
        visible = false
        stopFollowing()
    }

    func refreshReadiness() async {
        do {
            readiness = try await engine.status().llm
        } catch {
            self.error = describeError(error)
        }
    }

    func reloadSessions() async {
        do {
            sessions = try await engine.listSessions()
        } catch {
            self.error = describeError(error)
        }
    }

    /// 打开一个会话：先读帧，再取水位和模型能力，再看这个会话有没有回合在跑（有就接回，G05）。
    /// 切到别的会话时先停止跟随原来那个回合（不取消它）。
    func open(_ id: String) async {
        // 正在跟这个会话的回合：不重读（帧里已经有这一句，再读会和进行中的显示重复）
        if currentId == id && following != nil { return }
        if currentId != id {
            stopFollowing()
            currentId = id
            frames = []
            items = []
            hasMore = false
            frameCount = 0
            error = nil
            vitals = nil
            visionGateShown = false
            await reloadFrames(id, keepLoaded: false)
        } else {
            await reloadFrames(id, keepLoaded: true)
        }
        guard currentId == id else { return }
        await refreshHarness()
        await attachIfRunning(id)
    }

    /// 重读当前会话的帧（保留已经往前翻过的历史）。
    func loadFrames() async {
        guard let id = currentId else { return }
        await reloadFrames(id, keepLoaded: true)
    }

    /// keepLoaded：同一个会话刷新时，保留已经往前翻过的历史（最多 2000 帧）；换会话从最近 100 帧开始。
    private func reloadFrames(_ sid: String, keepLoaded: Bool) async {
        guard currentId == sid else { return }
        let want = keepLoaded ? min(Self.maxFrames, max(Int(Self.pageSize), frames.count + 20)) : Int(Self.pageSize)
        do {
            let batch = try await engine.frames(sessionId: sid, beforeSeq: nil, limit: UInt32(want))
            guard currentId == sid else { return }
            setFrames(batch.frames, hasMore: batch.hasMore)
        } catch {
            if currentId == sid { self.error = describeError(error) }
        }
    }

    private func setFrames(_ list: [FrameItem], hasMore more: Bool) {
        frames = list
        frameCount = list.count
        hasMore = more
        items = groupFrames(list)
    }

    /// 加载更早（G04）：往前翻一页，加载后让列表滚回原来最上面那条，位置不跳。
    func loadEarlier() async {
        guard let sid = currentId, hasMore, !loadingEarlier, frames.count < Self.maxFrames,
              let oldest = frames.first else { return }
        let anchorSeq = items.first?.startSeq
        loadingEarlier = true
        defer { loadingEarlier = false }
        do {
            let batch = try await engine.frames(sessionId: sid, beforeSeq: oldest.seq, limit: Self.pageSize)
            guard currentId == sid else { return }
            let known = Set(frames.map { $0.seq })
            let older = batch.frames.filter { !known.contains($0.seq) }
            setFrames(older + frames, hasMore: batch.hasMore)
            if let seq = anchorSeq, let target = chatItemId(covering: seq, in: items) {
                scrollSerial += 1
                scrollRequest = ChatScrollRequest(serial: scrollSerial, target: target)
            }
        } catch {
            self.error = describeError(error)
        }
    }

    /// 新会话。回合在跑时也可以建：原来那个回合照常跑，只是不再跟着显示。
    func newSession() async {
        do {
            let s = try await engine.createSession(title: nil)
            await reloadSessions()
            await open(s.id)
        } catch {
            self.error = describeError(error)
        }
    }

    func delete(_ s: SessionItem) async {
        do {
            try await engine.deleteSession(id: s.id)
            titles.forget(s.id)
            await reloadSessions()
            if currentId == s.id {
                stopFollowing()
                currentId = nil
                frames = []
                items = []
                hasMore = false
                frameCount = 0
                vitals = nil
                if let first = sessions.first {
                    await open(first.id)
                } else {
                    await newSession()
                }
            }
        } catch {
            self.error = describeError(error)
        }
    }

    /// 发送：没有回合在跑就开新回合（可以带图）；回合在跑就是插话（只有文字）。
    func send() {
        let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let sid = currentId else { return }
        if live != nil {
            guard !text.isEmpty, let c = control else { return }
            do {
                try c.steer(text)
                input = ""
            } catch {
                // 收尾时插话没进去（TURN_FINISHING）或回合刚好结束：原文留在输入框里，不自动重发
                self.error = describeError(error)
            }
            return
        }
        let images = attachments
        guard !text.isEmpty || !images.isEmpty else { return }
        if !images.isEmpty && profile?.supportsVision == false {
            // 视觉门禁：当前模型不收图片，先不发（不只靠引擎报错）
            visionGateShown = true
            return
        }
        input = ""
        attachments = []
        error = nil
        visionGateShown = false
        follow(sessionId: sid, opening: .send(text: text, images: images))
    }

    /// 续跑横幅（G01）：续跑返回的回合和发消息走同一条显示路径；放弃就重读一遍。永不自动重发。
    func resolve(_ action: ResolveAction) {
        guard let sid = currentId, !resolving, following == nil else { return }
        error = nil
        switch action {
        case .resume:
            follow(sessionId: sid, opening: .resume)
        case .abandon:
            resolving = true
            Task {
                do {
                    _ = try await self.engine.resolveInterrupted(sessionId: sid, action: .abandon)
                } catch {
                    self.error = describeError(error)
                }
                await self.bus.refreshPending()
                self.resolving = false
                if self.currentId == sid {
                    await self.reloadFrames(sid, keepLoaded: true)
                }
            }
        }
    }

    // —— 跟随回合（发消息、续跑、接回共用）——

    /// 开始跟随一个回合：同一时间只跟一个；先争取后台时间（唯一的 begin），再拿回合、接着推更新。
    private func follow(sessionId sid: String, opening: Opening) {
        stopFollowing()
        // 上一个回合可能还在收尾（重读帧），它的显示先收掉，免得新回合的字接在旧的后面
        clearLive()
        let token = UUID()
        switch opening {
        case let .send(text, images):
            live = LiveState(userText: text, imageCount: images.count)
        case .resume:
            resolving = true
        case .attach:
            break
        }
        guardedTurnId = nil
        background.begin()
        following = Following(token: token, sessionId: sid)
        // 显式标 Task<Void, Never>：闭包末尾是可选链调用，不标会推断成 Task<()?, Never>
        let task = Task<Void, Never> { [weak self] in
            await self?.runFollow(token: token, sessionId: sid, opening: opening)
        }
        if following?.token == token {
            following?.task = task
        }
    }

    private func isFollowing(_ token: UUID) -> Bool {
        following?.token == token
    }

    private func runFollow(token: UUID, sessionId sid: String, opening: Opening) async {
        var turn: LiveTurn? = nil
        do {
            switch opening {
            case let .send(text, images):
                turn = try await engine.startTurn(sessionId: sid, text: text, images: images.map { $0.attachment })
            case .resume:
                turn = try await engine.resolveInterrupted(sessionId: sid, action: .resume)
            case let .attach(turnId):
                turn = try await engine.attachTurn(turnId: turnId)
            }
        } catch {
            if case .resume = opening {
                resolving = false
                await bus.refreshPending()
            }
            guard isFollowing(token) else { return }
            openFailed(error, opening: opening)
            endFollow(token)
            await afterTurn(sid)
            return
        }
        if case .resume = opening {
            resolving = false
            await bus.refreshPending()
        }
        // 被换下来了（切会话、页面消失）：回合照常跑，这里什么都不做
        guard isFollowing(token) else { return }
        guard let t = turn else {
            // 续跑时待处理项已经被别处处理掉了：没有回合可跟，重读一遍
            endFollow(token)
            await afterTurn(sid)
            return
        }
        let turnId = t.control.turnId
        following?.turnId = turnId
        lastFollowedTurnId = turnId
        control = t.control
        if live == nil {
            live = LiveState(userText: "")
        }
        for await u in t.updates {
            guard isFollowing(token) else { return }
            apply(u)
        }
        // 流结束了：带了 finished 是回合结束；没带是这个回合被别处接走了。两种都不再跟，重读帧
        guard isFollowing(token) else { return }
        endFollow(token)
        await afterTurn(sid)
    }

    /// 回合没拿到手。
    private func openFailed(_ err: Error, opening: Opening) {
        switch opening {
        case let .send(text, images):
            error = describeError(err)
            // 没开起来：原文和图还回去（用户已经又打了字、又选了图就不覆盖），不自动重发
            if input.isEmpty { input = text }
            if attachments.isEmpty { attachments = images }
            if let e = err as? EngineError, e.isModelNoVision {
                visionGateShown = true
                Task { await self.refreshHarness() }
            }
        case .resume:
            error = describeError(err)
        case .attach:
            // 回合刚好结束（NOT_FOUND）不算错：后面会重读帧
            if let e = err as? EngineError, e.code == EngineErrorCode.notFound { return }
            if err is CancellationError { return }
            error = describeError(err)
        }
    }

    /// 这一次跟随正常结束（回合结束、接不上、开不起来）：还后台时间、清掉提问和审批。
    /// 进行中的显示留到重读完帧再收（afterTurn），免得回复闪一下没了。
    private func endFollow(_ token: UUID) {
        guard isFollowing(token) else { return }
        following = nil
        control = nil
        ask = nil
        approval = nil
        guardedTurnId = nil
        background.end()
    }

    /// 停止跟随（切会话、页面消失）：不取消回合。回合还在跑的话，后台时间留到总线报它结束再还。
    private func stopFollowing() {
        guard let f = following else { return }
        following = nil
        f.task?.cancel()
        if let tid = f.turnId, bus.activeTurns.contains(where: { $0.turnId == tid }) {
            guardedTurnId = tid
        } else {
            guardedTurnId = nil
            background.end()
        }
        clearLive()
    }

    private func clearLive() {
        control = nil
        live = nil
        liveBlocks = []
        mdGeneration += 1
        mdTask?.cancel()
        mdTask = nil
        mdDirty = false
        ask = nil
        approval = nil
    }

    /// 回合结束（或接不上、开不起来）以后：重读帧，再收起进行中的显示；重取水位、会话列表（§1.10 刷新时机）。
    private func afterTurn(_ sid: String) async {
        if currentId == sid {
            await reloadFrames(sid, keepLoaded: true)
        }
        // 重读期间又开了新回合就别收它的显示
        if following == nil {
            clearLive()
        }
        guard currentId == sid else { return }
        await refreshHarness()
        await reloadSessions()
    }

    /// 接回（G05）：这个会话有回合在跑就接上。引擎先补发当前状态和挂起的提问 / 审批；
    /// 已经吐出的字补不回来，回合结束后重读帧。
    private func attachIfRunning(_ sid: String) async {
        guard visible, following == nil, currentId == sid else { return }
        let running = await engine.activeTurns()
        guard visible, following == nil, currentId == sid,
              let t = running.first(where: { $0.sessionId == sid }) else { return }
        follow(sessionId: sid, opening: .attach(turnId: t.turnId))
    }

    /// 总线：有回合结束了。
    private func onTurnEnded(_ e: TurnEndedEvent) {
        if let g = guardedTurnId, g == e.turnId {
            guardedTurnId = nil
            if following == nil { background.end() }
        }
        // 当前会话里一个没在跟的回合结束了（比如自主回合）：重读帧和水位
        guard visible, following == nil, e.sessionId == currentId, e.turnId != lastFollowedTurnId else { return }
        let sid = e.sessionId
        Task { await self.afterTurn(sid) }
    }

    /// 总线：有回合开始了。是当前会话的、又没在跟，就接上（比如自主回合）。
    private func onTurnStarted(_ t: RunningTurn) {
        guard visible, following == nil, t.sessionId == currentId else { return }
        let sid = t.sessionId
        Task { await self.attachIfRunning(sid) }
    }

    private func apply(_ u: TurnUpdate) {
        guard var l = live else { return }
        switch u {
        case let .phase(ph):
            l.phase = ph
        case let .text(s):
            l.text += s
        case let .reasoning(s):
            l.reasoning += s
        case let .tool(t):
            l.tools = mergeTool(l.tools, t)
        case let .ask(a):
            ask = a
        case let .approval(a):
            approval = a
        case .usage:
            // §1.10：回合进行中收到用量时可以取一次水位
            refreshVitalsSoon()
        case let .finished(end):
            if let m = endMessage(end) { error = m }
        }
        live = l
        if case .text = u {
            scheduleLiveMarkdown()
        }
    }

    /// 流式回复的 Markdown 在后台解析：同一时间只解析一份，中间到的字攒到下一份；
    /// 长回复每解析一份歇一会儿（节流）。主线程只换结果，不做解析。
    private func scheduleLiveMarkdown() {
        mdDirty = true
        guard mdTask == nil else { return }
        let generation = mdGeneration
        mdTask = Task { [weak self] in
            while true {
                guard let self = self, self.mdGeneration == generation, self.mdDirty, !Task.isCancelled,
                      let text = self.live?.text else { break }
                self.mdDirty = false
                let blocks = await Task.detached(priority: .userInitiated) { parseMarkdown(text) }.value
                guard self.mdGeneration == generation, !Task.isCancelled else { break }
                self.liveBlocks = blocks
                if text.utf8.count > 6000 {
                    try? await Task.sleep(nanoseconds: 120_000_000)
                }
            }
            if let self = self, self.mdGeneration == generation {
                self.mdTask = nil
            }
        }
    }

    private func endMessage(_ end: TurnEnd) -> String? {
        switch end {
        case .completed, .cancelled: return nil
        case let .failed(why): return "出错了：\(why)"
        case .interrupted: return "上一个回合被中断了（不会自动重发）"
        case .unconfirmed: return "上一次请求发出后结果不明（不会自动重发）"
        case .stepLimit: return "步数到了本轮上限"
        case .loopFused: return "检测到重复调用，已熔断"
        }
    }

    func stop() {
        if let c = control {
            c.cancel()
            return
        }
        // 回合还没拿到手（刚发出去）：按会话找正在跑的回合停掉
        guard let sid = currentId, live != nil else { return }
        Task {
            let running = await self.engine.activeTurns()
            for t in running where t.sessionId == sid {
                try? await self.engine.cancelTurn(turnId: t.turnId)
            }
        }
    }

    // —— 水位与换气（G07）——

    /// 回合进行中收到用量：取一次水位（同一时间只取一份）。
    private func refreshVitalsSoon() {
        guard vitalsTask == nil else { return }
        vitalsTask = Task { [weak self] in
            await self?.refreshVitals()
            self?.vitalsTask = nil
        }
    }

    private func refreshVitals() async {
        guard let sid = currentId else {
            vitals = nil
            return
        }
        let v = try? await engine.contextVitals(sessionId: sid)
        if currentId == sid { vitals = v }
    }

    /// 取一次水位和当前模型的能力。时机照 §1.10：切会话、回合结束、回到对话页（可能刚选过模型）、换气后；不轮询。
    func refreshHarness() async {
        await refreshVitals()
        guard let r = readiness else {
            profile = nil
            return
        }
        profile = try? await engine.modelProfile(provider: r.provider, model: r.model)
    }

    /// 换气（§1.11）。useModel = false 按规则整理（不联网、毫秒级）；true 用当前模型提炼检查点（最长约 25 秒）。
    /// 做完说一句结果，重读帧和水位。
    func compact(useModel: Bool) {
        guard let sid = currentId, !compacting, following == nil else { return }
        compacting = true
        error = nil
        Task {
            do {
                let r = try await self.engine.compactSession(sessionId: sid, useModel: useModel)
                self.showNotice(compactSummary(r, useModel: useModel))
                if self.currentId == sid {
                    await self.reloadFrames(sid, keepLoaded: true)
                    await self.refreshVitals()
                }
            } catch {
                self.error = describeError(error)
            }
            self.compacting = false
        }
    }

    /// 一句短提示，4 秒后收起。
    func showNotice(_ text: String) {
        notice = text
        noticeTask?.cancel()
        noticeTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            guard !Task.isCancelled else { return }
            self?.notice = nil
        }
    }

    // —— 贴图（G06）——

    /// 相册里选回来的图：读成 Data，后台转格式、做缩略图，再过 ImageLimits.check()（最多 6 张、单张 4MB、合计 12MB）。
    func addPhotos(_ picked: [PhotosPickerItem]) {
        guard !picked.isEmpty else { return }
        loadingImages = true
        Task {
            var prepared: [ChatAttachment] = []
            var failed = 0
            for item in picked {
                guard let data = try? await item.loadTransferable(type: Data.self) else {
                    failed += 1
                    continue
                }
                let one = await Task.detached(priority: .userInitiated) { ChatImagePrep.prepare(data) }.value
                if let a = one {
                    prepared.append(a)
                } else {
                    failed += 1
                }
            }
            self.loadingImages = false
            self.addAttachments(prepared, failed: failed)
        }
    }

    /// 一张一张加：超了上限的不加，说一句原因。
    private func addAttachments(_ list: [ChatAttachment], failed: Int) {
        var current = attachments
        var problem: String? = failed > 0 ? "有 \(failed) 张图读不出来，没有加上" : nil
        for img in list {
            do {
                try ImageLimits.check((current + [img]).map { $0.attachment })
                current.append(img)
            } catch {
                problem = describeError(error)
            }
        }
        attachments = current
        if let p = problem { self.error = p }
    }

    func removeAttachment(_ id: UUID) {
        attachments.removeAll { $0.id == id }
    }

    func answer(_ a: AskPrompt, _ reply: AskReply) {
        ask = nil
        do {
            try control?.answer(askId: a.id, reply: reply)
        } catch {
            self.error = describeError(error)
        }
    }

    func approve(_ a: ApprovalPrompt, _ allow: Bool) {
        approval = nil
        do {
            try control?.approve(requestId: a.id, allow: allow)
        } catch {
            self.error = describeError(error)
        }
    }
}
