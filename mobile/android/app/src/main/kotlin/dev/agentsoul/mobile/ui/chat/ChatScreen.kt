package dev.agentsoul.mobile.ui.chat

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.rememberDrawerState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.AskAnswer
import dev.agentsoul.mobile.core.FrameView
import dev.agentsoul.mobile.core.InterruptAction
import dev.agentsoul.mobile.core.InterruptKind
import dev.agentsoul.mobile.core.SessionSummary
import dev.agentsoul.mobile.core.TurnState
import dev.agentsoul.mobile.engine.TurnUiState
import dev.agentsoul.mobile.ui.components.Dot
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.ionPanel
import dev.agentsoul.mobile.ui.theme.SoulThemeId
import androidx.compose.ui.focus.onFocusChanged
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.components.leftBar
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.blockShape
import dev.agentsoul.mobile.ui.theme.mix
import dev.agentsoul.mobile.ui.theme.motionPulse
import kotlinx.coroutines.launch

/**
 * 对话页（电脑端 workspace/：左栏会话 → 手机上的左侧抽屉；中栏消息流和输入框）。
 * 回合语义不变：一个会话同时只有一个回合，回合进行中再发就是插话（UI-CONTRACT §3.1 第 8 条）。
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatScreen(
    modifier: Modifier = Modifier,
    vm: ChatViewModel = viewModel(),
    onOpenModels: () -> Unit = {},
    onOpenDesktop: () -> Unit = {},
    onOpenRemote: () -> Unit = {},
) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val turn by vm.turn.collectAsStateWithLifecycle()
    var input by rememberSaveable { mutableStateOf("") }
    var askedNotif by rememberSaveable { mutableStateOf(false) }
    val notifLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(6)) { uris -> if (uris.isNotEmpty()) vm.attach(uris) }
    val running = turn?.let { it.finished == null } == true
    var manage by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf<String?>(null) }
    var lightbox by remember { mutableStateOf<Pair<FrameView, Int>?>(null) }
    var inspector by remember { mutableStateOf(false) }
    var fullText by remember { mutableStateOf<ULong?>(null) }
    // 主动想起的线索卡点开：门牌原文抽屉（门牌、抽屉标题）
    var recallPtr by rememberSaveable { mutableStateOf<String?>(null) }
    var recallTitle by rememberSaveable { mutableStateOf<String?>(null) }
    val sessionStore = SessionPrefs.get(androidx.compose.ui.platform.LocalContext.current)
    val sessionMeta by sessionStore.state.collectAsStateWithLifecycle()
    // 本轮步数上限（A32）：全局一份，存本机
    val stepCap by sessionStore.stepCap.collectAsStateWithLifecycle()
    // 会话级模型弹层（A31）
    var modelSheet by remember { mutableStateOf(false) }
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    val p = Soul.palette
    val appCtx = androidx.compose.ui.platform.LocalContext.current.applicationContext as? dev.agentsoul.mobile.AgentSoulApp
    val federatedEnabled by dev.agentsoul.mobile.ui.desktop.DesktopLinkState.federatedEnabled.collectAsStateWithLifecycle()
    val autoSync by dev.agentsoul.mobile.engine.AutoSyncState.snapshot.collectAsStateWithLifecycle()
    val triState by dev.agentsoul.mobile.ui.desktop.DesktopLinkState.triState.collectAsStateWithLifecycle()
    // 折叠屏展开态左侧栏页签：0 = 会话列表，1 = 联邦记忆快查
    var foldSideTab by rememberSaveable { mutableStateOf(0) }
    // 每次回到对话页都刷新一次：在供应商页选了模型、在别处改了东西，横幅和会话列表要跟上
    LaunchedEffect(Unit) { vm.refresh() }
    val quote: (String) -> Unit = { t -> input = "> " + t.replace('\n', ' ').take(120) + "\n" + input }
    // 发送失败：把原文还回输入框（用户已经又打了字就不覆盖）
    LaunchedEffect(ui.restoreInput) {
        ui.restoreInput?.let { if (input.isBlank()) input = it }
        if (ui.restoreInput != null) vm.consumeRestoreInput()
    }

    val toggleFederated: () -> Unit = {
        scope.launch(kotlinx.coroutines.Dispatchers.IO) {
            runCatching {
                val next = dev.agentsoul.mobile.ui.desktop.DesktopLinkState.api.setFederatedRecallEnabled(!federatedEnabled)
                dev.agentsoul.mobile.ui.desktop.DesktopLinkState.publishFederated(next)
                dev.agentsoul.mobile.ui.components.Toasts.show(if (next) "已开启：本机+电脑主库记忆联邦" else "已切回：仅手机本机记忆")
            }
        }
    }
    val pushSyncNow: () -> Unit = {
        appCtx?.let { app ->
            scope.launch(kotlinx.coroutines.Dispatchers.IO) {
                val rep = dev.agentsoul.mobile.engine.AutoSyncState.runOnce(app)
                val msg = when (rep?.status) {
                    "pushed" -> "已上行 ${rep.pushed} 条新增记忆至电脑主库"
                    "no_changes" -> "暂无新增记忆，已与电脑主库对齐"
                    "epoch_changed" -> "电脑端账本纪元已变，请先在电脑 /pairing 重置纪元"
                    else -> "当前离线或未配对，手机保持独立运行"
                }
                dev.agentsoul.mobile.ui.components.Toasts.show(msg, ok = rep?.status == "pushed" || rep?.status == "no_changes")
            }
        }
    }

    val mainChatBody: @Composable (Boolean) -> Unit = { expandedFold ->
        Column(Modifier.fillMaxSize().imePadding()) {
            val title = (ui.sessions + ui.archived).firstOrNull { it.sessionId == ui.current }?.let { sessionMeta.title(it) } ?: "新对话空间"
            val isArchived = ui.archived.any { it.sessionId == ui.current }
            ChatTopBar(
                title = title,
                turn = turn,
                onMenu = { if (!expandedFold) scope.launch { drawer.open() } },
                onNew = { vm.newSession() },
                onManage = { manage = true },
                manageEnabled = ui.current != null,
                onInspector = { inspector = true },
            )
            if (isArchived) ArchivedBanner(onRestore = { ui.current?.let { vm.restore(it) } })
            ui.readiness?.let { r ->
                // 这个会话单独选了模型（A31）时，全局没配好不影响它
                if (!r.ready && ui.sessionModel == null) {
                    NoticeCard(
                        "还不能对话",
                        "${r.reason ?: "模型没配好"}。到「设置 → 供应商与密钥」填 Key，或选本机 Ollama 之类免 key 的服务。",
                        NoticeKind.Warn,
                    ) { TextButton(onClick = onOpenModels) { Text("去设置") } }
                }
            }
            ui.pending?.let { pend ->
                NoticeCard(
                    if (pend.kind == InterruptKind.UNCONFIRMED) "上一次请求发出后结果不明（不会自动重发）" else "上一个回合被中断了（不会自动重发）",
                    pend.detail,
                    NoticeKind.Warn,
                    Modifier.testTag("resume_banner"),
                ) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = { vm.resolve(InterruptAction.RESUME) }, modifier = Modifier.testTag("resume_button")) { Text("续跑") }
                        OutlinedButton(onClick = { vm.resolve(InterruptAction.ABANDON) }, modifier = Modifier.testTag("abandon_button")) { Text("放弃") }
                    }
                }
            }

            // 伴随灵境（D17，ui/stage/CompanionStage.kt）：横幅之下、消息列表之上的一条，能展开 / 全屏，外观里能关
            dev.agentsoul.mobile.ui.stage.CompanionStage()
            Box(Modifier.weight(1f).fillMaxWidth()) {
                MessageList(
                    ui, turn, onImage = { f, i -> lightbox = f to i }, onLoadEarlier = { vm.loadEarlier() }, onQuote = quote, onQuick = { vm.send(it) }, onFullText = { fullText = it },
                    // 步数到顶横幅（A33）放在对话末尾；归档会话只读，不给
                    stepLimit = ui.stepLimit?.takeIf { it.sessionId == ui.current && !isArchived },
                    stepLimitEnabled = !ui.compacting && !running,
                    onContinue = { vm.continueAfterLimit(it) },
                    onDismissLimit = { vm.dismissStepLimit() },
                    onJumped = { vm.consumeJump() },
                    // 主动想起的线索卡（FFI 17）：来源写本机看到的会话名，点开看门牌原文
                    sessionTitleOf = { sid -> (ui.sessions + ui.archived).firstOrNull { it.sessionId == sid }?.let { sessionMeta.title(it) } },
                    onOpenRecall = { ptr, t ->
                        recallTitle = t
                        recallPtr = ptr
                    },
                )
            }

            ui.error?.let { e ->
                Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(e, color = p.err, modifier = Modifier.weight(1f).testTag("chat_error"), style = Soul.type.caption.copy(color = p.err))
                    TextButton(onClick = { vm.dismissError() }) { Text("知道了") }
                }
            }
            // 焦点胶囊：回合进行中显示在输入框上方（电脑端 workspace/mod.rs:4068-4091）
            turn?.takeIf { it.finished == null }?.let { FocusCapsule(it) }
            // ask_user：内联「待你拍板」卡，钉在输入框上方（电脑端 tool_group.rs:541-662）
            turn?.pendingAsk?.let { ask -> AskCard(ask, onAnswer = { vm.answer(ask.askId, it) }) }
            if (isArchived) {
                // 归档会话只读：输入框换成只读提示（电脑端 composer.rs:533-538）
                Text(
                    "只读归档会话：恢复后才能发消息。",
                    style = Soul.type.caption,
                    modifier = Modifier.fillMaxWidth().padding(16.dp).testTag("archived_readonly"),
                )
            } else {
                QueueStrip(
                    queue = ui.queue.filter { it.sessionId == ui.current },
                    held = ui.queueHeld,
                    running = running,
                    onRemove = { vm.removeQueued(it) },
                    onClear = { vm.clearQueue() },
                    onSendHead = { vm.sendQueuedHead() },
                )
                // 单手竖屏拇指可达快捷胶囊栏（联邦记忆 / 远程电脑灵魂 / 立即同步上行）
                PortraitQuickBar(
                    federatedEnabled = federatedEnabled,
                    triState = triState,
                    autoSync = autoSync,
                    onToggleFederated = toggleFederated,
                    onOpenRemote = onOpenRemote,
                    onSyncNow = pushSyncNow,
                )
                // 视觉门禁：当前模型没开图片识别时，贴图入口置灰；点了或已经选了图就给去设置的入口（UI-CONTRACT §1.10）
                val noVision = ui.profile?.supportsVision == false
                var showGate by remember { mutableStateOf(false) }
                if (noVision && (showGate || ui.images.isNotEmpty())) {
                    dev.agentsoul.mobile.ui.harness.VisionGateStrip(ui.profile?.name ?: "当前模型", onOpenSettings = onOpenModels)
                }
                // 肺活量：输入框正上方（电脑端 composer.rs:350-356：有窗口才显示）
                ui.vitals?.let { v -> if (v.windowTokens > 0uL) dev.agentsoul.mobile.ui.harness.LungBar(v, compacting = ui.compacting, busy = running, onCompact = { vm.compact(it) }) }
                Composer(
                    input = input,
                    onInput = { input = it },
                    running = running,
                    images = ui.images,
                    // 会话单独选了模型显示「会话：」，否则「全局：」；全局也没配好就是 null（chip 显示「模型没配好」）
                    model = ui.sessionModel?.let { "会话：${it.model}" } ?: ui.readiness?.let { if (it.ready) "全局：${it.model}" else null },
                    onRemoveImage = { vm.removeImage(it) },
                    visionOff = noVision,
                    onPick = {
                        if (noVision) showGate = true
                        else picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                    },
                    onStop = { vm.stop() },
                    onModelChip = { if (ui.current != null) modelSheet = true else onOpenModels() },
                    stepCap = stepCap,
                    onStepCap = { sessionStore.setStepCap(it) },
                    onQueue = {
                        vm.enqueue(input)
                        input = ""
                    },
                    onSend = {
                        if (!askedNotif && Build.VERSION.SDK_INT >= 33) {
                            // 第一次发起回合时申请通知权限；拒绝也不影响回合，只是通知栏看不到
                            askedNotif = true
                            notifLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                        }
                        vm.send(input)
                        input = ""
                    },
                    // 换气期间对同一会话开回合会报 Busy：发送置忙
                    canSend = !ui.compacting && (input.isNotBlank() || (ui.images.isNotEmpty() && !running)),
                    finishing = turn?.let { it.finished == null && it.state == dev.agentsoul.mobile.core.TurnState.Finishing } == true,
                )
            }
        }
    }

    // Samsung Galaxy Z Fold5 折叠屏展开态（maxWidth >= 600.dp）自适应双栏布局；窄屏外屏保持单手竖屏抽屉布局
    BoxWithConstraints(modifier.fillMaxSize()) {
        val isExpandedFold = maxWidth >= 600.dp
        if (isExpandedFold) {
            Row(Modifier.fillMaxSize().testTag("fold_dual_pane")) {
                Column(
                    Modifier
                        .width(280.dp)
                        .fillMaxHeight()
                        .background(p.surface1.copy(alpha = 0.94f))
                        .border(0.5.dp, p.hairline)
                        .testTag("fold_side_pane"),
                ) {
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        SoulChip(
                            "会话列表",
                            selected = foldSideTab == 0,
                            onClick = { foldSideTab = 0 },
                            modifier = Modifier.weight(1f).testTag("fold_tab_sessions"),
                        )
                        SoulChip(
                            "联邦记忆",
                            selected = foldSideTab == 1,
                            onClick = { foldSideTab = 1 },
                            modifier = Modifier.weight(1f).testTag("fold_tab_federated"),
                        )
                    }
                    Box(Modifier.weight(1f).fillMaxWidth()) {
                        if (foldSideTab == 0) {
                            SessionDrawer(
                                sessions = ui.sessions,
                                archived = ui.archived,
                                current = ui.current,
                                onNew = { vm.newSession() },
                                onSelect = { sid -> vm.select(sid) },
                                onArchive = { vm.archive(it) },
                                onRestore = { vm.restore(it) },
                                onDelete = { confirmDelete = it },
                                onOpenDesktop = onOpenDesktop,
                                onSearchBody = { vm.searchBody(it) },
                                onOpenHit = { sid, seq -> vm.openAt(sid, seq) },
                            )
                        } else {
                            dev.agentsoul.mobile.ui.echo.EchoSearchPanel(
                                ledgerName = ui.ledgerName,
                                currentSessionId = ui.current,
                                onOpenSession = { sid, seq -> vm.openAt(sid, seq) },
                            )
                        }
                    }
                }
                Box(Modifier.weight(1f).fillMaxHeight()) {
                    mainChatBody(true)
                }
            }
        } else {
            ModalNavigationDrawer(
                drawerState = drawer,
                drawerContent = {
                    ModalDrawerSheet(drawerContainerColor = p.surface1, modifier = Modifier.width(300.dp)) {
                        SessionDrawer(
                            sessions = ui.sessions,
                            archived = ui.archived,
                            current = ui.current,
                            onNew = {
                                vm.newSession()
                                scope.launch { drawer.close() }
                            },
                            onSelect = { sid ->
                                vm.select(sid)
                                scope.launch { drawer.close() }
                            },
                            onArchive = { vm.archive(it) },
                            onRestore = { vm.restore(it) },
                            onDelete = { confirmDelete = it },
                            onOpenDesktop = {
                                scope.launch { drawer.close() }
                                onOpenDesktop()
                            },
                            onSearchBody = { vm.searchBody(it) },
                            onOpenHit = { sid, seq ->
                                vm.openAt(sid, seq)
                                scope.launch { drawer.close() }
                            },
                        )
                    }
                },
            ) {
                mainChatBody(false)
            }
        }
    }

    fullText?.let { seq -> ui.current?.let { sid -> ToolFullTextDialog(sid, seq, vm, onClose = { fullText = null }) } }

    // 主动想起的线索：门牌原文抽屉。「到对话里看」就在对话页里跳过去；对话页跳不到账本页，不给「到账本看」
    recallPtr?.let { ptr ->
        dev.agentsoul.mobile.ui.echo.EchoOpenSheet(
            ptr = ptr,
            onDismiss = {
                recallPtr = null
                recallTitle = null
            },
            title = recallTitle,
            ledgerName = ui.ledgerName,
            onOpenSession = { sid, seq -> vm.openAt(sid, seq) },
        )
    }

    // 会话级模型（A31）：点输入框下面的模型 chip 打开
    if (modelSheet) {
        ui.current?.let { sid ->
            SessionModelSheet(
                sid = sid,
                current = ui.sessionModel,
                global = ui.readiness,
                running = running,
                vm = vm,
                onManage = onOpenModels,
                onDismiss = { modelSheet = false },
            )
        }
    }

    // 检查器（电脑端右侧检查器 right_inspector.rs → 手机上是底部弹层）：媒体、遥测
    if (inspector) {
        val sheet = rememberModalBottomSheetState()
        var stats by remember { mutableStateOf<dev.agentsoul.mobile.core.ContextStats?>(null) }
        LaunchedEffect(ui.current) { stats = ui.current?.let { vm.stats(it) } }
        ModalBottomSheet(onDismissRequest = { inspector = false }, sheetState = sheet, containerColor = p.surface1) {
            InspectorContent(ui.frames, stats, turn?.usage ?: ui.lastUsage, onImage = { f, i -> lightbox = f to i })
        }
    }

    if (manage) {
        val sid = ui.current
        AlertDialog(
            onDismissRequest = { manage = false },
            title = { Text("这个会话") },
            text = { Text("归档：收进归档区，随时能恢复。删除：连同全部对话原文一起删掉，不能恢复（账本里写过的不会删，账本只追加）。") },
            confirmButton = {
                TextButton(onClick = { manage = false; sid?.let { vm.archive(it) } }, modifier = Modifier.testTag("chat_archive")) { Text("归档") }
            },
            dismissButton = {
                TextButton(onClick = { manage = false; confirmDelete = sid }) { Text("删除…") }
            },
        )
    }

    confirmDelete?.let { sid ->
        val title = (ui.sessions + ui.archived).firstOrNull { it.sessionId == sid }?.let { sessionMeta.title(it) } ?: sid.takeLast(6)
        var typed by remember(sid) { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { confirmDelete = null },
            title = { Text("删除「$title」？") },
            text = {
                Column {
                    Text("删掉就找不回来了。请输入会话名「$title」确认。")
                    OutlinedTextField(value = typed, onValueChange = { typed = it }, modifier = Modifier.testTag("delete_confirm_text"))
                }
            },
            confirmButton = {
                Button(onClick = {
                    confirmDelete = null
                    vm.delete(sid)
                    sessionStore.forget(sid)
                }, enabled = typed.trim() == title, modifier = Modifier.testTag("delete_confirm")) { Text("删除") }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = null }) { Text("算了") } },
        )
    }

    lightbox?.let { (f, i) ->
        var bmp by remember(f.seq, i) { mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null) }
        LaunchedEffect(f.seq, i) {
            val img = ui.current?.let { vm.image(it, f.seq, i.toUInt()) }
            // 原图解码放到后台线程
            bmp = img?.let {
                kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
                    // 按屏幕尺寸采样解码（长边不超过约 2048），大图不按原分辨率进内存
                    val o = android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
                    android.graphics.BitmapFactory.decodeByteArray(it.bytes, 0, it.bytes.size, o)
                    var s = 1
                    while (maxOf(o.outWidth, o.outHeight) / (s * 2) >= 2048) s *= 2
                    android.graphics.BitmapFactory.decodeByteArray(it.bytes, 0, it.bytes.size, android.graphics.BitmapFactory.Options().apply { inSampleSize = s })?.asImageBitmap()
                }
            }
        }
        AlertDialog(
            onDismissRequest = { lightbox = null },
            title = { Text("第 ${i + 1} 张") },
            text = { bmp?.let { Image(bitmap = it, contentDescription = "图片原图", modifier = Modifier.fillMaxWidth()) } ?: Text("读取中……") },
            confirmButton = { TextButton(onClick = { lightbox = null }) { Text("关闭") } },
        )
    }

    // 审批保持阻断式确认（有意不改成内联卡，UI-CONTRACT §3.1 第 1 条）
    turn?.pendingApproval?.let { req ->
        AlertDialog(
            onDismissRequest = { },
            title = { Text("需要你批准（${req.level.name}）") },
            text = {
                Column {
                    Text("工具：${req.tool}")
                    Text(req.argsPreview, fontFamily = FontFamily.Monospace, style = Soul.type.caption)
                    Text("${req.expiresInSec} 秒内有效；批准一次只对这一次调用有效。", style = Soul.type.caption)
                }
            },
            confirmButton = { Button(onClick = { vm.approve(req.requestId, true) }, modifier = Modifier.testTag("approve_button")) { Text("批准") } },
            dismissButton = { OutlinedButton(onClick = { vm.approve(req.requestId, false) }, modifier = Modifier.testTag("deny_button")) { Text("拒绝") } },
        )
    }
}

/** 单手竖屏拇指区紧凑快捷胶囊栏：联邦记忆开关 / 远程电脑灵魂 / 立即上行同步。 */
@Composable
private fun PortraitQuickBar(
    federatedEnabled: Boolean,
    triState: dev.agentsoul.mobile.ui.desktop.ConnectionTriState,
    autoSync: dev.agentsoul.mobile.engine.AutoSyncSnapshot,
    onToggleFederated: () -> Unit,
    onOpenRemote: () -> Unit,
    onSyncNow: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState())
            .padding(horizontal = 10.dp, vertical = 4.dp)
            .testTag("portrait_quick_bar"),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        SoulChip(
            if (federatedEnabled) "联邦记忆：开" else "联邦记忆：仅本机",
            selected = federatedEnabled && triState != dev.agentsoul.mobile.ui.desktop.ConnectionTriState.OFFLINE_LOCAL,
            onClick = onToggleFederated,
            modifier = Modifier.testTag("quick_federated_toggle"),
        )
        SoulChip(
            "远程电脑灵魂",
            selected = false,
            onClick = onOpenRemote,
            modifier = Modifier.testTag("quick_remote_soul"),
        )
        SoulChip(
            if (autoSync.running) "同步中…" else "立即同步 · ${autoSync.shortLabel()}",
            selected = autoSync.status == "pushed",
            enabled = !autoSync.running,
            onClick = onSyncNow,
            modifier = Modifier.testTag("quick_sync_now"),
        )
    }
}

