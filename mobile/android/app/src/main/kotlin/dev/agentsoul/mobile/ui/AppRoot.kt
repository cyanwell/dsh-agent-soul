package dev.agentsoul.mobile.ui

import android.app.Application
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.ui.chat.ChatScreen
import dev.agentsoul.mobile.ui.probe.ProbeScreen
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

class RootVm(app: Application) : EngineVm(app) {
    private val _onboarded = MutableStateFlow<Boolean?>(null)
    val onboarded: StateFlow<Boolean?> = _onboarded.asStateFlow()
    private val _unread = MutableStateFlow(0)
    val unread: StateFlow<Int> = _unread.asStateFlow()

    fun refresh() = io { e ->
        val s = e.status()
        _onboarded.value = s.onboardingDone
        _unread.value = s.unreadInbox.toInt()
    }
}

private data class Tab(val label: String, val glyph: String, val tag: String)

private val TABS = listOf(
    Tab("对话", "💬", "tab_chat"),
    Tab("收件箱", "📥", "tab_inbox"),
    Tab("账本", "📜", "tab_ledger"),
    Tab("体检", "🩺", "tab_doctor"),
    Tab("设置", "⚙", "tab_settings"),
)

/** 应用的根：首启没做完先走向导，之后是五个页（对话 / 收件箱 / 账本 / 体检 / 设置）。 */
@Composable
fun AppRoot(vm: RootVm = viewModel()) {
    val onboarded by vm.onboarded.collectAsStateWithLifecycle()
    val unread by vm.unread.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    when (onboarded) {
        null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
        false -> OnboardingScreen(onDone = { vm.refresh() })
        true -> {
            var tab by rememberSaveable { mutableIntStateOf(0) }
            var providers by rememberSaveable { mutableStateOf(false) }
            BackHandler(enabled = providers) { providers = false }
            Scaffold(
                bottomBar = {
                    if (!providers) {
                        NavigationBar {
                            TABS.forEachIndexed { i, t ->
                                NavigationBarItem(
                                    selected = tab == i,
                                    onClick = { tab = i; vm.refresh() },
                                    icon = { Text(t.glyph) },
                                    label = { Text(if (i == 1 && unread > 0) "${t.label}($unread)" else t.label) },
                                    modifier = Modifier.testTag(t.tag),
                                )
                            }
                        }
                    }
                },
            ) { pad ->
                Box(Modifier.fillMaxSize().padding(pad)) {
                    if (providers) {
                        Column(Modifier.fillMaxSize()) {
                            TextButton(onClick = { providers = false }) { Text("← 返回设置") }
                            ProbeScreen()
                        }
                    } else {
                        when (tab) {
                            0 -> ChatScreen()
                            1 -> InboxScreen()
                            2 -> LedgerScreen()
                            3 -> DoctorScreen()
                            else -> SettingsScreen(onOpenProviders = { providers = true })
                        }
                    }
                }
            }
        }
    }
}

