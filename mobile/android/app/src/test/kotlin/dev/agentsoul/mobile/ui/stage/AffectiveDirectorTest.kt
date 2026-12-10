package dev.agentsoul.mobile.ui.stage

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs
import kotlin.math.ceil

/**
 * 电脑端 affective.rs:589-762 的 4 个测试逐条移植，断言值照抄；最后两条是手机端补的（滑窗、平滑），不在电脑端。
 */
class AffectiveDirectorTest {

    /** 按真实帧步长（50ms）连续推进 secs 秒，保留 advance 的 0.25 秒单帧夹紧（affective.rs:593-599，f32 算步数同电脑端）。 */
    private fun advanceSecs(dir: AffectiveDirector, secs: Float) {
        val steps = ceil(secs / 0.05f).toInt()
        repeat(steps) { dir.advance(0.05f) }
    }

    /** Rust `take_directive().expect(msg)`。 */
    private fun take(dir: AffectiveDirector, msg: String): AffectiveDirective = dir.takeDirective() ?: throw AssertionError(msg)

    @Test
    fun test01_allSixStatesTransitionsAndModulations() {
        val dir = AffectiveDirector()
        assertEquals(AffectiveState.Idle, dir.currentState())
        assertEquals(AffectiveModulation.ZERO, dir.currentModulation())

        // 1. Reasoning（深度思考 → think_chin + 视线微上抬）
        dir.onTurnStart()
        dir.onReasoningDelta("让我先梳理一下全局架构和调用链")
        assertEquals(AffectiveState.Reasoning, dir.currentState())
        val d1 = take(dir, "reasoning should emit directive")
        assertEquals(AffectiveState.Reasoning, d1.state)
        assertEquals(StageAction.Think, d1.action)
        assertEquals("think_chin", d1.motionId)
        assertTrue("Reasoning 应上抬视线", dir.currentModulation().gazeY > 0.2f)

        // 持续收到思考增量绝不重复刷 think_chin
        advanceSecs(dir, 1.0f)
        dir.onReasoningDelta("再核对一下边界条件...")
        assertNull("同一轮持续思考不应重复触发动作", dir.takeDirective())

        // 2. ToolWorking（执行工具 → 专注微倾 + 瞳孔微追视活跃区）
        advanceSecs(dir, 1.0f)
        dir.onToolWorking("read_file")
        assertEquals(AffectiveState.ToolWorking, dir.currentState())
        val d2 = take(dir, "tool working should emit Focus")
        assertEquals(StageAction.Focus, d2.action)
        assertNull(d2.motionId)
        val modTool = dir.currentModulation()
        assertTrue("ToolWorking 应微追视活跃区", abs(modTool.gazeX) > 0.1f)

        // 3. Speaking（流式正文 → 自然微点头）
        advanceSecs(dir, 1.0f)
        dir.onSpeakingDelta("我已经核对完相关模块的实现细节，")
        assertEquals(AffectiveState.Speaking, dir.currentState())
        val d3 = take(dir, "speaking should emit Idle/nod")
        assertEquals(AffectiveState.Speaking, d3.state)
        assertTrue("Speaking 应驱动自然微点头", dir.currentModulation().nod > 0.5f)

        // 5. Affection（最新增量短句含温情信号 → heart_hands/wink_playful/shy_fidget + 红晕）
        advanceSecs(dir, 5.0f)
        dir.onSpeakingDelta("谢谢你一直以来的信任，我会陪着你稳稳推进！")
        assertEquals(AffectiveState.Affection, dir.currentState())
        val d5 = take(dir, "affection should emit directive")
        assertEquals(AffectiveState.Affection, d5.state)
        assertEquals(StageAction.Happy, d5.action)
        assertEquals("heart_hands", d5.motionId)
        assertTrue("Affection 应叠加红晕", dir.currentModulation().blush > 0.5f)

        // 4. Success（回合成功完成 → 轻柔 wave_hello / happy_cheer + 笑眼）
        advanceSecs(dir, 5.0f)
        dir.onTurnSuccess(false)
        assertEquals(AffectiveState.Success, dir.currentState())
        val d4 = take(dir, "success should emit directive")
        assertEquals(AffectiveState.Success, d4.state)
        assertEquals(StageAction.Happy, d4.action)
        assertTrue(d4.motionId in setOf("wave_hello", "happy_cheer"))
        assertTrue("Success 应叠加笑眼", dir.currentModulation().smile > 0.5f)

        // 6. NeedsApproval（ask_user / Artifact 审阅等待拍板 → 轻微警觉提醒）
        advanceSecs(dir, 5.0f)
        dir.onNeedsApproval("产物实施计划等待你的 Proceed 审批")
        assertEquals(AffectiveState.NeedsApproval, dir.currentState())
        val d6 = take(dir, "approval should emit directive")
        assertEquals(AffectiveState.NeedsApproval, d6.state)
        assertEquals(StageAction.Alert, d6.action)
        assertTrue(d6.whisper?.contains("Proceed") == true)

        // 拍板后恢复平静
        dir.onApprovalResolved()
        assertEquals(AffectiveState.Idle, dir.currentState())
    }

