import Combine
import XCTest
@testable import AgentSoul

/// 安卓 StageMoodTest 逐条移植：把一串回合快照翻译成导演调用，检查发出的 StageCue、state、modulation。
/// - 假时钟（纳秒），每次喂之前手动往前拨；
/// - 安卓喂的是 TurnUiState，这里喂中立的 StageTurnInput（对照：turnId、reasoning、text、tools 的 running = phase == STARTED、
///   pendingAsk?.askId → pendingAskId、pendingApproval?.requestId → pendingApprovalId、finished != null → finished、
///   outcome == COMPLETED → completed、error != null → hasError）；TurnState 不影响导演，喂的时候照原样保留顺序和次数；
/// - cues 用 sink 订阅：send 时在同一线程里同步收到，断言不用等。
final class StageMoodTests: XCTestCase {

    /// 假时钟。
    private final class FakeClock {
        var nanos: Int64 = 0
    }

    /// 安卓 TurnOutcome。
    private enum Outcome {
        case completed
        case cancelled
        case failed
        case interrupted
        case unconfirmed
        case stepLimit
        case loopFused
    }

    /// 指令的形状（安卓 Triple(state, action, motion)）。
    private struct Shape: Equatable {
        let state: AffectiveState
        let action: StageAction
        let motion: String?

        init(_ state: AffectiveState, _ action: StageAction, _ motion: String?) {
            self.state = state
            self.action = action
            self.motion = motion
        }
    }

    private let clk = FakeClock()
    private var got: [StageCue] = []
    private var collector: AnyCancellable?

    override func setUp() {
        super.setUp()
        clk.nanos = 5_000_000_000
        let c = clk
        StageMood.resetForTest(clock: { c.nanos })
        got.removeAll()
        collector = StageMood.cues.sink { [weak self] cue in self?.got.append(cue) }
    }

    override func tearDown() {
        collector?.cancel()
        collector = nil
        StageMood.resetForTest()
        super.tearDown()
    }

    private func resetMood() {
        let c = clk
        StageMood.resetForTest(clock: { c.nanos })
    }

    private func advance(_ sec: Double) {
        clk.nanos += Int64(sec * 1e9)
    }

    /// 隔 sec 秒喂一次。
    private func feedAfter(_ sec: Double, _ s: StageTurnInput?) {
        advance(sec)
        StageMood.feed(s)
    }

    private func shape() -> [Shape] {
        got.map { Shape($0.state, $0.action, $0.motion) }
    }

    private func tool(_ id: String, _ name: String, running: Bool = true) -> StageToolInput {
        StageToolInput(callId: id, name: name, running: running)
    }

    /// 安卓 s.copy(finished = done(outcome, error))。
    private func done(_ s: StageTurnInput, _ outcome: Outcome, error: Bool = false) -> StageTurnInput {
        var r = s
        r.finished = true
        r.completed = outcome == .completed
        r.hasError = error
        return r
    }