/** 回合状态的一句话（也用作顶栏徽章）。 */
private fun stateLabel(s: TurnState?): String = when (s) {
    is TurnState.Requesting -> "第 ${s.step} 步：请求中"
    is TurnState.Streaming -> "第 ${s.step} 步：输出中"
    is TurnState.RunningTool -> "第 ${s.step} 步：执行 ${s.tool}"
    is TurnState.WaitingUser -> "等你回答"
    is TurnState.WaitingApproval -> "等你批准"
    TurnState.Finishing -> "收尾"
    TurnState.Queued, null -> "排队"
}

/** 顶栏：菜单（会话抽屉）、标题和回合步数徽章、新会话、管理（电脑端 workspace/mod.rs:3664-3742）。 */
@Composable
private fun ChatTopBar(title: String, turn: TurnUiState?, onMenu: () -> Unit, onNew: () -> Unit, onManage: () -> Unit, manageEnabled: Boolean, onInspector: () -> Unit) {
    val p = Soul.palette
    Column {
        Row(Modifier.fillMaxWidth().background(p.surface1).padding(horizontal = 4.dp, vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = onMenu, modifier = Modifier.testTag("chat_drawer")) { Icon(SoulIcons.Menu, contentDescription = "会话列表", tint = p.textSecondary) }
            Column(Modifier.weight(1f)) {
                Text(title, style = Soul.type.subtitle, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.testTag("chat_title"))
                if (turn != null && turn.finished == null) {
                    Text(stateLabel(turn.state), style = Soul.type.micro.copy(color = p.ok, fontFamily = FontFamily.Monospace))
                }
            }
            IconButton(onClick = onInspector, modifier = Modifier.testTag("chat_inspector")) { Icon(SoulIcons.Inspector, contentDescription = "检查器", tint = p.textSecondary) }
            IconButton(onClick = onNew, modifier = Modifier.testTag("chat_new_session")) { Icon(SoulIcons.Plus, contentDescription = "新会话", tint = p.accentPrimary) }
            TextButton(onClick = onManage, enabled = manageEnabled, modifier = Modifier.testTag("chat_manage")) { Text("管理") }
        }
        // 本机灵魂 / 远程灵魂的显式切换（UI-CONTRACT §1.18 H）：第一行已经放满，单独一窄行，不挤标题和按钮
        // 只在记过远程地址（连上过一次）或已在远程模式时出现：没用过远程灵魂的人不需要它，也不占对话页的高度
        val remotePrefs = dev.agentsoul.mobile.ui.remote.RemoteSoulStore.get(androidx.compose.ui.platform.LocalContext.current).prefs
        val hasRemote by remotePrefs.hasEndpoint.collectAsStateWithLifecycle()
        val remoteMode by remotePrefs.remoteMode.collectAsStateWithLifecycle()
        if (hasRemote || remoteMode) {
            Box(Modifier.fillMaxWidth().background(p.surface1).padding(start = 12.dp, end = 12.dp, bottom = 4.dp)) { dev.agentsoul.mobile.ui.remote.SoulModeSwitch() }
        }
        Box(Modifier.fillMaxWidth().height(if (p.isEditorial) 0.65.dp else 1.dp).background(p.hairline))
    }
}

