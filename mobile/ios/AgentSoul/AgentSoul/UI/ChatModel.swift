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
    /// 被回溯跳过的帧号（FrameItem.rewoundAway，U-24）。
    @Published private(set) var rewoundSeqs: Set<UInt64> = []
    @Published var live: LiveState? = nil
    /// 流式回复解析好的 Markdown 块（后台解析，比 live.text 慢一拍；空的时候界面先按原文显示）。
    @Published private(set) var liveBlocks: [MdBlock] = []
    @Published var error: String? = nil
    /// 一句短提示（换气完成之类），几秒后自己收起。
    @Published var notice: String? = nil
    /// 刚做完的一次回溯（U-24）：对话页底部给「撤销」；发了新消息、换了会话、撤销过就清掉。
    @Published var rewound: RewindDone? = nil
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

    // —— FFI 17 ——

    /// 账本的显示名：线索卡把 `墨:12` 说成「<账本名> 第 12 行」。
    @Published private(set) var ledgerName = defaultLedgerName
    /// 主动想起的线索挂在哪条用户消息下面（键是 RecallHint.id，值是这一轮用户帧的 seq）。
    /// 线索本身在 EngineBus.recalls 里按会话留着；这里只记挂在哪，回合结束、重读历史后还挂在那一轮下面。只在内存里。
    @Published private(set) var recallAnchors: [String: UInt64] = [:]
    /// 正在跟的回合 id（还没拿到回合时是 nil）：线索卡没对上号前放在它的最上面。
    @Published private(set) var liveTurnId: String? = nil
    /// 上一轮步数到顶（A31）：发了新消息、换了会话、点了继续或「不用了」就清掉。
    @Published private(set) var stepLimit: ChatStepLimit? = nil
    /// 本轮步数上限（输入区的「步数」，记在本机）。
    @Published private(set) var stepCap: ChatStepCap = ChatStepCap.load()
    /// 这个会话单独用的模型（A32 / F05）；nil = 跟随全局。
    @Published private(set) var sessionModel: ModelChoice? = nil
    /// 检索点进来、跳到某一帧后，那一条淡淡地标一下（ChatItem.id）。
    @Published private(set) var flashItemId: String? = nil

    /// 回合从哪来。
    private enum Opening {
        case send(text: String, images: [ChatAttachment], maxSteps: UInt32?)
        case resume
        /// 步数到顶后「继续执行」（continueTurn）。hit 是点之前的横幅，开不起来时放回去好再点一次。
        case proceed(maxSteps: UInt32?, hit: ChatStepLimit)
        case attach(turnId: String)
    }

    /// 检索跳转最多往前翻几页（同安卓 JUMP_PAGES）。
    private static let jumpPages = 5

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
    private var flashTask: Task<Void, Never>? = nil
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
        // 主动想起（FFI 17）：不管是不是当前会话都记下挂在哪一轮，切过去时线索卡就在那一轮下面
        bus.memoryRecall
            .sink { [weak self] h in
                guard let self = self else { return }
                Task { @MainActor in self.noteRecall(h) }
            }
            .store(in: &subscriptions)
    }

    var currentTitle: String {
        guard let id = currentId, let s = sessions.first(where: { $0.id == id }) else { return "对话" }
        return titles.title(s)
    }

    /// 能不能发消息：全局模型配好了，或者这个会话单独选了模型（选的供应商后来没了 key 时，发出去由引擎报错，界面说人话）。
    var canChat: Bool {
        (readiness?.ready ?? false) || sessionModel != nil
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
            let s = try await engine.status()
            readiness = s.llm
            ledgerName = s.ledgerName.isEmpty ? defaultLedgerName : s.ledgerName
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
            // 到顶横幅、会话模型、跳转标记都跟着会话走：换了会话就清掉（会话模型随后由 refreshHarness 重读）
            stepLimit = nil
            rewound = nil
            sessionModel = nil
            flashItemId = nil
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
    /// 刷新只补末尾新落的帧，不往前多拿：以已加载的最早一帧为界（原来每刷一次多拿 20 帧，页面反复出现几次，
    /// 更早的历史就不知不觉全加载了，「加载更早」也跟着没了）。
    private func reloadFrames(_ sid: String, keepLoaded: Bool) async {
        guard currentId == sid else { return }
        let oldest = keepLoaded ? frames.first?.seq : nil
        let want = keepLoaded ? min(Self.maxFrames, max(Int(Self.pageSize), frames.count + 20)) : Int(Self.pageSize)
        do {
            let batch = try await engine.frames(sessionId: sid, beforeSeq: nil, limit: UInt32(want))
            guard currentId == sid else { return }
            if let o = oldest {
                let kept = batch.frames.filter { $0.seq >= o }
                setFrames(kept, hasMore: batch.hasMore || kept.count < batch.frames.count)
            } else {
                setFrames(batch.frames, hasMore: batch.hasMore)
            }
        } catch {
            if currentId == sid { self.error = describeError(error) }
        }
    }

    private func setFrames(_ list: [FrameItem], hasMore more: Bool) {
        frames = list
        frameCount = list.count
        hasMore = more
        // 历史帧的思考（FFI 17 FrameView.reasoning）：同一轮各步的思考攒到这一轮显示出来的回复上，默认折叠
        items = chatAttachReasoning(groupFrames(list), frames: list)
        // 被回溯跳过的帧（U-24）：界面整项画灰；工具组按组里第一帧算
        rewoundSeqs = Set(list.filter { $0.rewoundAway }.map { $0.seq })
        if let sid = currentId { fillRecallAnchors(sid, list) }
    }

    /// 加载更早（G04）：往前翻一页，加载后让列表滚回原来最上面那条，位置不跳。
    func loadEarlier() async {
        guard let sid = currentId, hasMore, !loadingEarlier, frames.count < Self.maxFrames, !frames.isEmpty else { return }
        let anchorSeq = items.first?.startSeq
        loadingEarlier = true
        defer { loadingEarlier = false }
        do {
            try await fetchEarlierPage(sid)
            guard currentId == sid else { return }
            if let seq = anchorSeq, let target = chatItemId(covering: seq, in: items) {
                requestScroll(to: target)
            }
        } catch {
            self.error = describeError(error)
        }
    }

    /// 往前翻一页，并进已有的帧。
    private func fetchEarlierPage(_ sid: String) async throws {
        guard let oldest = frames.first else { return }
        let batch = try await engine.frames(sessionId: sid, beforeSeq: oldest.seq, limit: Self.pageSize)
        guard currentId == sid else { return }
        let known = Set(frames.map { $0.seq })
        let older = batch.frames.filter { !known.contains($0.seq) }
        setFrames(older + frames, hasMore: batch.hasMore)
    }

    private func requestScroll(to target: String) {
        scrollSerial += 1
        scrollRequest = ChatScrollRequest(serial: scrollSerial, target: target)
    }

    /// 检索结果、门牌抽屉「到对话里看」点进来（F02）：打开那个会话，命中的帧不在已加载的页里就往前翻，最多 5 页。
    /// 翻到了让列表滚过去并标一下；翻不到就提示在更早的地方，列表滚到最上面「加载更早」那里。
    func openAt(_ sid: String, seq: UInt64?) async {
        if !sessions.contains(where: { $0.id == sid }) {
            await reloadSessions()
        }
        await open(sid)
        guard currentId == sid, let target = seq else { return }
        var pages = 0
        while pages < Self.jumpPages, currentId == sid, hasMore, frames.count < Self.maxFrames,
              let first = frames.first, first.seq > target {
            do {
                try await fetchEarlierPage(sid)
            } catch {
                self.error = describeError(error)
                break
            }
            pages += 1
        }
        guard currentId == sid else { return }
        if let first = frames.first, first.seq > target, hasMore {
            showNotice("第 \(target) 帧在更早的位置，往上点「加载更早的历史」能翻到")
            requestScroll(to: "earlier")
            return
        }
        // 那一帧本身不显示（比如工具组里的一帧）就落在盖住它的那一项上
        guard let id = chatItemId(covering: target, in: items) ?? items.first?.id else { return }
        requestScroll(to: id)
        flash(id)
    }

    /// 跳到的那一项淡淡地标一下，一会儿就消掉。
    private func flash(_ id: String) {
        flashItemId = id
        flashTask?.cancel()
        flashTask = Task<Void, Never> { [weak self] in
            try? await Task.sleep(nanoseconds: 1_800_000_000)
            guard !Task.isCancelled else { return }
            self?.flashItemId = nil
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
            // 会话删了，它的线索也不留（门牌已经打不开了）
            dropRecalls(of: s.id)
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
        // 发了新消息：到顶横幅、回溯的「撤销」条不再显示
        stepLimit = nil
        rewound = nil
        // 本轮步数上限（A31）：输入区选的；「跟随」不填，用换气设置里的 maxSteps
        follow(sessionId: sid, opening: .send(text: text, images: images, maxSteps: stepCap.steps))
    }

    // —— 步数（A31）——

    /// 输入区换了本轮步数上限：记在本机，之后每次发新消息都按它（插话不受影响）。
    func setStepCap(_ cap: ChatStepCap) {
        guard cap != stepCap else { return }
        stepCap = cap
        ChatStepCap.save(cap)
        showNotice(cap.pickedNotice)
    }

    /// 步数到顶后「继续执行」（FFI 17 continueTurn）：引擎自己在会话末尾落一条用户帧再开回合，这里不另加；
    /// 开起来后和别的回合走同一条显示路径。maxSteps 为 nil 是 +80 步，0 是不封顶。
    /// 先收起横幅再续跑：连点两下只有第一下有横幅可收，也就只续跑一次。
    func continueAfterLimit(maxSteps: UInt32?) {
        guard let sid = currentId, let hit = stepLimit, hit.sessionId == sid, following == nil, !compacting else { return }
        stepLimit = nil
        error = nil
        follow(sessionId: sid, opening: .proceed(maxSteps: maxSteps, hit: hit))
    }

    /// 到顶横幅点「不用了」。
    func dismissStepLimit() {
        stepLimit = nil
    }

    /// 记下（或补全步数）一次步数到顶。回合流的 finished 先到（不带步数），总线的 turnEnded 带步数。
    private func noteStepLimit(sessionId sid: String, turnId: String, steps: UInt32?) {
        guard sid == currentId else { return }
        if var cur = stepLimit, cur.turnId == turnId {
            if let s = steps, s > 0, s != cur.steps {
                cur.steps = s
                stepLimit = cur
            }
            return
        }
        stepLimit = ChatStepLimit(sessionId: sid, turnId: turnId, steps: steps ?? 0)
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
        case let .send(text, images, _):
            live = LiveState(userText: text, imageCount: images.count)
        case .resume:
            resolving = true
        case .proceed, .attach:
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
            case let .send(text, images, maxSteps):
                turn = try await engine.startTurn(
                    sessionId: sid, text: text, images: images.map { $0.attachment }, maxSteps: maxSteps
                )
            case .resume:
                turn = try await engine.resolveInterrupted(sessionId: sid, action: .resume)
            case let .proceed(maxSteps, _):
                turn = try await engine.continueTurn(sessionId: sid, maxSteps: maxSteps)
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
        liveTurnId = turnId
        control = t.control
        if live == nil {
            live = LiveState(userText: "")
        }
        if case .proceed = opening {
            // 引擎在会话末尾落了一条「请继续……」的用户帧：刷出来（进行中的显示里没有这一句，不会重复）
            await reloadFrames(sid, keepLoaded: true)
            guard isFollowing(token) else { return }
        }
        for await u in t.updates {
            guard isFollowing(token) else { return }
            apply(u, sessionId: sid, turnId: turnId)
        }
        // 流结束了：带了 finished 是回合结束；没带是这个回合被别处接走了。两种都不再跟，重读帧
        guard isFollowing(token) else { return }
        endFollow(token)
        await afterTurn(sid)
    }

    /// 回合没拿到手。
    private func openFailed(_ err: Error, opening: Opening) {
        switch opening {
        case let .send(text, images, _):
            error = turnErrorText(err)
            // 没开起来：原文和图还回去（用户已经又打了字、又选了图就不覆盖），不自动重发
            if input.isEmpty { input = text }
            if attachments.isEmpty { attachments = images }
            if let e = err as? EngineError, e.isModelNoVision {
                visionGateShown = true
                Task { await self.refreshHarness() }
            }
        case .resume:
            error = turnErrorText(err)
        case let .proceed(_, hit):
            error = turnErrorText(err)
            // 已经有回合在跑（TURN_ACTIVE）就不用再给横幅了；别的错误把横幅放回去，好再点一次
            let busy = (err as? EngineError)?.code == EngineErrorCode.turnActive
            if !busy && currentId == hit.sessionId {
                stepLimit = hit
            }
        case .attach:
            // 回合刚好结束（NOT_FOUND）不算错：后面会重读帧
            if let e = err as? EngineError, e.code == EngineErrorCode.notFound { return }
            if err is CancellationError { return }
            error = describeError(err)
        }
    }

    /// 开回合、续跑没成功时的一句话。会话单独选的供应商后来没了 key（FFI 17）：给改回跟随全局的路。
    private func turnErrorText(_ err: Error) -> String {
        if sessionModel != nil, let e = err as? EngineError,
           e.code == EngineErrorCode.providerUnconfigured || e.message.hasPrefix("还没配好模型") {
            return "这个会话单独选的供应商现在用不了（\(e.message)）。到「设置 → 模型与供应商」填 key，"
                + "或者点输入框下面的模型，改回「跟随全局」。"
        }
        return describeError(err)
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
        // 灵境：不再跟这个回合（已经喂过结束的就什么都不做；没开起来的按中止安静收尾）
        StageMood.feed(nil)
    }

    /// 停止跟随（切会话、页面消失）：不取消回合。回合还在跑的话，后台时间留到总线报它结束再还。
    private func stopFollowing() {
        guard let f = following else { return }
        following = nil
        f.task?.cancel()
        // 灵境：放掉回合（同安卓 ChatViewModel.detach 里的 StageMood.feed(null)）
        StageMood.feed(nil)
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
        // 和进行中的显示一起收：回合结束时帧重读完才收，线索卡从「进行中」挪到「那一轮下面」不闪
        liveTurnId = nil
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
            // 这一轮的线索要是还没对上号，现在补挂到这一轮的用户消息下面
            if currentId == sid { fillRecallAnchors(sid, frames) }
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
        // 步数到顶（A31）：步数只有总线的 turnEnded 里有。当前会话里别的结束状态把旧横幅清掉
        if e.sessionId == currentId {
            if e.outcome == .stepLimit && e.origin != .autonomy {
                noteStepLimit(sessionId: e.sessionId, turnId: e.turnId, steps: e.steps)
            } else if stepLimit != nil {
                stepLimit = nil
            }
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

    private func apply(_ u: TurnUpdate, sessionId sid: String, turnId: String) {
        guard var l = live else { return }
        // 灵境：这一下带来的回合结束结果（喂给情绪导演）
        var stageEnd: TurnEnd? = nil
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
            stageEnd = end
            // 回合结束后拉一次内核情绪（FFI 21 §1.21 B），给灵境当底色；拿不到（假引擎）就不动
            Task { [engine] in
                if let e = await engine.emotionState() {
                    StageMood.setEmotion(EmotionTint(valence: e.valence, arousal: e.arousal, dominant: e.dominant))
                }
            }
            if end == .stepLimit {
                // 步数到顶不当错误说：给「继续执行」横幅（步数随总线的 turnEnded 补上）
                noteStepLimit(sessionId: sid, turnId: turnId, steps: nil)
            } else if let m = endMessage(end) {
                error = m
            }
        }
        live = l
        // 灵境情绪喂入（Stage/Feed/StageFeed.swift，同安卓 ChatViewModel.follow 的 StageMood.feed(st)）：快照没变时导演那边没有差异，什么都不发
        StageMood.feed(stageTurnInputOf(turnId: turnId, live: l, askId: ask?.id, approvalId: approval?.id, end: stageEnd))
        if case .text = u {
            scheduleLiveMarkdown()
        }
    }

    /// 灵境：提问 / 审批答完了，再喂一次（待拍板解除）。回合已经结束过的，导演那边不会重演。
    private func refeedStage() {
        guard let tid = following?.turnId, let l = live else { return }
        StageMood.feed(stageTurnInputOf(turnId: tid, live: l, askId: ask?.id, approvalId: approval?.id, end: nil))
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
    /// 会话单独选了模型（FFI 17）时，看图门禁、思考挡位都按会话的算。
    func refreshHarness() async {
        await refreshVitals()
        var chosen: ModelChoice? = nil
        if let sid = currentId {
            // 读不到（会话刚删掉之类）当作跟随全局，不报错
            chosen = try? await engine.sessionModel(sessionId: sid)
            guard currentId == sid else { return }
            sessionModel = chosen
        }
        let provider = chosen?.provider ?? readiness?.provider ?? ""
        let modelName = chosen?.model ?? readiness?.model ?? ""
        guard !provider.isEmpty, !modelName.isEmpty else {
            profile = nil
            return
        }
        profile = try? await engine.modelProfile(provider: provider, model: modelName)
    }

    // —— 会话级模型（A32 / F05）——

    /// 设这个会话单独用的模型；choice 为 nil 表示恢复跟随全局。成功返回 nil 并刷新会话列表、水位和能力；
    /// 失败返回给人看的一句话（弹层里显示，不弹窗）。
    func setSessionModel(_ sid: String, _ choice: ModelChoice?, providerName: String?) async -> String? {
        do {
            try await engine.setSessionModel(sessionId: sid, choice: choice)
        } catch {
            if let e = error as? EngineError {
                if e.code == EngineErrorCode.providerUnconfigured {
                    let name = providerName ?? choice?.provider ?? "这个供应商"
                    return "「\(name)」还没有可用的 API Key，也不是免 key 的本机服务，这个会话用不了它。先到供应商页填 key，再回来选。"
                }
                if e.code == EngineErrorCode.turnActive {
                    return "这个会话有回合在跑，等这一轮结束再换模型。"
                }
            }
            return describeError(error)
        }
        await reloadSessions()
        if currentId == sid {
            sessionModel = choice
            await refreshHarness()
        }
        if let c = choice {
            showNotice("这个会话改用 \(providerName ?? c.provider) / \(c.model)\(ChatModelText.think(c.reasoningEffort))，下一轮起生效")
        } else {
            showNotice("这个会话改回跟随全局")
        }
        return nil
    }

    // —— 会话正文检索（F02）——

    /// 全文检索会话正文，最多 30 条（删掉的会话内核本来就搜不到）。失败给一行说明。
    func searchBody(_ query: String) async -> ChatBodySearch {
        do {
            let r = try await engine.searchSessions(query: query, limit: 30)
            return ChatBodySearch(hits: r.hits.filter { $0.sessionId != nil }, error: nil)
        } catch {
            return ChatBodySearch(hits: [], error: "正文检索没成功：" + describeError(error))
        }
    }

    // —— 主动想起（FFI 17）——

    /// 记下一条线索挂在哪一轮：去引擎里查这一轮的用户消息是哪一帧。想起只在用户回合第 1 步推，
    /// 这时这一轮的用户消息已经落盘，而且是会话里最后一条用户发的消息（插话有标记，不算）。
    private func noteRecall(_ h: RecallHint) {
        guard recallAnchors[h.id] == nil else { return }
        let sid = h.turnSessionId
        let turnId = h.turnId
        Task { [weak self] in
            guard let self = self else { return }
            // 查不到也不报错：先显示在进行中的回合里，回合结束重读历史时（setFrames）再挂到最后一条用户消息下面
            guard let batch = try? await self.engine.frames(sessionId: sid, beforeSeq: nil, limit: 50),
                  let seq = ChatRecall.lastUserSeq(batch.frames) else { return }
            for x in self.bus.recalls[sid] ?? [] where x.turnId == turnId && self.recallAnchors[x.id] == nil {
                self.recallAnchors[x.id] = seq
            }
        }
    }

    /// 推来时没查到用户帧的线索（很少见）：挂到这一页最后一条用户消息下面（同安卓 open 里的兜底）。
    /// 想起只在第 1 步推，那时这一轮的用户帧已经是最后一条用户消息。正在进行中显示的那一轮先不动（它还摆在进行中回合的最上面），
    /// 收起进行中的显示以后（afterTurn）再补。
    private func fillRecallAnchors(_ sid: String, _ list: [FrameItem]) {
        guard let hints = bus.recalls[sid], !hints.isEmpty, let last = ChatRecall.lastUserSeq(list) else { return }
        for h in hints where recallAnchors[h.id] == nil && h.turnId != liveTurnId {
            recallAnchors[h.id] = last
        }
    }

    private func dropRecalls(of sid: String) {
        for h in bus.recalls[sid] ?? [] {
            recallAnchors[h.id] = nil
        }
        bus.clearRecalls(sessionId: sid)
    }

    // —— 引擎重启（FFI 17 §1.17 H）——

    /// EngineBus.generation 变了：旧引擎上的回合、列表、正在跟的回合都作废，整页重载。
    /// 正在看的会话在新数据根里还在就留在它上面，否则回到第一个会话（一个都没有就新建）。
    func engineRestarted() async {
        stopFollowing()
        clearLive()
        // 线索只在内存里，指向旧数据根的门牌换根后不一定还对得上：一起清掉（总线那边也清了）
        recallAnchors = [:]
        stepLimit = nil
        sessionModel = nil
        profile = nil
        vitals = nil
        error = nil
        resolving = false
        compacting = false
        let keep = currentId
        await refreshReadiness()
        await reloadSessions()
        let target: String?
        if let k = keep, sessions.contains(where: { $0.id == k }) {
            target = k
        } else {
            target = sessions.first?.id
        }
        // 清掉当前会话，open() 就会整份重读（不保留旧引擎上翻过的历史）
        currentId = nil
        frames = []
        items = []
        hasMore = false
        frameCount = 0
        if let t = target {
            await open(t)
        } else {
            await newSession()
        }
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

    // —— 检查点时间旅行（U-24，§1.19 A）——

    /// 时间轴弹层回溯成功以后调：记下「撤销」要用的保护点，重读帧和水位。
    func didRewind(sessionId: String, title: String, outcome: RewindOutcome, hiddenFrames: UInt32) {
        guard currentId == sessionId else { return }
        rewound = RewindDone(sessionId: sessionId, title: title, safetyCheckpointId: outcome.safetyCheckpointId, hiddenFrames: hiddenFrames)
        showNotice("已回溯到「\(title)」，跳过 \(hiddenFrames) 帧")
        Task {
            await self.reloadFrames(sessionId, keepLoaded: true)
            await self.refreshVitals()
        }
    }

    /// 撤销刚才那次回溯：对它自动打的保护点再回溯一次（用户已经点了「撤销」，不再二次确认）。
    func undoRewind() {
        guard let done = rewound else { return }
        Task {
            do {
                let p = try await self.engine.rewindPreview(sessionId: done.sessionId, checkpointId: done.safetyCheckpointId)
                _ = try await self.engine.rewindToCheckpoint(sessionId: done.sessionId, checkpointId: p.checkpointId, confirmToken: p.confirmToken)
                self.rewound = nil
                self.showNotice("已撤销回溯，回到回溯前的对话")
                if self.currentId == done.sessionId {
                    await self.reloadFrames(done.sessionId, keepLoaded: true)
                    await self.refreshVitals()
                }
            } catch {
                self.showNotice("没能撤销：" + TimelineText.describe(error))
            }
        }
    }

    func dismissRewound() {
        rewound = nil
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
        refeedStage()
        do {
            try control?.answer(askId: a.id, reply: reply)
        } catch {
            self.error = describeError(error)
        }
    }

    func approve(_ a: ApprovalPrompt, _ allow: Bool) {
        approval = nil
        refeedStage()
        do {
            try control?.approve(requestId: a.id, allow: allow)
        } catch {
            self.error = describeError(error)
        }
    }
}

/// 会话正文检索的结果：命中（都带会话 id），或者失败时的一行说明。
struct ChatBodySearch: Equatable {
    var hits: [EchoSearchHit]
    var error: String?
}

/// 历史帧的思考（FFI 17 FrameView.reasoning，同安卓 groupFrames）：同一轮里各步的思考攒起来，
/// 挂到这一轮下一条显示出来的回复上，和进行中回合一样一轮一个思考块；中间只有思考、没有正文的步照旧不单独显示。
/// 用户开了新的一轮（插话不算）时，上一轮没挂出去的思考丢掉。
func chatAttachReasoning(_ items: [ChatItem], frames: [FrameItem]) -> [ChatItem] {
    var bySeq: [UInt64: String] = [:]
    var thinking = ""
    for f in frames {
        if f.kind == "user" && !f.steer { thinking = "" }
        guard f.kind == "assistant" else { continue }
        if let r = f.reasoning?.trimmingCharacters(in: .whitespacesAndNewlines), !r.isEmpty {
            thinking += (thinking.isEmpty ? "" : "\n\n") + r
        }
        if shownFrame(f) && !thinking.isEmpty {
            bySeq[f.seq] = thinking
            thinking = ""
        }
    }
    return items.map { item -> ChatItem in
        guard case let .single(f) = item, f.kind == "assistant" else { return item }
        var x = f
        x.reasoning = bySeq[f.seq]
        return x == f ? item : .single(x)
    }
}

/// 从别的页面跳到对话页的某个会话、某一帧（门牌抽屉的「到对话里看」不在对话页时用）。
/// 对话页收到后打开那个会话，往前翻到那一帧并滚过去。
@MainActor
final class ChatSessionJump: ObservableObject {
    static let shared = ChatSessionJump()

    struct Request: Equatable {
        let serial: Int
        let sessionId: String
        let seq: UInt64?
    }

    @Published private(set) var request: Request? = nil
    private var serial = 0

    private init() {}

    /// 切到对话页，打开这个会话并跳到 seq 那一帧（nil 就只打开会话）。
    func open(sessionId: String, seq: UInt64?, app: AppModel) {
        serial += 1
        request = Request(serial: serial, sessionId: sessionId, seq: seq)
        app.tab = .chat
    }

    /// 对话页接走了。
    func consume(_ r: Request) {
        if request == r { request = nil }
    }
}