    func testFullTurn_cuesInOrder_stateFollows() {
        StageMood.feed(StageTurnInput()) // TurnSession 刚建：还没有 turnId，不算新回合
        var s = StageTurnInput(turnId: "t1") // Queued
        feedAfter(0.1, s)
        XCTAssertTrue(got.isEmpty)
        XCTAssertEqual(AffectiveState.idle, StageMood.state.value)

        // 思考
        s.reasoning = "先理一理用户想要什么" // Streaming(1)
        feedAfter(1.0, s)
        XCTAssertEqual(AffectiveState.reasoning, StageMood.state.value)
        assertModulation(AffectiveModulation(gazeX: 0.16, gazeY: 0.30), StageMood.modulation())

        // 思考继续变长，同时调工具（一次喂进来）
        s.reasoning += "，得先读一下文件"
        s.tools = [tool("c1", "read_file")] // RunningTool(1, read_file)
        feedAfter(1.0, s)
        XCTAssertEqual(AffectiveState.toolWorking, StageMood.state.value)

        // 工具跑完：不是新工具，也没变成运行中，不发
        s.tools = [tool("c1", "read_file", running: false)] // Requesting(2)
        feedAfter(1.0, s)

        // 正文
        s.text = "读完了，结论如下：" // Streaming(2)
        feedAfter(1.0, s)
        XCTAssertEqual(AffectiveState.speaking, StageMood.state.value)
        XCTAssertEqual(0.62, StageMood.modulation().nod, accuracy: stageExactTol)
        s.text += "一切正常，可以继续。"
        feedAfter(1.0, s)

        // 收尾、结束（离 think_chin 已过 5 秒，动作冷却 4.5 秒已过 → 演 wave_hello）
        feedAfter(0.5, s) // Finishing
        s = done(s, .completed)
        feedAfter(0.5, s)

        XCTAssertEqual(
            [
                Shape(.reasoning, .think, "think_chin"),
                Shape(.toolWorking, .focus, nil),
                Shape(.speaking, .idle, nil),
                Shape(.success, .happy, "wave_hello"),
                Shape(.success, .happy, nil), // 回复轻语：不换姿态、不演动作
            ],
            shape()
        )
        XCTAssertEqual([1, 2, 3, 4, 5], got.map { $0.seq })
        XCTAssertEqual([nil, nil, nil, nil, "读完了，结论如下：一切正常，可以继续。"], got.map { $0.whisper })
        XCTAssertEqual(AffectiveState.success, StageMood.state.value)

        // 欣喜 4.2 秒后回落待机（舞台每帧 tick）
        advance(4.3)
        StageMood.tick()
        XCTAssertEqual(AffectiveState.idle, StageMood.state.value)
        assertModulation(.zero, StageMood.modulation())
        XCTAssertEqual(5, got.count)
    }

    func testSameStateFedAgain_noRepeatedCues() {
        let s = StageTurnInput(turnId: "t1", reasoning: "想一想", tools: [tool("c1", "read_file")]) // RunningTool(1, read_file)
        for _ in 0..<3 { feedAfter(0.2, s) }
        XCTAssertEqual(
            [
                Shape(.reasoning, .think, "think_chin"),
                Shape(.toolWorking, .focus, nil),
            ],
            shape()
        )

        var fin = s
        fin.text = "好了"
        fin = done(fin, .completed)
        for _ in 0..<3 { feedAfter(0.2, fin) }
        // 正文 → 诉说；结束 → 欣喜（离上一个动作不到 4.5 秒：只换姿态、不演动作）；再一条回复轻语。重复喂不再发
        XCTAssertEqual(5, got.count)
        XCTAssertEqual(Shape(.success, .happy, nil), shape()[3])
        XCTAssertNil(got[3].whisper)
        XCTAssertEqual("好了", got[4].whisper)

        // 演完的回合，哪怕 feed(nil) 之后又被喂进来，也不重演
        StageMood.feed(nil)
        feedAfter(0.2, fin)
        XCTAssertEqual(5, got.count)
    }

    func testFeedNull_quietlyBackToIdle_neverSuccess() {
        let s = StageTurnInput(turnId: "t1", text: "我正在回答这个问题") // Streaming(1)
        feedAfter(0.1, s)
        XCTAssertEqual(AffectiveState.speaking, StageMood.state.value)

        feedAfter(10.0, nil)
        XCTAssertEqual(Shape(.idle, .idle, nil), shape().last)
        XCTAssertNil(got.last?.whisper)
        XCTAssertEqual(AffectiveState.idle, StageMood.state.value)
        // 没在跟了，再喂 nil 什么都不发
        let n = got.count
        feedAfter(0.1, nil)
        XCTAssertEqual(n, got.count)

        // 等批准时被切走：警觉一并解除（以后收不到「已解决」）
        let w = StageTurnInput(turnId: "t2", pendingApprovalId: "r1") // WaitingApproval(r1)
        feedAfter(1.0, w)
        XCTAssertEqual(AffectiveState.needsApproval, StageMood.state.value)
        feedAfter(1.0, nil)
        XCTAssertEqual(AffectiveState.idle, StageMood.state.value)
        XCTAssertEqual(Shape(.idle, .idle, nil), shape().last)

        XCTAssertTrue(got.allSatisfy { $0.state != .success })
    }

