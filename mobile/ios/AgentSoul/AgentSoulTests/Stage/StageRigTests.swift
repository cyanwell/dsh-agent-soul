import XCTest
@testable import AgentSoul

/// 安卓 StageRigTest 逐条移植：口型、导演指令 → 演员输入、指令台词分流、点按分级（演员热点 → 旧热点）。
/// 不碰 StageMood 这个全局（只用它的数据类型和常量）。
///
/// 和安卓不一样：安卓点按分级那两条用真的 abyssal-biolume.microrig 清单和演员逻辑（MicroRigMotion，第二期）。
/// iOS 还没有 MicroRig，这里用 FakeAbyssalActor 顶替：热区就是清单里的 4 块（StageTaps.abyssalRig，清单 hit_regions 照抄），
/// interact 照安卓 MicroRigMotion.interact 的命中、计数、轮换轻语和摸头红晕计时写；期望值照抄。
final class StageRigTests: XCTestCase {

    private static let frame = 1.0 / 30.0

    // ———— 口型 ————

    private func run(_ lip: StageLipSync, _ seconds: Double, streaming: Bool, each: (Double) -> Void = { _ in }) {
        var t = 0.0
        while t < seconds - 1e-4 {
            each(lip.step(dt: StageRigTests.frame, streaming: streaming))
            t += StageRigTests.frame
        }
    }

    func testSilentMouthStaysShut() {
        let lip = StageLipSync()
        run(lip, 2, streaming: false) { XCTAssertEqual(0, $0, accuracy: stageExactTol) }
    }

    func testStreamingSpeechOpensAndClosesLikeSyllables() {
        let lip = StageLipSync()
        run(lip, 1, streaming: true)
        var lo = 1.0
        var hi = 0.0
        var sum = 0.0
        var n = 0
        run(lip, 4, streaming: true) {
            lo = min(lo, $0)
            hi = max(hi, $0)
            sum += $0
            n += 1
        }
        // 目标夹在 0.06..0.96（live2d.rs:908-909），能量用电脑端的兜底 0.62，所以张不满
        XCTAssertTrue(lo >= 0.05, "最小 \(lo)")
        XCTAssertTrue(hi <= 0.62, "最大 \(hi)")
        XCTAssertTrue(hi - lo > 0.15, "要看得出一开一合：\(lo)..\(hi)")
        let mean = sum / Double(n)
        XCTAssertTrue(mean >= 0.12 && mean <= 0.45, "平均开合 \(mean)")
        // 停下来嘴很快合上（live2d.rs:913-921，13.5/秒）
        run(lip, 0.6, streaming: false)
        XCTAssertTrue(lip.mouth < 0.02)
    }

    func testSpokenLineMovesTheMouthAtMostTwoPointSixSeconds() {
        let lip = StageLipSync()
        lip.talk(3.4) // 电脑端 speak(line, 3.4)：嘴只动 2.6 秒
        var at05 = 0.0
        var t = 0.0
        while t < 0.5 {
            at05 = lip.step(dt: StageRigTests.frame, streaming: false)
            t += StageRigTests.frame
        }
        XCTAssertTrue(at05 > 0.08, "说台词时张嘴：\(at05)")
        run(lip, 2.1 + 0.7, streaming: false)
        XCTAssertEqual(0, lip.mouth, accuracy: stageExactTol)
        // 很短的台词也至少动 1.2 秒
        let short = StageLipSync()
        short.talk(0.3)
        var atOne = 0.0
        t = 0
        while t < 1.0 {
            atOne = short.step(dt: StageRigTests.frame, streaming: false)
            t += StageRigTests.frame
        }
        XCTAssertTrue(atOne > 0.05)
        run(short, 1, streaming: false)
        XCTAssertEqual(0, short.mouth, accuracy: stageExactTol)
        short.talk(.nan)
        XCTAssertEqual(0, short.step(dt: StageRigTests.frame, streaming: false), accuracy: stageExactTol)
    }

    // ———— 指令 → 演员输入 ————

    private func cue(_ action: StageAction, _ motion: String?, _ whisper: String? = nil, state: AffectiveState = .idle) -> StageCue {
        StageCue(seq: 1, state: state, action: action, motion: motion, whisper: whisper)
    }

