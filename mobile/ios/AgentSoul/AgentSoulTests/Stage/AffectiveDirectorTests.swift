import XCTest
@testable import AgentSoul

/// 安卓 AffectiveDirectorTest 逐条移植（那边是电脑端 affective.rs:589-762 的 4 个测试；最后两条是手机端补的）。断言值照抄。
final class AffectiveDirectorTests: XCTestCase {

    /// 按真实帧步长（50ms）连续推进 secs 秒，保留 advance 的 0.25 秒单帧夹紧。步数照安卓按 f32 算（同电脑端）。
    private func advanceSecs(_ dir: AffectiveDirector, _ secs: Double) {
        let steps = Int((Float(secs) / Float(0.05)).rounded(.up))
        for _ in 0..<steps { dir.advance(0.05) }
    }

    /// Rust take_directive().expect(msg)。
    private func take(_ dir: AffectiveDirector, _ msg: String) throws -> AffectiveDirective {
        try XCTUnwrap(dir.takeDirective(), msg)
    }

    func test01_allSixStatesTransitionsAndModulations() throws {
        let dir = AffectiveDirector()
        XCTAssertEqual(AffectiveState.idle, dir.currentState())
        assertModulation(.zero, dir.currentModulation())

        // 1. Reasoning（深度思考 → think_chin + 视线微上抬）
        dir.onTurnStart()
        dir.onReasoningDelta("让我先梳理一下全局架构和调用链")
        XCTAssertEqual(AffectiveState.reasoning, dir.currentState())
        let d1 = try take(dir, "reasoning should emit directive")
        XCTAssertEqual(AffectiveState.reasoning, d1.state)
        XCTAssertEqual(StageAction.think, d1.action)
        XCTAssertEqual("think_chin", d1.motionId)
        XCTAssertTrue(dir.currentModulation().gazeY > 0.2, "Reasoning 应上抬视线")

        // 持续收到思考增量绝不重复刷 think_chin
        advanceSecs(dir, 1.0)
        dir.onReasoningDelta("再核对一下边界条件...")
        XCTAssertNil(dir.takeDirective(), "同一轮持续思考不应重复触发动作")

        // 2. ToolWorking（执行工具 → 专注微倾 + 瞳孔微追视活跃区）
        advanceSecs(dir, 1.0)
        dir.onToolWorking("read_file")
        XCTAssertEqual(AffectiveState.toolWorking, dir.currentState())
        let d2 = try take(dir, "tool working should emit Focus")
        XCTAssertEqual(StageAction.focus, d2.action)
        XCTAssertNil(d2.motionId)
        let modTool = dir.currentModulation()
        XCTAssertTrue(abs(modTool.gazeX) > 0.1, "ToolWorking 应微追视活跃区")

        // 3. Speaking（流式正文 → 自然微点头）
        advanceSecs(dir, 1.0)
        dir.onSpeakingDelta("我已经核对完相关模块的实现细节，")
        XCTAssertEqual(AffectiveState.speaking, dir.currentState())
        let d3 = try take(dir, "speaking should emit Idle/nod")
        XCTAssertEqual(AffectiveState.speaking, d3.state)
        XCTAssertTrue(dir.currentModulation().nod > 0.5, "Speaking 应驱动自然微点头")

        // 5. Affection（最新增量短句含温情信号 → heart_hands/wink_playful/shy_fidget + 红晕）
        advanceSecs(dir, 5.0)
        dir.onSpeakingDelta("谢谢你一直以来的信任，我会陪着你稳稳推进！")
        XCTAssertEqual(AffectiveState.affection, dir.currentState())
        let d5 = try take(dir, "affection should emit directive")
        XCTAssertEqual(AffectiveState.affection, d5.state)
        XCTAssertEqual(StageAction.happy, d5.action)
        XCTAssertEqual("heart_hands", d5.motionId)
        XCTAssertTrue(dir.currentModulation().blush > 0.5, "Affection 应叠加红晕")

        // 4. Success（回合成功完成 → 轻柔 wave_hello / happy_cheer + 笑眼）
        advanceSecs(dir, 5.0)
        dir.onTurnSuccess(false)
        XCTAssertEqual(AffectiveState.success, dir.currentState())
        let d4 = try take(dir, "success should emit directive")
        XCTAssertEqual(AffectiveState.success, d4.state)
        XCTAssertEqual(StageAction.happy, d4.action)
        XCTAssertTrue(["wave_hello", "happy_cheer"].contains(d4.motionId ?? ""))
        XCTAssertTrue(dir.currentModulation().smile > 0.5, "Success 应叠加笑眼")

        // 6. NeedsApproval（ask_user / Artifact 审阅等待拍板 → 轻微警觉提醒）
        advanceSecs(dir, 5.0)
        dir.onNeedsApproval("产物实施计划等待你的 Proceed 审批")
        XCTAssertEqual(AffectiveState.needsApproval, dir.currentState())
        let d6 = try take(dir, "approval should emit directive")
        XCTAssertEqual(AffectiveState.needsApproval, d6.state)
        XCTAssertEqual(StageAction.alert, d6.action)
        XCTAssertTrue(d6.whisper?.contains("Proceed") == true)

        // 拍板后恢复平静
        dir.onApprovalResolved()
        XCTAssertEqual(AffectiveState.idle, dir.currentState())
    }