@Composable
private fun MessageList(
    ui: ChatUi,
    turn: TurnUiState?,
    onImage: (FrameView, Int) -> Unit,
    onLoadEarlier: () -> Unit,
    onQuote: (String) -> Unit,
    onQuick: (String) -> Unit,
    onFullText: (ULong) -> Unit,
    /** 上一轮步数到顶（A33）：对话末尾给「继续执行」横幅；null 不显示。 */
    stepLimit: StepLimitHit? = null,
    stepLimitEnabled: Boolean = true,
    onContinue: (UInt) -> Unit = {},
    onDismissLimit: () -> Unit = {},
    /** 检索跳转（[ChatUi.jumpTo]）滚过去了。 */
    onJumped: () -> Unit = {},
    /** 会话 id → 显示的标题（本机改过名的用本机的）：线索卡的来源用。 */
    sessionTitleOf: (String) -> String? = { null },
    /** 点了一张线索卡：门牌、抽屉标题。 */
    onOpenRecall: (ptr: String, title: String?) -> Unit = { _, _ -> },
) {
    val p = Soul.palette
    val listState = rememberLazyListState()
    val items = remember(ui.frames) { groupFrames(ui.frames) }
    val live = turn?.takeIf { it.finished == null }
    // 主动想起的线索（FFI 17，不落帧）：挂在这一轮的用户消息下面、回复上面；还没对上号时先放在进行中的回合最上面
    val recallMarks = ui.current?.let { ui.recalls[it] }.orEmpty()
    val placed = remember(recallMarks, ui.frames, live?.turnId) { placeRecalls(recallMarks, ui.frames, live?.turnId) }
    val recallCard: @Composable (RecallMark) -> Unit = { m ->
        val title = m.recall.sessionId?.let(sessionTitleOf)
        RecallCard(m.recall, ui.ledgerName, onOpen = { onOpenRecall(m.recall.ptr, recallSheetTitle(m.recall, title)) }, sessionTitle = title)
    }
    val total = items.size + (if (ui.hasMore) 1 else 0) + (if (live != null) 1 else 0) + (if (stepLimit != null) 1 else 0)
    // 在底部附近（48dp 内）就跟着新内容走；用户往上翻了就不再强制滚动（电脑端 workspace/mod.rs:4032-4039）
    val atBottom by remember {
        derivedStateOf {
            val info = listState.layoutInfo
            val last = info.visibleItemsInfo.lastOrNull()
            last == null || (last.index >= info.totalItemsCount - 1 && last.offset + last.size <= info.viewportEndOffset + 120)
        }
    }
    var stick by remember { mutableStateOf(true) }
    LaunchedEffect(atBottom, listState.isScrollInProgress) {
        if (listState.isScrollInProgress) stick = atBottom else if (atBottom) stick = true
    }
    // 新来一张线索卡也算新内容：停在底部就跟到底，往上翻着就不动
    LaunchedEffect(total, live?.text?.length, live?.tools?.size, live?.reasoning?.length, ui.current, recallMarks.size) {
        // 检索点进来时由下面的跳转来滚，这里不抢
        if (stick && total > 0 && ui.jumpTo == null) listState.scrollToEnd(total)
    }
    // 检索跳转（F02）：滚到命中的那一帧；那一帧本身不显示就滚到它后面最近的一项；还在更早的页里就滚到最上面「加载更早」那里
    var flash by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(ui.jumpTo, items) {
        val target = ui.jumpTo ?: return@LaunchedEffect
        stick = false
        val firstSeq = ui.frames.firstOrNull()?.seq
        val idx = items.indexOfFirst { it.lastSeq() >= target }
        when {
            ui.hasMore && firstSeq != null && firstSeq > target -> listState.scrollToItem(0)
            idx >= 0 -> {
                listState.scrollToItem(idx + if (ui.hasMore) 1 else 0)
                flash = items[idx].key
            }
            total > 0 -> listState.scrollToEnd(total)
        }
        onJumped()
    }
    // 跳到的那一项淡淡地标一下，一会儿就消掉
    LaunchedEffect(flash) {
        if (flash != null) {
            kotlinx.coroutines.delay(1800)
            flash = null
        }
    }
    // 工具组的展开状态提到列表外面：回合进行中工具组在「live」那一项里（key 是 live-<turnId>），收尾后换成落盘的
    // ChatItem.Tools（key 是帧号），两处不是同一个组合位置。用户在回合中展开过的那一组，收尾后落盘的那一组接着展开，
    // 不会自己收回去。
    val toolOpen = remember { androidx.compose.runtime.mutableStateMapOf<String, Boolean>() }
    val toolKeys = items.filterIsInstance<ChatItem.Tools>().map { it.key }
    val liveToolKey = live?.takeIf { it.tools.isNotEmpty() }?.let { "live-${it.turnId}" }
    // 活回合开始时已经有的落盘工具组；收尾后新出现的那一组，就是这一轮的
    var toolKeysBeforeLive by remember { mutableStateOf<Set<String>>(emptySet()) }
    // 活回合那一组展开着、回合已经收尾：等落盘的那一组出现再展开
    var carryToolOpen by remember { mutableStateOf(false) }
    var lastLiveToolKey by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(liveToolKey) {
        val prev = lastLiveToolKey
        if (liveToolKey != null && prev == null) toolKeysBeforeLive = toolKeys.toSet()
        if (prev != null && prev != liveToolKey && toolOpen[prev] == true) carryToolOpen = true
        lastLiveToolKey = liveToolKey
    }
    LaunchedEffect(carryToolOpen, toolKeys) {
        if (!carryToolOpen) return@LaunchedEffect
        toolKeys.lastOrNull { it !in toolKeysBeforeLive }?.let { k ->
            toolOpen[k] = true
            carryToolOpen = false
        }
    }
    val scope = rememberCoroutineScope()
    Box(Modifier.fillMaxSize()) {
        LazyColumn(Modifier.fillMaxSize().testTag("chat_list"), state = listState) {
            if (ui.hasMore) {
                item(key = "earlier") {
                    Box(Modifier.fillMaxWidth().padding(8.dp), contentAlignment = Alignment.Center) {
                        SoulChip("加载更早的历史（当前 ${ui.frames.size} 帧）", selected = false, onClick = onLoadEarlier, modifier = Modifier.testTag("chat_load_earlier"))
                    }
                }
            }
            items(items, key = { it.key }) { item ->
                Box(if (item.key == flash) Modifier.fillMaxWidth().background(p.accentPrimary.copy(alpha = 0.10f)).testTag("chat_jump_target") else Modifier) {
                    when (item) {
                        is ChatItem.Tools -> ToolGroup(item.key, item.calls, onFullText = onFullText, open = toolOpen[item.key] ?: false, onOpenChange = { toolOpen[item.key] = it })
                        is ChatItem.Single -> {
                            val recalls = placed.under[item.frame.seq]
                            if (recalls == null) {
                                FrameRow(item.frame, onImage, onQuote)
                            } else {
                                // 和这条用户消息放在同一项里：列表项数不变，检索跳转、滚到底的下标都不受影响
                                Column(Modifier.fillMaxWidth()) {
                                    FrameRow(item.frame, onImage, onQuote)
                                    recalls.forEach { recallCard(it) }
                                }
                            }
                        }
                    }
                }
            }
            live?.let { t ->
                item(key = "live") {
                    Column(Modifier.fillMaxWidth().testTag("live_turn")) {
                        placed.live.forEach { recallCard(it) }
                        if (t.tools.isNotEmpty()) {
                            val k = "live-${t.turnId}"
                            ToolGroup(k, liveCalls(t.tools), open = toolOpen[k] ?: false, onOpenChange = { toolOpen[k] = it })
                        }
                        AssistantBlock(text = t.text, streaming = true, time = null, reasoning = t.reasoning)
                    }
                }
            }
            stepLimit?.let { hit ->
                item(key = "step-limit") {
                    StepLimitBanner(hit, enabled = stepLimitEnabled, onContinue = onContinue, onDismiss = onDismissLimit)
                }
            }
            if (items.isEmpty() && live == null && !ui.hasMore && stepLimit == null) {
                item(key = "empty") {
                    // 会话单独选了模型（A31）也算能对话
                    EmptyHero(p.id.displayName, ready = (ui.readiness?.ready == true || ui.sessionModel != null) && ui.archived.none { it.sessionId == ui.current }, onQuick = onQuick)
                }
            }
        }
        if (!atBottom && total > 0) {
            SoulChip(
                "回到底部",
                selected = true,
                onClick = {
                    stick = true
                    scope.launch { listState.scrollToEnd(total) }
                },
                modifier = Modifier.align(Alignment.BottomEnd).padding(12.dp).testTag("chat_to_bottom"),
            )
        }
    }
}