    func testCueMotionsGoToTheActor() {
        let d = StageRigDriver()
        XCTAssertEqual("think_chin", d.onCue(cue(.think, "think_chin", state: .reasoning)))
        XCTAssertEqual(StageAction.think, d.action)
        XCTAssertEqual("wave_hello", d.onCue(cue(.happy, " wave_hello ")))
        // 回正不交给演员（鲸歌没有姿态差分，演员会把它当成「眨一下 + 轻晃」）
        XCTAssertNil(d.onCue(cue(.idle, "free_idle")))
        XCTAssertEqual(StageAction.idle, d.action)
        // 待拍板：带了动作交动作，没带（导演动作冷却中）交 alert
        XCTAssertEqual("point_explain", d.onCue(cue(.alert, "point_explain", "有待拍板的事项", state: .needsApproval)))
        XCTAssertEqual("alert", d.onCue(cue(.alert, nil, "有待拍板的事项", state: .needsApproval)))
        // 只换姿态、不带动作：不演
        XCTAssertNil(d.onCue(cue(.focus, nil, state: .toolWorking)))
        XCTAssertEqual(StageAction.focus, d.action)
        // 回复轻语（motion 为空、姿态沿用）：不演
        XCTAssertNil(d.onCue(cue(.happy, nil, "这是最新的回复", state: .success)))
        XCTAssertEqual(StageAction.happy, d.action)
    }

    func testBackToIdleResetsThePose() {
        let d = StageRigDriver()
        _ = d.onCue(cue(.happy, "happy_cheer", state: .success))
        d.onState(.speaking)
        XCTAssertEqual(StageAction.happy, d.action)
        d.onState(.idle)
        XCTAssertEqual(StageAction.idle, d.action)
        let input = d.frame(dt: StageRigTests.frame, target: .zero, state: .idle, ttsSpeaking: false, fingerX: nil, fingerY: nil, scale: 1)
        XCTAssertEqual(StageAction.idle, input.action)
    }

    func testFingerWinsOverTheDirectorsGaze() {
        let look = AffectiveModulation(gazeX: 0.16, gazeY: 0.30, blush: 0.5)
        let d = StageRigDriver()
        let free = d.frame(dt: StageRigTests.frame, target: look, state: .reasoning, ttsSpeaking: false, fingerX: nil, fingerY: nil, scale: 1)
        // 没跟手：视线目标 0，偏置放在调制里（演员自己加上、再平滑）；调制按 approach 平滑
        let k = 1 - exp(-7.5 * StageRigTests.frame)
        XCTAssertEqual(0, free.gazeX, accuracy: stageExactTol)
        XCTAssertEqual(0.30 * k, free.modulation.gazeY, accuracy: 1e-5)
        XCTAssertEqual(0.5 * k, free.modulation.blush, accuracy: 1e-5)
        XCTAssertEqual(AffectiveState.reasoning, free.affectiveState)
        // 跟手：以手指为准，调制里的视线偏置清零，其余照旧
        let follow = d.frame(dt: StageRigTests.frame, target: look, state: .reasoning, ttsSpeaking: false, fingerX: 0.5, fingerY: -0.2, scale: 1)
        XCTAssertEqual(0.5, follow.gazeX, accuracy: stageExactTol)
        XCTAssertEqual(-0.2, follow.gazeY, accuracy: stageExactTol)
        XCTAssertEqual(0, follow.modulation.gazeX, accuracy: stageExactTol)
        XCTAssertEqual(0, follow.modulation.gazeY, accuracy: stageExactTol)
        XCTAssertTrue(follow.modulation.blush > free.modulation.blush)
    }

