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
import dev.agentsoul.mobile.ui.theme.Soul

/**
 * 记忆：对应电脑端「ECHO · 《墨》 · HMM 记忆中枢」（panels/mod.rs:220-249）。
 * 手机端现在有：账本（页签用用户起的名字）、体检、体征（VitalsView）。ECHO 检索等任务2 的接口。
 */
@Composable
fun MemoryScreen(ledgerName: String) {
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
        }
        Box(Modifier.weight(1f)) {
            when (tab) {
                0 -> LedgerScreen()
                1 -> DoctorScreen()
                else -> VitalsScreen()
            }
        }
    }
}