    func testZen_noCues_zeroModulation() {
        StageMood.setZen(true)
        XCTAssertEqual([Shape(.idle, .idle, "free_idle")], shape())
        got.removeAll()

        var s = StageTurnInput(turnId: "t1", reasoning: "深度分析系统设计...") // Streaming(1)
        feedAfter(0.5, s)
        assertModulation(.zero, StageMood.modulation())
        s.tools = [tool("c1", "run_command"), tool("c2", "ask_user")]
        s.pendingAskId = "a1" // WaitingUser(a1)
        feedAfter(0.5, s)
        s.pendingAskId = nil
        s.text = "谢谢你，太棒了！" // Streaming(2)
        feedAfter(0.5, s)
        assertModulation(.zero, StageMood.modulation())
        StageMood.setTtsSpeaking(true)
        assertModulation(.zero, StageMood.modulation())
        s = done(s, .completed)
        feedAfter(0.5, s)
        StageMood.setTtsSpeaking(false)

        XCTAssertTrue(got.isEmpty)
        XCTAssertEqual(AffectiveState.idle, StageMood.state.value)
        assertModulation(.zero, StageMood.modulation())

        // 退出静谧后恢复
        StageMood.setZen(false)
        feedAfter(6.0, StageTurnInput(turnId: "t2", reasoning: "重新开始深度推演"))
        XCTAssertEqual([Shape(.reasoning, .think, "think_chin")], shape())
    }

    func testLongReply_affectionOnce_onlyFromLatestSentence() {
        var text = ""
        let base = StageTurnInput(turnId: "t1") // Streaming(1)
        func with(_ t: String) -> StageTurnInput {
            var r = base
            r.text = t
            return r
        }
        feedAfter(0.1, base)
        // 一长段技术说明，每 0.2 秒一小段，没有温情词
        for _ in 0..<30 {
            text += "这里继续输出很长的技术细节说明与模块分析。"
            feedAfter(0.2, with(text))
        }
        XCTAssertTrue(got.allSatisfy { $0.state != .affection })
        // 最新一句带温情词 → 触发一次
        text += "谢谢你一直以来的信任！"
        feedAfter(0.2, with(text))
        XCTAssertEqual(["heart_hands"], got.filter { $0.state == .affection }.map { $0.motion })
        // 之后再长、再夸，同一轮都不再触发（旧做法每 120 字扫全文会反复误触）
        for _ in 0..<30 {
            text += "谢谢你辛苦了，真棒。"
            feedAfter(0.2, with(text))
        }
        XCTAssertEqual(1, got.filter { $0.state == .affection }.count)
        feedAfter(0.2, done(with(text), .completed))

        // 第二轮落在 18 秒冷却里：开头就有温情词，不触发
        let b2 = StageTurnInput(turnId: "t2") // Streaming(1)
        func with2(_ t: String) -> StageTurnInput {
            var r = b2
            r.text = t
            return r
        }
        var t2 = "谢谢你的提问。"
        feedAfter(2.0, with2(t2))
        // 隔了 20 秒没有任何入口（没舞台在画）：分段推进到当前时刻，冷却照真实时间过完。
        // 后面的增量都不含温情词：已结束的旧句子里的「谢谢你」不会被再扫到（扫全文的话这里就会误触）
        t2 += "接下来是技术细节，"
        feedAfter(20.0, with2(t2))
        t2 += "模块之间的调用关系如下。"
        feedAfter(1.0, with2(t2))
        XCTAssertEqual(1, got.filter { $0.state == .affection }.count)
        // 最新一句出现温情词才触发，动作轮换到 wink_playful
        t2 += "很温暖的合作！"
        feedAfter(1.0, with2(t2))
        XCTAssertEqual(["heart_hands", "wink_playful"], got.filter { $0.state == .affection }.map { $0.motion })
    }