@Composable
private fun FrameRow(f: FrameView, onImage: (FrameView, Int) -> Unit, onQuote: (String) -> Unit) {
    val time = hm(f.t)
    when (f.kind) {
        "user" -> UserBubble(f.text, steer = f.steer, time = time, onQuote = onQuote) {
            if (f.images > 0u) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    repeat(f.images.toInt()) { i -> SoulChip("图 ${i + 1}", selected = false, onClick = { onImage(f, i) }) }
                }
            }
        }
        // 历史帧的思考（FFI 17）：和进行中回合一样折叠显示；同一轮各步的思考由 groupFrames 攒到这条回复上
        "assistant" -> AssistantBlock(text = f.text, streaming = false, time = time, reasoning = f.reasoning.orEmpty(), onQuote = onQuote)
        "error" -> NoticeCard("出错了", f.text, NoticeKind.Error)
        "summary" -> CheckpointCard(f)
        "event" -> NoticeCard(
            when (f.subKind) {
                "step-limit" -> "步数到了本轮上限"
                "loop-repeat-break" -> "检测到重复调用，已熔断"
                "huanqi-native-compact" -> "上下文换气整理"
                "huanqi-break" -> "已触发换气熔断"
                else -> f.subKind ?: "事件"
            },
            f.text,
            when (f.subKind) {
                "huanqi-native-compact" -> NoticeKind.Info
                "huanqi-break" -> NoticeKind.Error
                else -> NoticeKind.Warn
            },
        )
        else -> Text(f.text, style = Soul.type.caption, modifier = Modifier.padding(horizontal = 12.dp))
    }
}

