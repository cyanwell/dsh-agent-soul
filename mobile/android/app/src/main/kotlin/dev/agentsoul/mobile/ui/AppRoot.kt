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
import androidx.compose.ui.text.style.TextOverflow
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.BuildConfig
import dev.agentsoul.mobile.ui.chat.ChatScreen
import dev.agentsoul.mobile.ui.probe.ProbeScreen
import dev.agentsoul.mobile.ui.providers.ProvidersScreen
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** 账本没起名时的展示名（与 soul-ffi 的 DEFAULT_LEDGER_NAME 一致；真正的值来自引擎）。 */
const val DEFAULT_LEDGER_NAME = "记忆账本"

class RootVm(app: Application) : EngineVm(app) {
    private val _onboarded = MutableStateFlow<Boolean?>(null)
    val onboarded: StateFlow<Boolean?> = _onboarded.asStateFlow()
    private val _unread = MutableStateFlow(0)
    val unread: StateFlow<Int> = _unread.asStateFlow()
    private val _ledgerName = MutableStateFlow(DEFAULT_LEDGER_NAME)
    val ledgerName: StateFlow<String> = _ledgerName.asStateFlow()

    fun refresh() = io { e ->
        val s = e.status()
        _onboarded.value = s.onboardingDone
        _unread.value = s.unreadInbox.toInt()
        _ledgerName.value = s.ledgerName
    }
}

private data class Tab(val label: String, val glyph: String, val tag: String)

/** 设置里打开的二级页。 */
private enum class Sub { PROVIDERS, DEVTOOLS }

/** 应用的根：首启没做完先走向导，之后是五个页（对话 / 收件箱 / 账本 / 体检 / 设置）。账本那一页用用户起的名字。 */
@Composable
fun AppRoot(vm: RootVm = viewModel()) {
    val onboarded by vm.onboarded.collectAsStateWithLifecycle()
    val unread by vm.unread.collectAsStateWithLifecycle()
    val ledgerName by vm.ledgerName.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    when (onboarded) {
        null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
        false -> OnboardingScreen(onDone = { vm.refresh() })
        true -> {
            var tab by rememberSaveable { mutableIntStateOf(0) }
            var sub by rememberSaveable { mutableStateOf<Sub?>(null) }
            BackHandler(enabled = sub != null) {
                sub = null
                vm.refresh()
            }
            val tabs = listOf(
                Tab("对话", "💬", "tab_chat"),
                Tab(if (unread > 0) "收件箱($unread)" else "收件箱", "📥", "tab_inbox"),
                Tab(ledgerName, "📜", "tab_ledger"),
                Tab("体检", "🩺", "tab_doctor"),
                Tab("设置", "⚙", "tab_settings"),
            )
            Scaffold(
                bottomBar = {
                    if (sub == null) {
                        NavigationBar {
                            tabs.forEachIndexed { i, t ->
                                NavigationBarItem(
                                    selected = tab == i,
                                    onClick = {
                                        tab = i
                                        vm.refresh()
                                    },
                                    icon = { Text(t.glyph) },
                                    label = { Text(t.label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                    modifier = Modifier.testTag(t.tag),
                                )
                            }
                        }
                    }
                },
            ) { pad ->
                Box(Modifier.fillMaxSize().padding(pad)) {
                    when (sub) {
                        Sub.PROVIDERS -> Column(Modifier.fillMaxSize()) {
                            TextButton(onClick = {
                                sub = null
                                vm.refresh()
                            }, modifier = Modifier.testTag("sub_back")) { Text("← 返回设置") }
                            ProvidersScreen()
                        }
                        Sub.DEVTOOLS -> Column(Modifier.fillMaxSize()) {
                            TextButton(onClick = { sub = null }, modifier = Modifier.testTag("sub_back")) { Text("← 返回设置") }
                            ProbeScreen()
                        }
                        null -> when (tab) {
                            0 -> ChatScreen()
                            1 -> InboxScreen()
                            2 -> LedgerScreen()
                            3 -> DoctorScreen()
                            else -> SettingsScreen(
                                onOpenProviders = { sub = Sub.PROVIDERS },
                                onOpenDevTools = if (BuildConfig.DEBUG) ({ sub = Sub.DEVTOOLS }) else null,
                                onLedgerRenamed = { vm.refresh() },
                            )
                        }
                    }
                }
            }
        }
    }
}