    func testFailedOrCancelledTurns_neverCelebrate() {
        let failures: [(Outcome, Bool)] = [
            (.cancelled, false),
            (.failed, true), // ErrorView("HTTP_402", "余额不足")
            (.interrupted, false),
            (.unconfirmed, true), // ErrorView("UNCONFIRMED", "结果不明")
            (.stepLimit, false),
            (.loopFused, true), // ErrorView("LOOP_FUSED", "重复调用")
        ]
        for (i, fin) in failures.enumerated() {
            resetMood()
            got.removeAll()
            let s = StageTurnInput(turnId: "f\(i)", text: "正在处理") // Streaming(1)
            feedAfter(0.1, s)
            feedAfter(6.0, done(s, fin.0, error: fin.1))
            XCTAssertTrue(got.allSatisfy { $0.state != .success }, "\(fin.0) 不该庆祝")
            XCTAssertTrue(got.allSatisfy { $0.whisper == nil }, "\(fin.0) 不该发回复轻语")
            XCTAssertEqual(Shape(.idle, .idle, nil), shape().last)
            XCTAssertEqual(AffectiveState.idle, StageMood.state.value)
        }

        // 对照：正常完成才庆祝，随后一条回复轻语
        resetMood()
        got.removeAll()
        let ok = StageTurnInput(turnId: "ok", text: "正在处理") // Streaming(1)
        feedAfter(0.1, ok)
        feedAfter(6.0, done(ok, .completed))
        let sh = shape()
        XCTAssertGreaterThanOrEqual(sh.count, 2)
        if sh.count >= 2 { XCTAssertEqual(Shape(.success, .happy, "wave_hello"), sh[sh.count - 2]) }
        XCTAssertEqual("正在处理", got.last?.whisper)
    }

    func testAskUserAndApproval_alertThenResolve() throws {
        var s = StageTurnInput(turnId: "t1", text: "我需要问你一件事。") // Streaming(1)
        feedAfter(0.1, s)

        // ask_user 工具和待回答同一次到：只提醒一次（工具名直接当待拍板，6 秒内同态不重复）
        s.tools = [tool("q1", "ask_user")]
        s.pendingAskId = "a1" // WaitingUser(a1)
        feedAfter(1.0, s)
        let alert = try XCTUnwrap(got.last)
        XCTAssertEqual(AffectiveState.needsApproval, alert.state)
        XCTAssertEqual(StageAction.alert, alert.action)
        XCTAssertEqual("point_explain", alert.motion)
        XCTAssertEqual("有待拍板的确认问题，请查看对话区", alert.whisper)
        assertModulation(AffectiveModulation(gazeX: 0, gazeY: 0.10), StageMood.modulation())
        feedAfter(1.0, s)
        XCTAssertEqual(2, got.count)

        // 回答了：待回答消失 → 解除
        s.pendingAskId = nil
        s.tools = [tool("q1", "ask_user", running: false)] // Requesting(2)
        feedAfter(1.0, s)
        XCTAssertEqual(Shape(.idle, .idle, nil), shape().last)
        XCTAssertEqual(AffectiveState.idle, StageMood.state.value)

        // 写文件要批准：先专注，再待拍板（离 point_explain 不到 4.5 秒，不演动作）；台词用导演默认的那句
        s.tools = s.tools + [tool("w1", "write_file")]
        s.pendingApprovalId = "r1" // WaitingApproval(r1)
        feedAfter(1.0, s)
        XCTAssertEqual(
            [
                Shape(.toolWorking, .focus, nil),
                Shape(.needsApproval, .alert, nil),
            ],
            Array(shape().suffix(2))
        )
        XCTAssertEqual("有待拍板的事项，等待你的确认。", got.last?.whisper)

        // 批准了 → 解除
        s.pendingApprovalId = nil // RunningTool(2, write_file)
        feedAfter(1.0, s)
        XCTAssertEqual(AffectiveState.idle, StageMood.state.value)
        XCTAssertEqual(Shape(.idle, .idle, nil), shape().last)
    }

    func testStaleNeedsApproval_clearedWhenTurnEnds() {
        // ask_user 工具名触发了待拍板，但没走到弹窗（没有 pendingAsk）回合就结束了：手机上回合结束后不可能还有待拍板，一并解除
        let s = StageTurnInput(turnId: "t1", tools: [tool("q1", "ask_user")]) // RunningTool(1, ask_user)
        feedAfter(0.1, s)
        XCTAssertEqual(AffectiveState.needsApproval, StageMood.state.value)
        var end = s
        end.tools = [tool("q1", "ask_user", running: false)] // FAILED
        feedAfter(1.0, done(end, .completed))
        XCTAssertEqual(AffectiveState.idle, StageMood.state.value)
        XCTAssertEqual(Shape(.idle, .idle, nil), shape().last)
        XCTAssertTrue(got.allSatisfy { $0.state != .success }) // 电脑端：等拍板时结束不庆祝
    }

