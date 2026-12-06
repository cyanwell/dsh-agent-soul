package dev.agentsoul.mobile

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import dev.agentsoul.mobile.ui.chat.ChatScreen
import dev.agentsoul.mobile.ui.probe.ProbeScreen
import dev.agentsoul.mobile.ui.theme.AgentSoulTheme

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()   // 全面屏：内容画到系统栏下面，由 insets 让开（§6.4）
        super.onCreate(savedInstanceState)
        setContent {
            AgentSoulTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    var tab by rememberSaveable { mutableIntStateOf(0) }
                    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
                        PrimaryTabRow(selectedTabIndex = tab) {
                            Tab(selected = tab == 0, onClick = { tab = 0 }, text = { Text("对话") }, modifier = Modifier.testTag("tab_chat"))
                            Tab(selected = tab == 1, onClick = { tab = 1 }, text = { Text("探针") }, modifier = Modifier.testTag("tab_probe"))
                        }
                        when (tab) {
                            0 -> ChatScreen(Modifier.padding())
                            else -> ProbeScreen()
                        }
                    }
                }
            }
        }
    }
}
