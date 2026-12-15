package dev.agentsoul.mobile.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.echo.EchoSearchPanel
import dev.agentsoul.mobile.ui.theme.Soul

/**
 * 记忆：对应电脑端「ECHO · 《墨》 · HMM 记忆中枢」（panels/mod.rs:220-249）。
 * 手机端现在有：账本（页签用用户起的名字）、体检、体征（VitalsView）、ECHO 检索（FFI 17，UI-CONTRACT §1.17 A）。
 * 电脑端的星图、HMM、向量检索手机上不做。
 *
 * @param onOpenSession 检索结果抽屉里「到对话里看」：跳到对话页的这个会话。宿主没接上（null）时抽屉里只给复制。
 */
@Composable
fun MemoryScreen(ledgerName: String, onOpenSession: ((sessionId: String, seq: ULong?) -> Unit)? = null) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val p = Soul.palette
    Column(Modifier.fillMaxSize()) {
        PrimaryTabRow(
            selectedTabIndex = tab,
            containerColor = p.surface1,
            contentColor = p.textPrimary,
        ) {
            Tab(
                selected = tab == 0,
                onClick = { tab = 0 },
                text = { Text(ledgerName, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                selectedContentColor = p.accentPrimary,
                unselectedContentColor = p.textSecondary,
                modifier = Modifier.testTag("tab_ledger"),
            )
            Tab(
                selected = tab == 1,
                onClick = { tab = 1 },
                text = { Text("体检") },
                selectedContentColor = p.accentPrimary,
                unselectedContentColor = p.textSecondary,
                modifier = Modifier.testTag("tab_doctor"),
            )
            Tab(
                selected = tab == 2,
                onClick = { tab = 2 },
                text = { Text("体征") },
                selectedContentColor = p.accentPrimary,
                unselectedContentColor = p.textSecondary,
                modifier = Modifier.testTag("tab_vital"),
            )
            Tab(
                selected = tab == 3,
                onClick = { tab = 3 },
                text = { Text("检索") },
                selectedContentColor = p.accentPrimary,
                unselectedContentColor = p.textSecondary,
                modifier = Modifier.testTag("tab_echo"),
            )
            // 我不确定的事（K-14 盲区，FFI 20 §1.20 B）
            Tab(
                selected = tab == 4,
                onClick = { tab = 4 },
                text = { Text("盲区") },
                selectedContentColor = p.accentPrimary,
                unselectedContentColor = p.textSecondary,
                modifier = Modifier.testTag("tab_blindspots"),
            )
            // 整理记忆（K-15 可逆自净，FFI 21 §1.21 A）
            Tab(
                selected = tab == 5,
                onClick = { tab = 5 },
                text = { Text("整理") },
                selectedContentColor = p.accentPrimary,
                unselectedContentColor = p.textSecondary,
                modifier = Modifier.testTag("tab_hygiene"),
            )
        }
        Box(Modifier.weight(1f)) {
            when (tab) {
                0 -> LedgerScreen()
                1 -> DoctorScreen()
                2 -> VitalsScreen()
                4 -> BlindspotsScreen()
                5 -> HygieneScreen()
                else -> EchoSearchPanel(
                    ledgerName = ledgerName,
                    onOpenSession = onOpenSession,
                    // 账本就在本页第一个页签：切过去。账本页现在只列最近 100 行、还不会滚到指定行
                    onOpenLedgerRow = { row ->
                        tab = 0
                        Toasts.show("已切到${ledgerName}，找第 $row 行")
                    },
                )
            }
        }
    }
}