    func testSpeakingDrivesTheMouthAndOffSilencesIt() {
        let d = StageRigDriver()
        var last = d.frame(dt: StageRigTests.frame, target: .zero, state: .speaking, ttsSpeaking: false, fingerX: nil, fingerY: nil, scale: 1)
        for _ in 0..<30 {
            last = d.frame(dt: StageRigTests.frame, target: .zero, state: .speaking, ttsSpeaking: false, fingerX: nil, fingerY: nil, scale: 1)
        }
        XCTAssertTrue(last.speaking)
        XCTAssertTrue(last.speechEnergy > 0.05, "诉说时张嘴：\(last.speechEnergy)")
        // 朗读（state 不一定是诉说）也张嘴
        let tts = StageRigDriver()
        for _ in 0..<30 {
            last = tts.frame(dt: StageRigTests.frame, target: .zero, state: .idle, ttsSpeaking: true, fingerX: nil, fingerY: nil, scale: 0.35)
        }
        XCTAssertTrue(last.speaking && last.speechEnergy > 0.05)
        XCTAssertEqual(0.35, last.motionScale, accuracy: stageExactTol)
        // 不说了：嘴合上，不再算在说
        for _ in 0..<30 {
            last = d.frame(dt: StageRigTests.frame, target: .zero, state: .idle, ttsSpeaking: false, fingerX: nil, fingerY: nil, scale: 1)
        }
        XCTAssertFalse(last.speaking)
        XCTAssertEqual(0, last.speechEnergy, accuracy: stageExactTol)
        // 动效 Off：口型清零
        let off = d.frame(dt: StageRigTests.frame, target: .zero, state: .speaking, ttsSpeaking: true, fingerX: nil, fingerY: nil, scale: 0)
        XCTAssertEqual(0, off.speechEnergy, accuracy: stageExactTol)
        XCTAssertFalse(off.speaking)
        XCTAssertEqual(0, off.motionScale, accuracy: stageExactTol)
    }

    // ———— 指令台词分流 ————

    func testCueLinesFollowTheDesktopBubbleRules() throws {
        let theme = SoulThemeId.abyssal
        // 换姿态：说 7 态台词、按字数停、张嘴
        let line = try XCTUnwrap(StageLines.forCue(cue: cue(.happy, "wave_hello", state: .success), theme: theme, ttsSpeaking: false))
        XCTAssertEqual(StageLines.action(.happy, theme: theme), line.text)
        XCTAssertEqual(stageWhisperHoldMs(line.text), line.holdMs)
        XCTAssertTrue(line.voiced)
        // 回复轻语：停 5.2 秒、不张嘴
        let reply = try XCTUnwrap(StageLines.forCue(cue: cue(.happy, nil, " 这是最新的回复 ", state: .success), theme: theme, ttsSpeaking: false))
        XCTAssertEqual("这是最新的回复", reply.text)
        XCTAssertEqual(StageMood.replyWhisperMs, reply.holdMs)
        XCTAssertFalse(reply.voiced)
        // 待拍板（导演自己带的轻语）：停 4.4 秒；同一帧 set_action 已经说了台词，算张嘴
        for m in ["point_explain", nil] as [String?] {
            let ask = try XCTUnwrap(StageLines.forCue(cue: cue(.alert, m, "有待拍板的事项", state: .needsApproval), theme: theme, ttsSpeaking: false))
            XCTAssertEqual("有待拍板的事项", ask.text)
            XCTAssertEqual(4400, ask.holdMs)
            XCTAssertTrue(ask.voiced)
        }
        // 朗读时一句都不冒
        XCTAssertNil(StageLines.forCue(cue: cue(.happy, "wave_hello"), theme: theme, ttsSpeaking: true))
        XCTAssertNil(StageLines.forCue(cue: cue(.happy, nil, "回复"), theme: theme, ttsSpeaking: true))
        // 空白轻语当作没带
        let blank = try XCTUnwrap(StageLines.forCue(cue: cue(.think, nil, "   "), theme: theme, ttsSpeaking: false))
        XCTAssertEqual(StageLines.action(.think, theme: theme), blank.text)
    }

    // ———— 点按分级：演员热点 → 旧热点 ————

    /// 顶替安卓 MicroRigMotion 的鲸歌演员：只做点按相关的部分（命中、计数、轮换轻语、摸头红晕计时）。
    private final class FakeAbyssalActor {
        let hitRegions: [MicroHitRegion] = StageTaps.abyssalRig.map {
            MicroHitRegion(id: $0.id, label: $0.label, x0: $0.x0, y0: $0.y0, x1: $0.x1, y1: $0.y1, motionId: $0.motionId, whispers: $0.whispers)
        }
        private var hitCounters: [String: Int] = [:]
        private(set) var patBlushTimer = 0.0