    @Test
    fun test02_affectionCooldownAndIncrementalOnlyNeverRepeatsOnLongReply() {
        val dir = AffectiveDirector()
        dir.onTurnStart()

        // 首次增量命中温情词 -> 触发一次 Affection
        dir.onSpeakingDelta("谢谢你，这组设计真棒！")
        val first = take(dir, "first affection must fire")
        assertEquals(AffectiveState.Affection, first.state)
        assertEquals("heart_hands", first.motionId)

        // 同一轮后续再推 400 字普通技术内容和重复夸奖，绝不能每 120 字重复误触！
        repeat(20) {
            advanceSecs(dir, 0.2f)
            dir.onSpeakingDelta("这里继续输出很长的技术细节说明与模块分析，谢谢你辛苦了。")
            dir.takeDirective()?.let { d ->
                assertNotEquals("同一轮及冷却期内绝不能重复触发 Affection", AffectiveState.Affection, d.state)
            }
        }

        // 新一轮但在 18s 冷却期内依然被防抖拦截
        dir.onTurnSuccess(false)
        dir.takeDirective()
        advanceSecs(dir, 5.0f)
        dir.onTurnStart()
        dir.onSpeakingDelta("干得漂亮，辛苦啦！")
        dir.takeDirective()?.let { d ->
            assertNotEquals("18s 冷却未满时新一轮也不应重复触发 Affection", AffectiveState.Affection, d.state)
        }

        // 超过 18s 冷却后新一轮恢复可触发，且轮换到下一个动作 wink_playful
        advanceSecs(dir, 20.0f)
        dir.onTurnStart()
        dir.onSpeakingDelta("太棒了，非常温暖的体验！")
        val second = take(dir, "post-cooldown affection should fire")
        assertEquals(AffectiveState.Affection, second.state)
        assertEquals("wink_playful", second.motionId)
    }

    @Test
    fun test03_zenModeSuppressesAllAffectiveAnimations() {
        val dir = AffectiveDirector()
        dir.setZenMode(true)
        val zenReset = take(dir, "entering zen should reset to free_idle")
        assertEquals(AffectiveState.Idle, zenReset.state)
        assertEquals("free_idle", zenReset.motionId)

        // Zen 模式下所有 6 态事件均保持端庄静默，零指令、零调制
        dir.onTurnStart()
        dir.onReasoningDelta("深度分析系统设计...")
        dir.onToolWorking("run_command")
        dir.onSpeakingDelta("谢谢你，太棒了！")
        dir.onNeedsApproval("等待审批")
        dir.onTurnSuccess(false)
        advanceSecs(dir, 1.0f)

        assertEquals(AffectiveState.Idle, dir.currentState())
        assertNull("Zen 模式下不应发出任何声画表演指令", dir.takeDirective())
        assertEquals(AffectiveModulation.ZERO, dir.currentModulation())

        // 退出 Zen 后立即恢复 6 态响应
        dir.setZenMode(false)
        advanceSecs(dir, 6.0f)
        dir.onTurnStart()
        dir.onReasoningDelta("重新开始深度推演")
        val after = take(dir, "leaving zen should resume affective director")
        assertEquals(AffectiveState.Reasoning, after.state)
        assertEquals("think_chin", after.motionId)
    }