    func testTtsSpeaking_nodsWhileSpeaking_thenSettles() {
        XCTAssertFalse(StageMood.ttsSpeaking.value)
        StageMood.setTtsSpeaking(true)
        XCTAssertTrue(StageMood.ttsSpeaking.value)
        XCTAssertEqual(AffectiveState.speaking, StageMood.state.value)
        XCTAssertEqual(0.62, StageMood.modulation().nod, accuracy: stageExactTol)
        XCTAssertTrue(got.isEmpty) // 电脑端朗读只换状态，不发指令
        advance(3.0)
        StageMood.tick()
        XCTAssertEqual(AffectiveState.speaking, StageMood.state.value) // 念着就一直点头
        StageMood.setTtsSpeaking(false)
        XCTAssertFalse(StageMood.ttsSpeaking.value)
        advance(1.5)
        StageMood.tick()
        XCTAssertEqual(AffectiveState.idle, StageMood.state.value)
    }

    func testTtsSpeakingFlow_followsSetTtsSpeaking_evenInZen() {
        // 舞台照 main.rs:8218 / 8252：朗读时不冒轻语；静谧不影响「是否在念」的事实
        StageMood.setZen(true)
        StageMood.setTtsSpeaking(true)
        XCTAssertTrue(StageMood.ttsSpeaking.value)
        StageMood.setTtsSpeaking(true)
        XCTAssertTrue(StageMood.ttsSpeaking.value)
        StageMood.setTtsSpeaking(false)
        XCTAssertFalse(StageMood.ttsSpeaking.value)
        StageMood.setZen(false)
        StageMood.setTtsSpeaking(true)
        XCTAssertTrue(StageMood.ttsSpeaking.value)
        resetMood()
        XCTAssertFalse(StageMood.ttsSpeaking.value)
    }

    func testReplyWhisper_onSuccess_cleanedLikeDesktop() throws {
        // 清洗照 mod.rs:225-252：只去 ` * # > [ ] 六个符号、空白折成一个空格；链接地址、代码内容原样留着
        let md = "**你好**，这是 `代码` 和 [链接](http://x)。\n\n> 引用\n# 标题"
        let s = StageTurnInput(turnId: "t1", text: md) // Streaming(1)
        feedAfter(0.1, s)
        feedAfter(1.0, done(s, .completed)) // Finishing + 结束
        let w = got.filter { $0.whisper != nil }
        XCTAssertEqual(1, w.count)
        let cue = try XCTUnwrap(w.first)
        XCTAssertEqual("你好，这是 代码 和 链接(http://x)。 引用 标题", cue.whisper)
        XCTAssertEqual(cue, got.last) // 紧跟在欣喜指令后面
        let sh = shape()
        XCTAssertGreaterThanOrEqual(sh.count, 2)
        if sh.count >= 2 { XCTAssertEqual(Shape(.success, .happy, "wave_hello"), sh[sh.count - 2]) }
        XCTAssertEqual(AffectiveState.success, cue.state)
        XCTAssertEqual(StageAction.happy, cue.action) // 沿用上一条的姿态
        XCTAssertNil(cue.motion)
        XCTAssertEqual(5200, StageMood.replyWhisperMs)
    }

    func testReplyWhisper_truncatesWithTwoPassesLikeDesktop() throws {
        // 第一道 240 字（latest_assistant_reply_text），第二道 96 字（sync_reply_emotion_and_whisper），超了加 "..."
        func rep(_ s: String, _ n: Int) -> String { String(repeating: s, count: n) }
        XCTAssertEqual(rep("啊", 96), replyWhisperOf(text: rep("啊", 96), segmentStarts: []))
        XCTAssertEqual(rep("啊", 96) + "...", replyWhisperOf(text: rep("啊", 97), segmentStarts: []))
        XCTAssertEqual(rep("啊", 96) + "...", replyWhisperOf(text: rep("啊", 300), segmentStarts: []))
        // 原文 110 字里 20 个是 *：清洗后 90 字，两道都不加 "..."（只按原文长度判断一道的话会加）
        XCTAssertEqual(rep("好", 90), replyWhisperOf(text: rep("**", 10) + rep("好", 90), segmentStarts: []))
        // 按码点数字：emoji 算一个
        XCTAssertEqual(rep("😀", 96) + "...", replyWhisperOf(text: rep("😀", 100), segmentStarts: []))
        // 开头的空白不留，中间连续空白（含 \t、全角空格）只留一个
        XCTAssertEqual("a b", cleanReplyForSpeechOrWhisper(raw: "  \n a \t\u{3000} b  ", maxChars: 96))
        // 只有符号和空白：没有轻语
        XCTAssertNil(replyWhisperOf(text: "**  ``` \n", segmentStarts: []))

        // 走一遍 StageMood：长回复截成 96 字 + "..."
        let long = rep("这是一段很长的回复。", 30)
        let s = StageTurnInput(turnId: "t1", text: long) // Streaming(1)
        feedAfter(0.1, s)
        feedAfter(1.0, done(s, .completed))
        let whisper = try XCTUnwrap(got.last?.whisper)
        XCTAssertEqual(String(long.prefix(96)) + "...", whisper)
    }