        func interact(_ nx: Double, _ ny: Double) -> MicroHitOutcome? {
            if !nx.isFinite || !ny.isFinite { return nil }
            guard let region = hitRegions.first(where: { $0.contains(nx: nx, ny: ny) }) else { return nil }
            let prev = hitCounters[region.id] ?? 0
            let count = prev == Int.max ? prev : prev + 1
            hitCounters[region.id] = count
            let whisper: String? = region.whispers.isEmpty ? nil : region.whispers[(count - 1) % region.whispers.count]
            let rid = region.id.lowercased()
            if rid.contains("head_pat") || rid == "head" {
                patBlushTimer = 2.8
            } else if rid.contains("cheek") || rid.contains("face") {
                patBlushTimer = max(patBlushTimer, 2.0)
            }
            return MicroHitOutcome(regionId: region.id, label: region.label, motionId: region.motionId, whisper: whisper)
        }
    }

    func testActorRegionsComeFirstThenLegacyHotspots() throws {
        let rig = FakeAbyssalActor()
        let taps = StageTapState()
        let theme = SoulThemeId.abyssal
        // 头顶（演员 head_pat：0.30..0.62 × 0.01..0.14）：演员当场演了（摸头红晕计时），反应里只带轻语，按次数轮换
        let head = try XCTUnwrap(StageTaps.headCenter(regions: rig.hitRegions))
        let a = try XCTUnwrap(taps.tapWithActor(nx: head.x, ny: head.y, theme: theme, interact: rig.interact))
        XCTAssertEqual("head_pat", a.regionId)
        XCTAssertEqual(["呜哇，呆毛翘起来啦！深海信号满格！"], a.lines.map { $0.text })
        XCTAssertTrue(a.motions.isEmpty)
        XCTAssertTrue(rig.patBlushTimer > 2)
        let b = try XCTUnwrap(taps.tapWithActor(nx: head.x, ny: head.y, theme: theme, interact: rig.interact))
        XCTAssertEqual(["摸头充电完成，随时可以下潜巡航！"], b.lines.map { $0.text })
        XCTAssertEqual(2, taps.patCount)
        // 鲸尾（演员 whale_tail_tap）
        XCTAssertEqual("whale_tail_tap", try XCTUnwrap(taps.tapWithActor(nx: 0.75, ny: 0.8, theme: theme, interact: rig.interact)).regionId)
        // 演员没点中：退到旧热点——腿上是身体，左鬓是发饰；旧热点的动作交给舞台转给演员
        let body = try XCTUnwrap(taps.tapWithActor(nx: 0.5, ny: 0.85, theme: theme, interact: rig.interact))
        XCTAssertEqual("legacy_body", body.regionId)
        XCTAssertEqual(["body_sway"], body.motions)
        XCTAssertEqual(["鲸尾正在悠闲摇晃呢！"], body.lines.map { $0.text })
        let pin = try XCTUnwrap(taps.tapWithActor(nx: 0.15, ny: 0.3, theme: theme, interact: rig.interact))
        XCTAssertEqual("legacy_hairpin", pin.regionId)
        XCTAssertEqual(["鲸鳍耳饰共鸣——深海小蓝鲸与气泡环跃动传讯！"], pin.lines.map { $0.text })
        // 演员热点也计入摸头次数：旧热点摸头（0.74, 0.10 不在演员四块里）直接接摸头连击
        XCTAssertEqual("head_pat_combo", try XCTUnwrap(taps.tapWithActor(nx: 0.74, ny: 0.10, theme: theme, interact: rig.interact)).regionId)
        // 立绘四周、坏坐标：没反应
        XCTAssertNil(taps.tapWithActor(nx: 0.02, ny: 0.5, theme: theme, interact: rig.interact))
        XCTAssertNil(taps.tapWithActor(nx: .nan, ny: 0.5, theme: theme, interact: rig.interact))
    }

    func testActorHitWithoutWhisperSaysNothing() throws {
        let taps = StageTapState()
        let r = try XCTUnwrap(taps.tapWithActor(nx: 0.5, ny: 0.5, theme: .abyssal) { _, _ in
            MicroHitOutcome(regionId: "custom", label: "自定义", motionId: nil, whisper: nil)
        })
        XCTAssertTrue(r.lines.isEmpty)
        XCTAssertEqual(1, taps.patCount)
    }

    func testActorHeadCenterIsInsideItsHeadPat() throws {
        let rig = FakeAbyssalActor()
        let c = try XCTUnwrap(StageTaps.headCenter(regions: rig.hitRegions))
        let hp = try XCTUnwrap(rig.hitRegions.first { $0.id == "head_pat" })
        XCTAssertTrue(hp.contains(nx: c.x, ny: c.y))
        XCTAssertNil(StageTaps.headCenter(regions: []))
    }
}