/**
 * 输入框：圆角玻璃容器（编辑类主题 4～5、切角主题 0），生成中描边换强调色；
 * 底部工具条：模型 chip（点开会话级模型弹层）、贴图、本轮步数，右侧发送 / 插话、停止（电脑端 workspace/composer.rs）。
 */
@Composable
private fun Composer(
    input: String,
    onInput: (String) -> Unit,
    running: Boolean,
    images: List<PendingImage>,
    /** chip 上的字（「会话：…」或「全局：…」）；null = 模型没配好。 */
    model: String?,
    onRemoveImage: (Int) -> Unit,
    visionOff: Boolean,
    onPick: () -> Unit,
    onStop: () -> Unit,
    onModelChip: () -> Unit,
    stepCap: StepCap,
    onStepCap: (StepCap) -> Unit,
    onQueue: () -> Unit,
    onSend: () -> Unit,
    canSend: Boolean,
    /** 回合在收尾：这时发送按「排队」处理（插话会被引擎丢掉）。 */
    finishing: Boolean = false,
) {
    val p = Soul.palette
    val shape = p.blockShape(15f)
    val ion = p.id == SoulThemeId.IonTide
    var editFocus by remember { mutableStateOf(false) }
    val ring = if (running && !ion) {
        val pulse by motionPulse(2.4f)
        p.accentPrimary.copy(alpha = 0.55f + 0.45f * pulse)
    } else p.hairline
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 10.dp, vertical = 8.dp)
            .then(
                if (ion) Modifier.ionPanel(
                    if (running) p.accentWarm else p.accentPrimary,
                    RoundedCornerShape(23.dp), focused = running || editFocus,
                ) else Modifier.clip(shape).background(p.bgGlassStrong)
                    .border(if (running) 1.2.dp else p.borderWidth.dp, ring, shape)
            )
            .padding(horizontal = 6.dp, vertical = 4.dp),
    ) {
        if (images.isNotEmpty()) {
            // 附件缩略图 58dp，右上角删除（电脑端 composer.rs:464-526）；发出时交给核心校验（最多 6 张、单张 4MB、合计 12MB）
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 8.dp, end = 8.dp, top = 6.dp).testTag("chat_attachments"),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                images.forEachIndexed { i, img -> Thumb(img, onRemove = { onRemoveImage(i) }) }
            }
        }
        TextField(
            value = input,
            onValueChange = onInput,
            modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).onFocusChanged { editFocus = it.hasFocus }.testTag("chat_input"),
            placeholder = { Text(if (running) "插话纠偏……" else "说点什么", style = Soul.type.body.copy(color = p.textMuted)) },
            textStyle = Soul.type.body,
            maxLines = 8,
            colors = TextFieldDefaults.colors(
                focusedContainerColor = Color.Transparent,
                unfocusedContainerColor = Color.Transparent,
                disabledContainerColor = Color.Transparent,
                focusedIndicatorColor = Color.Transparent,
                unfocusedIndicatorColor = Color.Transparent,
                cursorColor = p.accentPrimary,
            ),
        )
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            SoulChip(model ?: "模型没配好", selected = false, onClick = onModelChip, accent = if (model == null) p.warn else p.accentPrimary, modifier = Modifier.weight(1f, fill = false).testTag("chat_model_chip"))
            IconButton(onClick = onPick, enabled = !running, modifier = Modifier.testTag("chat_pick_image")) {
                Icon(SoulIcons.Image, contentDescription = if (visionOff) "贴图（当前模型没开图片识别）" else "贴图", tint = if (running || visionOff) p.textMuted.copy(alpha = 0.5f) else p.textSecondary)
            }
            // 本轮步数上限（A32）：发新消息时填 UserInput.maxSteps。回合在跑时发的是插话，用不上，收起来给停止、排队腾地方
            if (!running) StepCapPicker(stepCap, onPick = onStepCap)
            Spacer(Modifier.weight(1f))
            if (running) {
                TextButton(onClick = onStop, modifier = Modifier.testTag("chat_stop")) { Text("停止", color = p.err) }
                // 排队：只有用户明确点了才进队列（PARITY-PLAN 拍板 2）
                TextButton(onClick = onQueue, enabled = input.isNotBlank(), modifier = Modifier.testTag("chat_queue")) { Text("排队", color = if (input.isNotBlank()) p.accentSecondary else p.textMuted) }
            }
            Button(
                onClick = onSend,
                enabled = canSend,
                modifier = Modifier.testTag("chat_send"),
                colors = if (running) ButtonDefaults.buttonColors(containerColor = p.warn, contentColor = dev.agentsoul.mobile.ui.theme.contrastOn(p.warn)) else ButtonDefaults.buttonColors(),
            ) { Text(if (finishing) "排队" else if (running) "插话" else "发送") }
        }
    }
}

