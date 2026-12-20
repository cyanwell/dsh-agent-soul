package dev.agentsoul.mobile.ui

import android.app.Application
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.NavigationBarDefaults
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.unit.LayoutDirection
import dev.agentsoul.mobile.ui.components.ionPanel
import dev.agentsoul.mobile.ui.theme.soulSpec
import dev.agentsoul.mobile.ui.theme.SoulSpring
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Badge
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.NavHostController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import dev.agentsoul.mobile.BuildConfig
import dev.agentsoul.mobile.core.ReadOnlyState
import dev.agentsoul.mobile.ui.chat.ChatScreen
import dev.agentsoul.mobile.ui.components.ReadOnlyBanner
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.probe.ProbeScreen
import dev.agentsoul.mobile.ui.providers.ProvidersScreen
import dev.agentsoul.mobile.ui.remote.LocalOpenRemoteConnect
import dev.agentsoul.mobile.ui.remote.RemoteChatScreen
import dev.agentsoul.mobile.ui.remote.RemoteConnectScreen
import dev.agentsoul.mobile.ui.remote.RemoteSessionsSheet
import dev.agentsoul.mobile.ui.remote.RemoteSoulStore
import dev.agentsoul.mobile.ui.remote.openFromSheet
import dev.agentsoul.mobile.ui.settings.AppearanceScreen
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.motionTween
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
    private val _statusReadOnly = MutableStateFlow<ReadOnlyState?>(null)

    /** 只读告警：回调推来的（onReadOnly）为准；还没推过时用 status() 里的。 */
    val pushedReadOnly: StateFlow<ReadOnlyState?> = holder.events.readOnly
    val statusReadOnly: StateFlow<ReadOnlyState?> = _statusReadOnly.asStateFlow()

    init {
        // 「连接电脑」接上核心层（UI-CONTRACT §1.13）
        dev.agentsoul.mobile.ui.desktop.DesktopLinkState.api = dev.agentsoul.mobile.ui.desktop.EngineDesktopLink(holder)
        // 「反馈」接上核心层（UI-CONTRACT §1.14）
        dev.agentsoul.mobile.ui.feedback.FeedbackState.api = dev.agentsoul.mobile.ui.feedback.EngineFeedback(holder)
        // 「记忆同步」接上核心层（UI-CONTRACT §1.15）
        dev.agentsoul.mobile.ui.memsync.MemorySyncState.api = dev.agentsoul.mobile.ui.memsync.EngineMemorySync(holder)
    }

    fun refresh() = io { e ->
        // 配对状态（本地记录，不联网）：配对了会话抽屉里才出现「电脑上的灵魂」
        runCatching { dev.agentsoul.mobile.ui.desktop.DesktopLinkState.publish(dev.agentsoul.mobile.ui.desktop.DesktopLinkState.api.status()) }
        runCatching { dev.agentsoul.mobile.ui.desktop.DesktopLinkState.publishFederated(dev.agentsoul.mobile.ui.desktop.DesktopLinkState.api.federatedRecallEnabled()) }
        runCatching { dev.agentsoul.mobile.ui.desktop.DesktopLinkState.publishTriState(dev.agentsoul.mobile.ui.desktop.DesktopLinkState.api.probeTriState()) }
        val s = e.status()
        _onboarded.value = s.onboardingDone
        _unread.value = s.unreadInbox.toInt()
        _ledgerName.value = s.ledgerName
        _statusReadOnly.value = s.readOnly
    }
}

/** 页面路由。底栏五页：对话 / 灵境 / 记忆 / 事件 / 设置（对应电脑端顶栏 main.rs:180-188，团队、认知暂不进底栏）。 */
object Routes {
    const val CHAT = "chat"
    const val STAGE = "stage"
    const val MEMORY = "memory"
    const val EVENTS = "events"
    const val SETTINGS = "settings"
    const val PROVIDERS = "settings/providers"
    const val APPEARANCE = "settings/appearance"
    const val DEVTOOLS = "settings/devtools"
    const val SOUL = "settings/soul"
    const val ARK = "settings/ark"
    const val ABOUT = "settings/about"
    const val NOTIFY = "settings/notify"
    const val DESKTOP_LINK = "settings/desktop"
    const val DESKTOP_CHAT = "chat/desktop"
    const val FEEDBACK = "settings/feedback"
    const val MEMSYNC = "settings/memsync"
    const val USAGE = "settings/usage"
    const val PRICING = "settings/pricing"
    const val REMOTE = "settings/remote"
}

