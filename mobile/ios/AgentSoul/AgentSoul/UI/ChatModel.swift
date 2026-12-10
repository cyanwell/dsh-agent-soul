import SwiftUI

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

/// 进行中的回合在界面上的样子。
struct LiveState: Equatable {
    var userText: String
    var phase: TurnPhase = .queued
    var text = ""
    var reasoning = ""
    var tools: [ToolRun] = []
}

/// 对话页：当前会话、历史帧、进行中的回合、提问和审批。
/// 红线（同安卓）：结果不明永不自动重发；一个会话同时只有一个回合，回合进行中再发是插话。
@MainActor
final class ChatModel: ObservableObject {
    let engine: EngineApi
    private let titles = SessionTitles.shared

    @Published var sessions: [SessionItem] = []
    @Published var currentId: String?
    @Published var items: [ChatItem] = []
    @Published var live: LiveState?
    @Published var error: String?
    @Published var readiness: Readiness?
    @Published var input = ""
    @Published var ask: AskPrompt?
    @Published var approval: ApprovalPrompt?

    private var control: TurnControl?
    private var started = false
    /// 回合进行中切到后台时争取把这一轮跑完。
    private let background = BackgroundTurnGuard()

    init(engine: EngineApi) {
        self.engine = engine
    }

    var currentTitle: String {
        guard let id = currentId, let s = sessions.first(where: { $0.id == id }) else { return "对话" }
        return titles.title(s)
    }

    /// 进页面：读模型状态和会话列表，打开最近的会话；一个都没有就新建一个。
    func start() async {
        await refreshReadiness()
        guard !started else { return }
        started = true
        await reloadSessions()
        if currentId == nil {
            if let first = sessions.first {
                await open(first.id)
            } else {
                await newSession()
            }
        }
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

    func open(_ id: String) async {
        guard live == nil else { return }
        if currentId != id {
            currentId = id
            items = []
            error = nil
        }
        await loadFrames()
    }

    func loadFrames() async {
        guard let id = currentId else { return }
        do {
            let batch = try await engine.frames(sessionId: id, beforeSeq: nil, limit: 200)
            items = groupFrames(batch.frames)
        } catch {
            self.error = describeError(error)
        }
    }

    func newSession() async {
        guard live == nil else { return }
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
                currentId = nil
                items = []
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

    /// 发送：没有回合在跑就开新回合；回合在跑就是插话。
    func send() {
        let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, let sid = currentId else { return }
        if live != nil {
            guard let c = control else { return }
            do {
                try c.steer(text)
                input = ""
            } catch {
                self.error = describeError(error)
            }
            return
        }
        input = ""
        error = nil
        live = LiveState(userText: text)
        background.begin()
        Task { await runTurn(sessionId: sid, text: text) }
    }

    private func runTurn(sessionId: String, text: String) async {
        do {
            let turn = try await engine.startTurn(sessionId: sessionId, text: text)
            control = turn.control
            for await u in turn.updates {
                apply(u)
            }
        } catch {
            self.error = describeError(error)
            // 没开起来：原文还回输入框（不自动重发）
            if input.isEmpty { input = text }
        }
        background.end()
        control = nil
        live = nil
        ask = nil
        approval = nil
        await loadFrames()
        await reloadSessions()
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
            break
        case let .finished(end):
            error = endMessage(end)
        }
        live = l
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
        control?.cancel()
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