/**
 * 会话抽屉（电脑端左栏 left_rail.rs）：新会话、搜索、活跃 / 归档切换；置顶在前、其次星标、其余按最近更新；
 * 有置顶时分「置顶会话 / 最近会话」两段。长按行：置顶、星标、重命名、归档 / 恢复、删除。
 * 置顶、星标、重命名只存本地（[SessionPrefs]），和电脑端一样。
 * 搜索框输入 [BODY_MIN_CHARS] 个字起，标题匹配下面再列「正文里提到的」（F02，searchSessions，停 400ms 再查）。
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun SessionDrawer(
    sessions: List<SessionSummary>,
    archived: List<SessionSummary>,
    current: String?,
    onNew: () -> Unit,
    onSelect: (String) -> Unit,
    onArchive: (String) -> Unit,
    onRestore: (String) -> Unit,
    onDelete: (String) -> Unit,
    onOpenDesktop: () -> Unit = {},
    onSearchBody: suspend (String) -> BodySearch = { BodySearch(emptyList()) },
    /** 点了一条正文命中：会话 id、命中的帧号。 */
    onOpenHit: (String, ULong?) -> Unit = { sid, _ -> onSelect(sid) },
) {
    val p = Soul.palette
    val ctx = androidx.compose.ui.platform.LocalContext.current
    val store = remember { SessionPrefs.get(ctx) }
    val desktop by dev.agentsoul.mobile.ui.desktop.DesktopLinkState.status.collectAsStateWithLifecycle()
    val meta by store.state.collectAsStateWithLifecycle()
    var q by rememberSaveable { mutableStateOf("") }
    var showArchived by rememberSaveable { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<SessionSummary?>(null) }
    val list = SessionPrefs.order(
        (if (showArchived) archived else sessions).filter { s ->
            q.isBlank() || meta.title(s).contains(q.trim(), ignoreCase = true) || s.sessionId.contains(q.trim(), ignoreCase = true)
        },
        meta,
    )
    val hasPinned = !showArchived && list.any { it.sessionId in meta.pinned }
    // 正文检索（F02）：停 400ms 再查，换了关键字就丢掉上一次的结果；删掉的会话内核本来就搜不到
    val bodyQ = q.trim()
    val bodyOn = bodyQ.length >= BODY_MIN_CHARS
    var body by remember { mutableStateOf<BodySearch?>(null) }
    LaunchedEffect(bodyQ) {
        body = null
        if (bodyQ.length < BODY_MIN_CHARS) return@LaunchedEffect
        kotlinx.coroutines.delay(BODY_DEBOUNCE_MS)
        body = onSearchBody(bodyQ)
    }
    // 命中的会话标题：改过名的用本地的名字，找不到就用内核给的标题
    val titleOf = { h: dev.agentsoul.mobile.core.EchoHit ->
        (sessions + archived).firstOrNull { it.sessionId == h.sessionId }?.let { meta.title(it) }
            ?: h.sessionTitle
            ?: "会话 ${h.sessionId.orEmpty().takeLast(10)}"
    }
    Column(Modifier.fillMaxHeight().padding(12.dp).testTag("session_drawer"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("会话", style = Soul.type.title, modifier = Modifier.weight(1f))
            Button(onClick = onNew, modifier = Modifier.testTag("drawer_new_session")) { Text("+ 新会话") }
        }
        // 配对了电脑才出现：电脑上的会话，和手机本地的会话分开、标清楚
        (desktop as? dev.agentsoul.mobile.ui.desktop.LinkStatus.Paired)?.let { d ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 52.dp)
                    .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
                    .background(mix(p.surface2, p.accentWarm, 0.16f))
                    .clickable(onClick = onOpenDesktop)
                    .padding(horizontal = 12.dp, vertical = 6.dp)
                    .testTag("drawer_desktop"),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                SemanticBadge("电脑", p.accentWarm)
                Column(Modifier.weight(1f)) {
                    Text("电脑上的灵魂", style = Soul.type.body.copy(fontWeight = FontWeight.Bold))
                    Text("电脑当前会话 · ${d.address}", style = Soul.type.micro)
                }
            }
        }
        OutlinedTextField(
            value = q,
            onValueChange = { q = it },
            placeholder = { Text("检索会话标题、ID 或正文…") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth().testTag("drawer_search"),
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            SoulChip("活跃（${sessions.size}）", selected = !showArchived, onClick = { showArchived = false })
            SoulChip("归档（${archived.size}）", selected = showArchived, onClick = { showArchived = true }, accent = p.warn, modifier = Modifier.testTag("drawer_archived"))
        }
        if (list.isEmpty()) {
            Text(
                when {
                    bodyOn -> "标题和 ID 里没有匹配的会话"
                    showArchived -> "归档箱暂无匹配会话"
                    else -> "暂无匹配会话，点「+ 新会话」开启对话"
                },
                style = Soul.type.caption,
            )
        }
        LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            list.forEachIndexed { i, s ->
                val pinned = s.sessionId in meta.pinned
                if (hasPinned && (i == 0 || (!pinned && list[i - 1].sessionId in meta.pinned))) {
                    item(key = "hdr-$i") {
                        Text(if (pinned) "置顶会话" else "最近会话", style = Soul.type.micro.copy(color = p.accentPrimary), modifier = Modifier.padding(start = 6.dp, top = 6.dp))
                    }
                }
                item(key = s.sessionId) {
                    SessionRow(s, meta, selected = s.sessionId == current, onSelect, onArchive, onRestore, onDelete, store, onRename = { renaming = s })
                }
            }
            // 标题匹配下面：正文里提到的（活跃、归档都搜，归档的带徽章）
            if (bodyOn) {
                item(key = "body-hdr") { BodySearchHeader(body) }
                body?.hits?.forEachIndexed { i, h ->
                    item(key = "hit-$i") {
                        BodyHitRow(i, h, title = titleOf(h), query = bodyQ, onOpen = { h.sessionId?.let { onOpenHit(it, h.seq) } })
                    }
                }
            }
        }
        Text(if (showArchived) "长按会话行：恢复 / 删除" else "长按会话行：置顶 / 星标 / 重命名 / 归档 / 删除", style = Soul.type.micro)
    }

    renaming?.let { s ->
        var name by remember(s.sessionId) { mutableStateOf(meta.titles[s.sessionId] ?: s.title ?: "") }
        AlertDialog(
            onDismissRequest = { renaming = null },
            title = { Text("重命名会话") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedTextField(value = name, onValueChange = { name = it }, singleLine = true, modifier = Modifier.fillMaxWidth().testTag("rename_field"))
                    Text("只改这台手机上的显示名（最多 40 字），不改会话本身；清空就恢复原标题。", style = Soul.type.caption)
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    store.rename(s.sessionId, name)
                    renaming = null
                }, modifier = Modifier.testTag("rename_save")) { Text("保存") }
            },
            dismissButton = { TextButton(onClick = { renaming = null }) { Text("取消") } },
        )
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun SessionRow(
    s: SessionSummary,
    meta: SessionMeta,
    selected: Boolean,
    onSelect: (String) -> Unit,
    onArchive: (String) -> Unit,
    onRestore: (String) -> Unit,
    onDelete: (String) -> Unit,
    store: SessionPrefs,
    onRename: () -> Unit,
) {
    val p = Soul.palette
    var menu by remember { mutableStateOf(false) }
    val pinned = s.sessionId in meta.pinned
    val starred = s.sessionId in meta.starred
    val title = meta.title(s)
    Box {
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 52.dp)
                .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
                .background(if (selected) mix(p.surface2, p.accentPrimary, 0.14f) else Color.Transparent)
                .combinedClickable(onClick = { onSelect(s.sessionId) }, onLongClick = { menu = true })
                .testTag("session_row_${s.sessionId}")
                .leftBar(if (selected) p.accentPrimary else null, 3.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f).padding(horizontal = 10.dp, vertical = 6.dp)) {
                Text(
                    if (title.length > 18) title.take(18) + "…" else title,
                    style = Soul.type.body.copy(
                        color = if (selected) p.textPrimary else p.textSecondary,
                        fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal,
                    ),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    "${s.frames} 帧 · " + when {
                        s.activeTurn != null -> "生成中"
                        pinned -> "已置顶"
                        s.archived -> "只读归档"
                        else -> s.sessionId.takeLast(10)
                    },
                    style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace),
                )
                // 这个会话单独选了模型（A31，SessionSummary.model）：小字带上
                s.model?.let { m ->
                    Text(
                        "会话模型 · ${m.model}",
                        style = Soul.type.micro.copy(color = p.accentSecondary),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.testTag("session_model_tag_${s.sessionId}"),
                    )
                }
            }
            if (starred) Dot(p.accentHighlight, size = 7.dp, modifier = Modifier.padding(end = 8.dp).testTag("session_star_${s.sessionId}"))
            if (s.activeTurn != null) {
                val a by motionPulse(3f)
                Dot(p.ok.copy(alpha = 0.4f + 0.6f * a), modifier = Modifier.padding(end = 10.dp))
            }
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            if (!s.archived) {
                DropdownMenuItem(text = { Text(if (pinned) "取消置顶" else "置顶") }, onClick = { menu = false; store.togglePin(s.sessionId) }, modifier = Modifier.testTag("session_pin"))
                DropdownMenuItem(text = { Text(if (starred) "取消星标" else "加入星标") }, onClick = { menu = false; store.toggleStar(s.sessionId) }, modifier = Modifier.testTag("session_star"))
                DropdownMenuItem(text = { Text("重命名…") }, onClick = { menu = false; onRename() }, modifier = Modifier.testTag("session_rename"))
                DropdownMenuItem(text = { Text("归档会话") }, onClick = { menu = false; onArchive(s.sessionId) })
            } else {
                DropdownMenuItem(text = { Text("恢复会话") }, onClick = { menu = false; onRestore(s.sessionId) })
            }
            DropdownMenuItem(text = { Text("删除会话…", color = p.err) }, onClick = { menu = false; onDelete(s.sessionId) })
        }
    }
}