private data class Tab(val route: String, val label: String, val icon: ImageVector, val tag: String)

private val TABS = listOf(
    Tab(Routes.CHAT, "对话", SoulIcons.Chat, "tab_chat"),
    Tab(Routes.STAGE, "灵境", SoulIcons.Stage, "tab_stage"),
    Tab(Routes.MEMORY, "记忆", SoulIcons.Memory, "tab_memory"),
    Tab(Routes.EVENTS, "事件", SoulIcons.Events, "tab_events"),
    Tab(Routes.SETTINGS, "设置", SoulIcons.Settings, "tab_settings"),
)

/** The light follows the selected page. With reduced motion it snaps
 * directly into place. The five standard Material touch targets stay fixed. */
@Composable
internal fun SoulNavigation(route: String?, unread: Int, onOpen: (String) -> Unit) {
    val p = Soul.palette
    val ion = p.id == dev.agentsoul.mobile.ui.theme.SoulThemeId.IonTide
    val insets = NavigationBarDefaults.windowInsets
    val shell = if (ion) {
        val tab = TABS.indexOfFirst { it.route == route }.coerceAtLeast(0).toFloat()
        val moving = Soul.motion == dev.agentsoul.mobile.ui.theme.MotionMode.Full
        val pointer = animateFloatAsState(
            targetValue = tab, animationSpec = soulSpec(SoulSpring.SnappyTab), label = "ion_tab",
        )
        Modifier.windowInsetsPadding(insets)
            .padding(horizontal = 10.dp, vertical = 5.dp)
            .ionPanel(p.accentSecondary, RoundedCornerShape(27.dp))
            .drawBehind {
                val slot = size.width / TABS.size
                val item = if (moving) pointer.value else tab
                val distance = slot * (.5f + item)
                val x = if (layoutDirection == LayoutDirection.Ltr) distance else size.width - distance
                val anchor = Offset(x, 0f)
                drawCircle(
                    Brush.radialGradient(listOf(p.accentPrimary.copy(alpha = .14f), Color.Transparent), anchor, slot),
                    radius = slot, center = anchor,
                )
                val dx = Offset(slot * .18f, 0f)
                drawLine(p.accentPrimary, anchor - dx, anchor + dx, 4.dp.toPx(), StrokeCap.Round)
            }
    } else Modifier
    NavigationBar(
        modifier = shell,
        windowInsets = if (ion) WindowInsets(0, 0, 0, 0) else insets,
        containerColor = if (ion) Color.Transparent else p.surface1,
        tonalElevation = 0.dp,
    ) {
        TABS.forEach { t ->
            NavigationBarItem(
                selected = route == t.route || (route == null && t.route == Routes.CHAT),
                onClick = { onOpen(t.route) },
                icon = {
                    if (t.route == Routes.EVENTS && unread > 0) {
                        BadgedBox(badge = { Badge(modifier = Modifier.testTag("events_unread")) { Text(if (unread > 99) "99+" else "$unread") } }) {
                            Icon(t.icon, contentDescription = null)
                        }
                    } else {
                        Icon(t.icon, contentDescription = null)
                    }
                },
                label = { Text(t.label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                colors = NavigationBarItemDefaults.colors(
                    selectedIconColor = p.accentPrimary,
                    selectedTextColor = p.accentPrimary,
                    indicatorColor = if (ion) p.accentPrimary.copy(alpha = .16f) else p.surface3,
                    unselectedIconColor = p.textMuted,
                    unselectedTextColor = p.textMuted,
                ),
                modifier = Modifier.testTag(t.tag),
            )
        }
    }
}

private val SUB_TITLES = mapOf(
    Routes.PROVIDERS to "模型与供应商",
    Routes.APPEARANCE to "外观",
    Routes.DEVTOOLS to "开发者工具",
    Routes.SOUL to "灵魂机制",
    Routes.ARK to "灵魂方舟",
    Routes.ABOUT to "关于与诊断",
    Routes.NOTIFY to "提示与语音",
    Routes.DESKTOP_LINK to "连接电脑",
    Routes.DESKTOP_CHAT to "电脑上的灵魂",
    Routes.FEEDBACK to "反馈 / 提 Issue",
    Routes.MEMSYNC to "记忆同步",
    Routes.USAGE to "用量与花费",
    Routes.PRICING to "模型价格",
    Routes.REMOTE to "远程灵魂",
)

/** 应用的根：首启没做完先走向导；之后是底栏五页加设置的二级页。只读告警横幅常驻顶部。 */
@Composable
fun AppRoot(vm: RootVm = viewModel()) {
    val onboarded by vm.onboarded.collectAsStateWithLifecycle()
    val pushedRo by vm.pushedReadOnly.collectAsStateWithLifecycle()
    val statusRo by vm.statusReadOnly.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    val ctx = androidx.compose.ui.platform.LocalContext.current
    val appearance by dev.agentsoul.mobile.ui.theme.ThemePrefs.get(ctx).state.collectAsStateWithLifecycle()
    Box(Modifier.fillMaxSize()) {
        // 主题背景图垫在最底下；各页面背景透明（电脑端 BackdropMode::Image）
        // 阅读场景自动降暗（2.6 reading_dim_backdrop）：电脑端除灵境、设置外都算阅读页（main.rs:8184-8188 @5dad624）
        var route by remember { mutableStateOf<String?>(null) }
        val readingSurface = isReadingRoute(route)
        // The interactive actor already occupies the foreground on the stage.
        val companion by dev.agentsoul.mobile.ui.stage.StagePrefs.get(ctx).state.collectAsStateWithLifecycle()
        val hasIonActor = (route == Routes.STAGE ||
            ((route == Routes.CHAT || route == null) && companion.companionInChat)) &&
            appearance.themeId == dev.agentsoul.mobile.ui.theme.SoulThemeId.IonTide
        dev.agentsoul.mobile.ui.theme.ThemeBackdrop(
            enabled = appearance.backdrop && !hasIonActor,
            imageAlpha = dev.agentsoul.mobile.ui.theme.ThemePrefs.effectiveBackdropAlpha(appearance, readingSurface),
        )
        Column(Modifier.fillMaxSize()) {
            ReadOnlyBanner(pushedRo ?: statusRo)
            Box(Modifier.weight(1f)) {
                when (onboarded) {
                    null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
                    false -> OnboardingScreen(onDone = { vm.refresh() })
                    true -> MainScaffold(vm, onRouteChanged = { route = it })
                }
            }
        }
        dev.agentsoul.mobile.ui.components.ToastHost()
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MainScaffold(vm: RootVm, onRouteChanged: (String?) -> Unit = {}) {
    val nav = rememberNavController()
    val unread by vm.unread.collectAsStateWithLifecycle()
    val ledgerName by vm.ledgerName.collectAsStateWithLifecycle()
    val entry by nav.currentBackStackEntryAsState()
    val route = entry?.destination?.route
    val isTop = TABS.any { it.route == route } || route == null
    LaunchedEffect(route) { onRouteChanged(route) }
    // 远程灵魂（§1.18）：对话页按「本机 / 远程」分流。remoteMode 在 prefs 构造时同步读出，冷启动第一帧就是对的
    val ctx = LocalContext.current
    val remote = remember(ctx) { RemoteSoulStore.get(ctx) }
    val remoteMode by remote.prefs.remoteMode.collectAsStateWithLifecycle()
    val triState by dev.agentsoul.mobile.ui.desktop.DesktopLinkState.triState.collectAsStateWithLifecycle()
    val autoSync by dev.agentsoul.mobile.engine.AutoSyncState.snapshot.collectAsStateWithLifecycle()
    val openRemote: () -> Unit = remember(nav) { { nav.open(Routes.REMOTE) } }
    val openDesktopLink: () -> Unit = remember(nav) { { nav.open(Routes.DESKTOP_LINK) } }
    val motion = Soul.motion
    Scaffold(
        containerColor = androidx.compose.ui.graphics.Color.Transparent,
        topBar = {
            SUB_TITLES[route]?.let { title ->
                TopAppBar(
                    title = { Text(title, style = Soul.type.subtitle) },
                    navigationIcon = {
                        IconButton(onClick = {
                            nav.popBackStack()
                            vm.refresh()
                        }, modifier = Modifier.testTag("sub_back")) { Icon(SoulIcons.Back, contentDescription = "返回") }
                    },
                    colors = TopAppBarDefaults.topAppBarColors(containerColor = Soul.palette.surface1),
                )
            } ?: run {
                if (isTop) {
                    ConnectionTriStatePillBar(
                        triState = triState,
                        autoSync = autoSync,
                        onOpenLink = openDesktopLink,
                        onRefresh = { vm.refresh() },
                    )
                }
            }
        },
        bottomBar = {
            if (isTop) {
                SoulNavigation(route, unread) { destination ->
                    vm.refresh()
                    nav.navigate(destination) {
                        popUpTo(nav.graph.findStartDestination().id) { saveState = true }
                        launchSingleTop = true
                        restoreState = true
                    }
                }
            }
        },
    ) { pad ->
        NavHost(
            navController = nav,
            startDestination = Routes.CHAT,
            modifier = Modifier.padding(pad),
            enterTransition = { if (motion == dev.agentsoul.mobile.ui.theme.MotionMode.Off) EnterTransition.None else fadeIn(motionTween(motion, 160)) },
            exitTransition = { if (motion == dev.agentsoul.mobile.ui.theme.MotionMode.Off) ExitTransition.None else fadeOut(motionTween(motion, 120)) },
        ) {
            composable(Routes.CHAT) {
                // 对话页顶上的 SoulModeSwitch 切到远程、还没配地址时，经它去远程灵魂页
                CompositionLocalProvider(LocalOpenRemoteConnect provides openRemote) {
                    if (remoteMode) {
                        // 远程模式：电脑离线也不落回本机灵魂（§1.18 H），要用本机由用户自己点切换
                        var sessionsOpen by rememberSaveable { mutableStateOf(false) }
                        RemoteChatScreen(onOpenConnect = openRemote, onOpenSessions = { sessionsOpen = true })
                        if (sessionsOpen) {
                            RemoteSessionsSheet(
                                onOpen = { id ->
                                    sessionsOpen = false
                                    remote.openFromSheet(id)
                                },
                                onDismiss = { sessionsOpen = false },
                            )
                        }
                    } else {
                        ChatScreen(
                            onOpenModels = { nav.open(Routes.PROVIDERS) },
                            onOpenDesktop = { nav.open(Routes.DESKTOP_CHAT) },
                            onOpenRemote = openRemote,
                        )
                    }
                }
            }
            composable(Routes.STAGE) { StageScreen() }
            composable(Routes.MEMORY) { MemoryScreen(ledgerName = ledgerName) }
            composable(Routes.EVENTS) { InboxScreen() }
            composable(Routes.SETTINGS) {
                SettingsScreen(
                    onOpenProviders = { nav.open(Routes.PROVIDERS) },
                    onOpenAppearance = { nav.open(Routes.APPEARANCE) },
                    onOpenSoul = { nav.open(Routes.SOUL) },
                    onOpenNotify = { nav.open(Routes.NOTIFY) },
                    onOpenDesktop = { nav.open(Routes.DESKTOP_LINK) },
                    onOpenFeedback = { nav.open(Routes.FEEDBACK) },
                    onOpenMemSync = { nav.open(Routes.MEMSYNC) },
                    onOpenArk = { nav.open(Routes.ARK) },
                    onOpenAbout = { nav.open(Routes.ABOUT) },
                    onOpenDevTools = if (BuildConfig.DEBUG) ({ nav.open(Routes.DEVTOOLS) }) else null,
                    onLedgerRenamed = { vm.refresh() },
                    onOpenUsage = { nav.open(Routes.USAGE) },
                    onOpenPricing = { nav.open(Routes.PRICING) },
                    onOpenRemote = openRemote,
                )
            }
            composable(Routes.PROVIDERS) { ProvidersScreen() }
            composable(Routes.APPEARANCE) { AppearanceScreen() }
            composable(Routes.DEVTOOLS) { ProbeScreen() }
            composable(Routes.SOUL) { SoulMechanismsScreen() }
            composable(Routes.ARK) { ArkScreen() }
            composable(Routes.ABOUT) { AboutScreen() }
            composable(Routes.NOTIFY) { dev.agentsoul.mobile.ui.settings.NotifyScreen() }
            composable(Routes.DESKTOP_LINK) { dev.agentsoul.mobile.ui.desktop.DesktopLinkScreen() }
            composable(Routes.DESKTOP_CHAT) { dev.agentsoul.mobile.ui.desktop.DesktopChatScreen() }
            composable(Routes.FEEDBACK) { dev.agentsoul.mobile.ui.feedback.FeedbackScreen() }
            composable(Routes.MEMSYNC) { dev.agentsoul.mobile.ui.memsync.MemorySyncScreen(onOpenLink = { nav.open(Routes.DESKTOP_LINK) }) }
            composable(Routes.USAGE) { dev.agentsoul.mobile.ui.usage.UsageScreen(onOpenPricing = { nav.open(Routes.PRICING) }) }
            composable(Routes.PRICING) { dev.agentsoul.mobile.ui.usage.PricingScreen() }
            composable(Routes.REMOTE) {
                RemoteConnectScreen(
                    // 从对话页过来的（切换开关、远程对话页的「去连接」），连上就回对话页；从设置进来的留在这页看状态和能力
                    onConnected = { if (nav.previousBackStackEntry?.destination?.route == Routes.CHAT) nav.popBackStack() },
                    onOpenPairing = { nav.open(Routes.DESKTOP_LINK) },
                )
            }
        }
    }
}

private fun NavHostController.open(route: String) = navigate(route) { launchSingleTop = true }

/** 阅读页：对话（含电脑上的灵魂）、记忆、事件。灵境和设置（含各二级页）保持全画幅背景。 */
fun isReadingRoute(route: String?): Boolean = route == null || route == Routes.CHAT || route == Routes.DESKTOP_CHAT ||
    route == Routes.MEMORY || route == Routes.EVENTS

/** v4.3 顶栏常驻紧凑三态连接胶囊：局域网直连（PC主库在线）/ 公网隧道（PC主库在线）/ 离线独立（本机记忆）。 */
@Composable
private fun ConnectionTriStatePillBar(
    triState: dev.agentsoul.mobile.ui.desktop.ConnectionTriState,
    autoSync: dev.agentsoul.mobile.engine.AutoSyncSnapshot,
    onOpenLink: () -> Unit,
    onRefresh: () -> Unit,
) {
    val p = Soul.palette
    val dotColor = when (triState) {
        dev.agentsoul.mobile.ui.desktop.ConnectionTriState.LAN_ONLINE -> p.ok
        dev.agentsoul.mobile.ui.desktop.ConnectionTriState.TUNNEL_ONLINE -> p.accentPrimary
        dev.agentsoul.mobile.ui.desktop.ConnectionTriState.OFFLINE_LOCAL -> p.textMuted
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(p.surface1.copy(alpha = 0.92f))
            .padding(horizontal = 12.dp, vertical = 6.dp)
            .testTag("tri_state_bar"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier
                .clip(RoundedCornerShape(999.dp))
                .background(dotColor.copy(alpha = 0.14f))
                .clickable(onClick = onOpenLink)
                .padding(horizontal = 10.dp, vertical = 4.dp)
                .testTag("tri_state_pill"),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            dev.agentsoul.mobile.ui.components.Dot(dotColor)
            Text(
                triState.detailLabel,
                style = Soul.type.micro.copy(color = p.textPrimary),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Box(Modifier.weight(1f))
        Text(
            autoSync.shortLabel(),
            style = Soul.type.micro.copy(color = if (autoSync.isEpochChanged) p.err else p.textMuted),
            maxLines = 1,
            modifier = Modifier
                .clip(RoundedCornerShape(999.dp))
                .clickable(onClick = onRefresh)
                .padding(horizontal = 8.dp, vertical = 3.dp)
                .testTag("tri_state_sync_status"),
        )
    }
}