    func test02_affectionCooldownAndIncrementalOnlyNeverRepeatsOnLongReply() throws {
        let dir = AffectiveDirector()
        dir.onTurnStart()

        // 首次增量命中温情词 -> 触发一次 Affection
        dir.onSpeakingDelta("谢谢你，这组设计真棒！")
        let first = try take(dir, "first affection must fire")
        XCTAssertEqual(AffectiveState.affection, first.state)
        XCTAssertEqual("heart_hands", first.motionId)

        // 同一轮后续再推 400 字普通技术内容和重复夸奖，绝不能每 120 字重复误触！
        for _ in 0..<20 {
            advanceSecs(dir, 0.2)
            dir.onSpeakingDelta("这里继续输出很长的技术细节说明与模块分析，谢谢你辛苦了。")
            if let d = dir.takeDirective() {
                XCTAssertNotEqual(AffectiveState.affection, d.state, "同一轮及冷却期内绝不能重复触发 Affection")
            }
        }

        // 新一轮但在 18s 冷却期内依然被防抖拦截
        dir.onTurnSuccess(false)
        _ = dir.takeDirective()
        advanceSecs(dir, 5.0)
        dir.onTurnStart()
        dir.onSpeakingDelta("干得漂亮，辛苦啦！")
        if let d = dir.takeDirective() {
            XCTAssertNotEqual(AffectiveState.affection, d.state, "18s 冷却未满时新一轮也不应重复触发 Affection")
        }

        // 超过 18s 冷却后新一轮恢复可触发，且轮换到下一个动作 wink_playful
        advanceSecs(dir, 20.0)
        dir.onTurnStart()
        dir.onSpeakingDelta("太棒了，非常温暖的体验！")
        let second = try take(dir, "post-cooldown affection should fire")
        XCTAssertEqual(AffectiveState.affection, second.state)
        XCTAssertEqual("wink_playful", second.motionId)
    }

    func test03_zenModeSuppressesAllAffectiveAnimations() throws {
        let dir = AffectiveDirector()
        dir.setZenMode(true)
        let zenReset = try take(dir, "entering zen should reset to free_idle")
        XCTAssertEqual(AffectiveState.idle, zenReset.state)
        XCTAssertEqual("free_idle", zenReset.motionId)

        // Zen 模式下所有 6 态事件均保持端庄静默，零指令、零调制
        dir.onTurnStart()
        dir.onReasoningDelta("深度分析系统设计...")
        dir.onToolWorking("run_command")
        dir.onSpeakingDelta("谢谢你，太棒了！")
        dir.onNeedsApproval("等待审批")
        dir.onTurnSuccess(false)
        advanceSecs(dir, 1.0)

        XCTAssertEqual(AffectiveState.idle, dir.currentState())
        XCTAssertNil(dir.takeDirective(), "Zen 模式下不应发出任何声画表演指令")
        assertModulation(.zero, dir.currentModulation())

        // 退出 Zen 后立即恢复 6 态响应
        dir.setZenMode(false)
        advanceSecs(dir, 6.0)
        dir.onTurnStart()
        dir.onReasoningDelta("重新开始深度推演")
        let after = try take(dir, "leaving zen should resume affective director")
        XCTAssertEqual(AffectiveState.reasoning, after.state)
        XCTAssertEqual("think_chin", after.motionId)
    }