/** 附件缩略图：按采样率解码，不把原图整张放进内存。 */
@Composable
private fun Thumb(img: PendingImage, onRemove: () -> Unit) {
    val p = Soul.palette
    // 解码放到后台线程：6 张、每张最多 4MB，在主线程上解会卡
    var bmp by remember(img) { mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null) }
    LaunchedEffect(img) {
        bmp = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
            val o = android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
            android.graphics.BitmapFactory.decodeByteArray(img.bytes, 0, img.bytes.size, o)
            var s = 1
            while (o.outWidth / (s * 2) >= 116 && o.outHeight / (s * 2) >= 116) s *= 2
            android.graphics.BitmapFactory.decodeByteArray(img.bytes, 0, img.bytes.size, android.graphics.BitmapFactory.Options().apply { inSampleSize = s })?.asImageBitmap()
        }
    }
    Box(Modifier.size(58.dp)) {
        Box(Modifier.size(58.dp).clip(RoundedCornerShape(8.dp)).background(p.surface3).border(p.borderWidth.dp, p.hairline, RoundedCornerShape(8.dp))) {
            val b = bmp
            if (b != null) {
                Image(bitmap = b, contentDescription = img.name, contentScale = androidx.compose.ui.layout.ContentScale.Crop, modifier = Modifier.size(58.dp))
            } else {
                Text("图片", style = Soul.type.micro, modifier = Modifier.align(Alignment.Center))
            }
        }
        Box(
            Modifier
                .align(Alignment.TopEnd)
                .size(20.dp)
                .clip(androidx.compose.foundation.shape.CircleShape)
                .background(p.err)
                .clickable(onClick = onRemove)
                .testTag("chat_attachment_remove"),
            contentAlignment = Alignment.Center,
        ) { Text("×", style = Soul.type.caption.copy(color = dev.agentsoul.mobile.ui.theme.contrastOn(p.err), fontWeight = FontWeight.Bold)) }
    }
}

