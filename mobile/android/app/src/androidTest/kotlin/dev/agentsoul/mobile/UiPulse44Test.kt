package dev.agentsoul.mobile

import android.graphics.Bitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.agentsoul.mobile.core.LinkKind
import dev.agentsoul.mobile.core.LinkTarget
import dev.agentsoul.mobile.ui.echo.PulsePanel
import dev.agentsoul.mobile.ui.theme.AgentSoulTheme
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

@RunWith(AndroidJUnit4::class)
class UiPulse44Test {
    @get:Rule val rule = createComposeRule()
    private val app get() = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as AgentSoulApp
    private fun shot(name: String) {
        rule.waitForIdle()
        val bitmap = rule.onRoot().captureToImage().asAndroidBitmap()
        File(app.filesDir, "pulse44-$name.png").outputStream().use {
            assertTrue(bitmap.compress(Bitmap.CompressFormat.PNG,100,it))
        }
    }
    private fun waitText(s: String) = rule.waitUntil(15000) {
        rule.onAllNodesWithText(s,substring = true).fetchSemanticsNodes().isNotEmpty()
    }
    /** Optional integration run with a disposable, separately paired desktop test instance. */
    @Test fun isolatedDesktopRoundTrip() {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue(app.packageName=="dev.agentsoul.mobile.dev44" && args.containsKey("pulseLabPort"))
        val port = requireNotNull(args.getString("pulseLabPort")).toInt()
        val code = requireNotNull(args.getString("pulseLabCode"))
        val engine = runBlocking { app.engineHolder.engine() }
        assumeTrue(!engine.linkStatus().paired)
        try {
            runBlocking { engine.linkPair(LinkTarget(kind=LinkKind.LAN,address="127.0.0.1:$port"),code) }
            rule.setContent { AgentSoulTheme { PulsePanel() } }
            rule.onNodeWithTag("pulse_shared").performClick()
            waitText("已配对发布核对")
            rule.onNodeWithText("不应共享的核对").assertDoesNotExist()
            rule.onNodeWithText("已完成").performScrollTo().assertIsDisplayed()
            shot("paired-pc")
            rule.onNodeWithText("已完成").performClick()
            waitText("待处理 0 项")
            rule.onNodeWithText("刷新").performScrollTo().performClick()
            waitText("电脑共享区已更新")
            waitText("恢复待处理")
            shot("confirmed-pc")
        } finally {
            engine.linkUnpair()
        }
    }

    @Test fun localAndPairedReview() {
        // adb QA always uses the separate debug id, never a production profile.
        assumeTrue(app.packageName=="dev.agentsoul.mobile.dev44")
        val engine=runBlocking { app.engineHolder.engine() }
        assumeTrue(!engine.linkStatus().paired)
        rule.setContent { AgentSoulTheme { PulsePanel() } }
        rule.onNodeWithTag("pulse_checks").performTextReplacement("开演时间，地址，雨天方案")
        rule.onNodeWithTag("pulse_draft").performTextReplacement("开演时间为 19:30。地址在海岸剧场南门。")
        waitText("待核实")
        rule.onNodeWithTag("pulse_complete").performScrollTo().performClick()
        waitText("未出现")
        rule.onNodeWithText("未出现",substring = true).performScrollTo().assertIsDisplayed()
        shot("local")
        UiMockDesktop().use { desktop ->
            try {
                runBlocking { engine.linkPair(LinkTarget(kind=LinkKind.LAN,address=desktop.address),desktop.code) }
                rule.onNodeWithTag("pulse_shared").performClick()
                waitText("校对音乐节信息")
                rule.onNodeWithText("已完成").performScrollTo().assertIsDisplayed()
                shot("shared")
                rule.onNodeWithText("已完成").performClick()
                waitText("待处理 0 项")
                rule.onNodeWithText("恢复待处理").performScrollTo().assertIsDisplayed()
                shot("completed")
            } finally { engine.linkUnpair() }
        }
        rule.onNodeWithText("刷新").performScrollTo().performClick()
        waitText("本机草稿仍可核对")
        rule.onNodeWithText("本机核对").performClick()
        waitText("未出现")
    }
}