    func test04_askUserToolMapsDirectlyToNeedsApproval() throws {
        let dir = AffectiveDirector()
        dir.onTurnStart()
        dir.onToolWorking("ask_user")
        XCTAssertEqual(AffectiveState.needsApproval, dir.currentState())
        let d = try take(dir, "ask_user tool must alert")
        XCTAssertEqual(StageAction.alert, d.action)
        XCTAssertNotNil(d.whisper)
    }

    /// 手机端补：滑窗按码点只留最新 48 个字（Rust chars）。冷却期间进了窗口的温情词，冷却过后：
    /// 已被挤出窗口的不再触发；还在窗口里（同一句没结束）的照样触发。
    func testExtra_windowKeepsOnlyLatest48CodePoints() throws {
        // 先用掉一次温情，让下一轮落在 18 秒冷却里
        func primed() throws -> AffectiveDirector {
            let dir = AffectiveDirector()
            dir.onTurnStart()
            dir.onSpeakingDelta("谢谢你！")
            XCTAssertEqual("heart_hands", try take(dir, "first affection").motionId)
            dir.onTurnSuccess(false)
            advanceSecs(dir, 5.0)
            dir.onTurnStart()
            return dir
        }
        XCTAssertTrue(AffectiveDirector.containsAffectionSignal("谢谢你"))

        // 1. 「谢谢你」后面接 60 个汉字（无标点）：共 63 字 > 48，它被挤出窗口；冷却过后再来不带温情词的增量，不触发
        let a = try primed()
        a.onSpeakingDelta("谢谢你")
        a.onSpeakingDelta(String(repeating: "模", count: 60))
        advanceSecs(a, 20.0)
        a.onSpeakingDelta("继续")
        XCTAssertNotEqual(AffectiveState.affection, a.currentState())

        // 2. 换成 30 个 emoji：按码点只有 33 字，「谢谢你」还在窗口里，冷却一过就触发（按 UTF-16 算是 63，会被挤掉）
        let b = try primed()
        b.onSpeakingDelta("谢谢你")
        b.onSpeakingDelta(String(repeating: "😀", count: 30))
        advanceSecs(b, 20.0)
        b.onSpeakingDelta("继续")
        XCTAssertEqual(AffectiveState.affection, b.currentState())
        XCTAssertEqual("wink_playful", try take(b, "keyword still inside the 48-char window").motionId)
    }

    /// 手机端补：舞台端平滑照 soulrig_stage.rs:3648（k = 1 − e^(−7.5·dt)），无效 dt 不动。
    func testExtra_approachSmoothsLikeDesktopStage() {
        let target = AffectiveModulation(gazeX: 1, gazeY: -1, nod: 0.5, blush: 0.2, smile: 1)
        let k = 1 - exp(-7.5 * 0.1)
        let m = AffectiveModulation.zero.approach(target, dt: 0.1)
        XCTAssertEqual(k, m.gazeX, accuracy: 1e-6)
        XCTAssertEqual(-k, m.gazeY, accuracy: 1e-6)
        XCTAssertEqual(0.5 * k, m.nod, accuracy: 1e-6)
        assertModulation(.zero, AffectiveModulation.zero.approach(target, dt: 0))
        assertModulation(.zero, AffectiveModulation.zero.approach(target, dt: .nan))
        XCTAssertFalse(AffectiveModulation.zero.isActive())
        XCTAssertTrue(m.isActive())
    }
}