/** 「待你拍板」：ask_user 的内联卡（电脑端 tool_group.rs:541-662）。选项、可选的自由回答、不回答。 */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
private fun AskCard(ask: dev.agentsoul.mobile.core.AskUserRequest, onAnswer: (AskAnswer) -> Unit) {
    val p = Soul.palette
    var free by remember(ask.askId) { mutableStateOf("") }
    NoticeCard("待你拍板 · ask_user", "", NoticeKind.Warn, Modifier.testTag("ask_card")) {
        Text(ask.question, style = Soul.type.body)
        androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            ask.options.forEachIndexed { i, o ->
                SoulChip(o, selected = false, onClick = { onAnswer(AskAnswer.Choice(i.toUInt())) }, accent = p.warn, modifier = Modifier.testTag("ask_option_$i"))
            }
        }
        if (ask.allowFreeText) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                OutlinedTextField(
                    value = free,
                    onValueChange = { free = it },
                    placeholder = { Text("输入自定义回答…") },
                    modifier = Modifier.weight(1f).testTag("ask_free_text"),
                    maxLines = 3,
                )
                TextButton(onClick = { onAnswer(AskAnswer.Text(free)) }, enabled = free.isNotBlank(), modifier = Modifier.testTag("ask_submit")) { Text("回答") }
            }
        }
        TextButton(onClick = { onAnswer(AskAnswer.Dismissed) }, modifier = Modifier.testTag("ask_dismiss")) { Text("不回答", color = p.textMuted) }
    }
}

/** 待发送队列（电脑端 composer.rs:196-245）。只存在内存里；上一轮没正常结束时扣住，给「发送队首」。 */
@Composable
private fun QueueStrip(queue: List<Queued>, held: String?, running: Boolean, onRemove: (Queued) -> Unit, onClear: () -> Unit, onSendHead: () -> Unit) {
    if (queue.isEmpty()) return
    val p = Soul.palette
    NoticeCard(
        "待发送队列（${queue.size} 条）",
        held ?: "本轮正常结束后自动发送第一条。队列只存在内存里，App 被系统杀掉就没了。",
        if (held != null) NoticeKind.Warn else NoticeKind.Info,
        Modifier.testTag("chat_queue_strip"),
    ) {
        queue.forEach { q ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(q.text.replace('\n', ' '), style = Soul.type.caption.copy(color = p.textPrimary), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                TextButton(onClick = { onRemove(q) }) { Text("移除") }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            // 没有回合在跑就给「发送队首」（不只在被扣住时）：免得回合刚结束才入队的条目卡住没人发
            if (!running) Button(onClick = onSendHead, modifier = Modifier.testTag("chat_queue_send_head")) { Text("发送队首") }
            TextButton(onClick = onClear, modifier = Modifier.testTag("chat_queue_clear")) { Text("清空队列") }
        }
    }
}

/** 滚到最底：先跳到最后一项，再往下滚到头（scrollBy 会自己在末尾停住，长消息也能看到结尾）。 */
private suspend fun androidx.compose.foundation.lazy.LazyListState.scrollToEnd(total: Int) {
    if (total <= 0) return
    scrollToItem(total - 1)
    scrollBy(100_000f)
}

/** 工具完整原文：一页 16000 字，「继续读」往后翻，「复制已读部分」（电脑端「拉取完整输出 / 复制输出」，tool_group.rs:288-502）。 */
@Composable
private fun ToolFullTextDialog(sid: String, seq: ULong, vm: ChatViewModel, onClose: () -> Unit) {
    var text by remember(seq) { mutableStateOf("") }
    var next by remember(seq) { mutableStateOf<ULong?>(0uL) }
    var total by remember(seq) { mutableStateOf<ULong?>(null) }
    var title by remember(seq) { mutableStateOf("工具原文") }
    var loading by remember(seq) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val clipboard = androidx.compose.ui.platform.LocalClipboardManager.current
    fun more() {
        val off = next ?: return
        loading = true
        scope.launch {
            vm.toolLog(sid, seq, off)?.let { s ->
                text += s.text
                next = s.nextOffset
                total = s.totalChars
                title = (if (s.kind == "tool_call") "入参" else "输出") + (s.toolName?.let { " · $it" } ?: "")
            } ?: run { next = null }
            loading = false
        }
    }
    LaunchedEffect(seq) { more() }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text("$title（${total?.let { "共 $it 字" } ?: "读取中"}）") },
        text = {
            Text(
                text.ifEmpty { "读取中……" },
                style = Soul.type.mono,
                modifier = Modifier.heightIn(max = 420.dp).verticalScroll(androidx.compose.foundation.rememberScrollState()).testTag("tool_full_text_body"),
            )
        },
        confirmButton = {
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                if (next != null && text.isNotEmpty()) TextButton(onClick = { more() }, enabled = !loading, modifier = Modifier.testTag("tool_full_text_more")) { Text("继续读") }
                TextButton(onClick = {
                    clipboard.setText(androidx.compose.ui.text.AnnotatedString(text))
                    dev.agentsoul.mobile.ui.components.Toasts.show("已复制 ${text.length} 字")
                }, enabled = text.isNotEmpty()) { Text("复制已读部分") }
                TextButton(onClick = onClose) { Text("关闭") }
            }
        },
    )
}