    @Test
    fun test04_askUserToolMapsDirectlyToNeedsApproval() {
        val dir = AffectiveDirector()
        dir.onTurnStart()
        dir.onToolWorking("ask_user")
        assertEquals(AffectiveState.NeedsApproval, dir.currentState())
        val d = take(dir, "ask_user tool must alert")
        assertEquals(StageAction.Alert, d.action)
        assertTrue(d.whisper != null)
    }

    /**
     * 手机端补：滑窗按码点只留最新 48 个字（Rust chars）。冷却期间进了窗口的温情词，冷却过后：
     * 已被挤出窗口的不再触发；还在窗口里（同一句没结束）的照样触发。
     */
    @Test
    fun extra_windowKeepsOnlyLatest48CodePoints() {
        // 先用掉一次温情，让下一轮落在 18 秒冷却里
        fun primed(): AffectiveDirector {
            val dir = AffectiveDirector()
            dir.onTurnStart()
            dir.onSpeakingDelta("谢谢你！")
            assertEquals("heart_hands", take(dir, "first affection").motionId)
            dir.onTurnSuccess(false)
            advanceSecs(dir, 5.0f)
            dir.onTurnStart()
            return dir
        }
        assertTrue(AffectiveDirector.containsAffectionSignal("谢谢你"))

        // 1. 「谢谢你」后面接 60 个汉字（无标点）：共 63 字 > 48，它被挤出窗口；冷却过后再来不带温情词的增量，不触发
        val a = primed()
        a.onSpeakingDelta("谢谢你")
        a.onSpeakingDelta("模".repeat(60))
        advanceSecs(a, 20.0f)
        a.onSpeakingDelta("继续")
        assertNotEquals(AffectiveState.Affection, a.currentState())

        // 2. 换成 30 个 emoji：按码点只有 33 字，「谢谢你」还在窗口里，冷却一过就触发（按 UTF-16 算是 63，会被挤掉）
        val b = primed()
        b.onSpeakingDelta("谢谢你")
        b.onSpeakingDelta("😀".repeat(30))
        advanceSecs(b, 20.0f)
        b.onSpeakingDelta("继续")
        assertEquals(AffectiveState.Affection, b.currentState())
        assertEquals("wink_playful", take(b, "keyword still inside the 48-char window").motionId)
    }

    /** 手机端补：舞台端平滑照 soulrig_stage.rs:3648（k = 1 − e^(−7.5·dt)），无效 dt 不动。 */
    @Test
    fun extra_approachSmoothsLikeDesktopStage() {
        val target = AffectiveModulation(gazeX = 1f, gazeY = -1f, nod = 0.5f, blush = 0.2f, smile = 1f)
        val k = 1f - kotlin.math.exp(-7.5f * 0.1f)
        val m = AffectiveModulation.ZERO.approach(target, 0.1f)
        assertEquals(k, m.gazeX, 1e-6f)
        assertEquals(-k, m.gazeY, 1e-6f)
        assertEquals(0.5f * k, m.nod, 1e-6f)
        assertEquals(AffectiveModulation.ZERO, AffectiveModulation.ZERO.approach(target, 0f))
        assertEquals(AffectiveModulation.ZERO, AffectiveModulation.ZERO.approach(target, Float.NaN))
        assertFalse(AffectiveModulation.ZERO.isActive())
        assertTrue(m.isActive())
    }
}