    func testReplyWhisper_takesLastAssistantSegment() {
        // 电脑端每调一次工具就把助手消息切成新的一条，轻语取最后一条非空的（mod.rs:1135-1147、2437）
        var s = StageTurnInput(turnId: "t1", text: "我先看一下文件。") // Streaming(1)
        feedAfter(0.1, s)
        s.tools = [tool("c1", "read_file")] // RunningTool(1, read_file)
        feedAfter(1.0, s)
        s.tools = [tool("c1", "read_file", running: false)]
        s.text += "看完了：一切正常。" // Streaming(2)
        feedAfter(1.0, s)
        feedAfter(1.0, done(s, .completed))
        XCTAssertEqual("看完了：一切正常。", got.last?.whisper)

        // 最后一段是空的（调完工具就结束了）：往前取上一段
        resetMood()
        got.removeAll()
        var u = StageTurnInput(turnId: "t2", text: "结论写在笔记里了。") // Streaming(1)
        feedAfter(0.1, u)
        u.tools = [tool("w1", "write_file", running: false)]
        feedAfter(1.0, u)
        feedAfter(1.0, done(u, .completed))
        XCTAssertEqual("结论写在笔记里了。", got.last?.whisper)

        // 整轮没有正文：不发
        resetMood()
        got.removeAll()
        let e = StageTurnInput(turnId: "t3", tools: [tool("x1", "list_dir", running: false)]) // Streaming(1)
        feedAfter(0.1, e)
        feedAfter(1.0, done(e, .completed))
        XCTAssertTrue(got.allSatisfy { $0.whisper == nil })
    }

    func testReplyWhisper_notInZen_notOnErrorOrCancel() {
        // 静谧：不发
        StageMood.setZen(true)
        got.removeAll()
        let z = StageTurnInput(turnId: "z", text: "安静地回答") // Streaming(1)
        feedAfter(0.1, z)
        feedAfter(1.0, done(z, .completed))
        XCTAssertTrue(got.isEmpty)
        StageMood.setZen(false)

        // 出错、取消、步数上限：不发
        let bad: [(Outcome, Bool)] = [(.failed, true), (.cancelled, false), (.stepLimit, false)]
        for (i, fin) in bad.enumerated() {
            got.removeAll()
            let s = StageTurnInput(turnId: "f\(i)", text: "这段回复不会变成轻语") // Streaming(1)
            feedAfter(1.0, s)
            feedAfter(1.0, done(s, fin.0, error: fin.1))
            XCTAssertTrue(got.allSatisfy { $0.whisper == nil }, "\(fin.0)")
        }

        // 切走（feed(nil)）：不发
        got.removeAll()
        feedAfter(1.0, StageTurnInput(turnId: "d", text: "说到一半")) // Streaming(1)
        feedAfter(1.0, nil)
        XCTAssertTrue(got.allSatisfy { $0.whisper == nil })
    }

    func testLongGapWithoutEntries_catchesUpInSegments() {
        feedAfter(0.1, done(StageTurnInput(turnId: "t1", text: "好的"), .completed)) // Streaming(1) + 结束
        XCTAssertEqual(AffectiveState.success, StageMood.state.value)
        // 5 秒里没有任何入口：下一次入口先按 ≤ 0.25 秒一段推进到当前时刻（一次只推 0.25 秒的话欣喜还在）
        advance(5.0)
        assertModulation(.zero, StageMood.modulation())
        XCTAssertEqual(AffectiveState.idle, StageMood.state.value)
    }
}
