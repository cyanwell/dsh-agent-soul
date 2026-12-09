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
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.blockShape
import dev.agentsoul.mobile.ui.theme.mix
import dev.agentsoul.mobile.ui.theme.motionPulse
import kotlinx.coroutines.launch

/**
 * 对话页（电脑端 workspace/：左栏会话 → 手机上的左侧抽屉；中栏消息流和输入框）。
 * 回合语义不变：一个会话同时只有一个回合，回合进行中再发就是插话（UI-CONTRACT §3.1 第 8 条）。
 */
@Composable
fun ChatScreen(modifier: Modifier = Modifier, vm: ChatViewModel = viewModel(), onOpenModels: () -> Unit = {}) {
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
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    val p = Soul.palette
    // 每次回到对话页都刷新一次：在供应商页选了模型、在别处改了东西，横幅和会话列表要跟上
    LaunchedEffect(Unit) { vm.refresh() }
    val quote: (String) -> Unit = { t -> input = "> " + t.replace('\n', ' ').take(120) + "\n" + input }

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
                )
            }
        },
    ) {
        Column(modifier.fillMaxSize().background(p.surface0).imePadding()) {
            val title = ui.sessions.firstOrNull { it.sessionId == ui.current }?.title ?: "新对话空间"
            ChatTopBar(
                title = title,
                turn = turn,
                onMenu = { scope.launch { drawer.open() } },
                onNew = { vm.newSession() },
                onManage = { manage = true },
                manageEnabled = ui.current != null,
            )
            ui.readiness?.let { r ->
                if (!r.ready) {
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

            Box(Modifier.weight(1f).fillMaxWidth()) {
                MessageList(ui, turn, onImage = { f, i -> lightbox = f to i }, onLoadEarlier = { vm.loadEarlier() }, onQuote = quote)
            }

            ui.error?.let { e ->
                Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(e, color = p.err, modifier = Modifier.weight(1f), style = Soul.type.caption.copy(color = p.err))
                    TextButton(onClick = { vm.dismissError() }) { Text("知道了") }
                }
            }
            Composer(
                input = input,
                onInput = { input = it },
                running = running,
                images = ui.images.size,
                model = ui.readiness?.let { if (it.ready) it.model else null },
                onClearImages = { vm.clearImages() },
                onPick = { picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) },
                onStop = { vm.stop() },
                onOpenModels = onOpenModels,
                onSend = {
                    if (!askedNotif && Build.VERSION.SDK_INT >= 33) {
                        // 第一次发起回合时申请通知权限；拒绝也不影响回合，只是通知栏看不到
                        askedNotif = true
                        notifLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                    }
                    vm.send(input)
                    input = ""
                },
                canSend = input.isNotBlank() || (ui.images.isNotEmpty() && !running),
            )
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
        val title = (ui.sessions + ui.archived).firstOrNull { it.sessionId == sid }?.title ?: sid.takeLast(6)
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
                Button(onClick = { confirmDelete = null; vm.delete(sid) }, enabled = typed.trim() == title, modifier = Modifier.testTag("delete_confirm")) { Text("删除") }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = null }) { Text("算了") } },
        )
    }

    lightbox?.let { (f, i) ->
        var bmp by remember(f.seq, i) { mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null) }
        LaunchedEffect(f.seq, i) {
            val img = ui.current?.let { vm.image(it, f.seq, i.toUInt()) }
            bmp = img?.let { android.graphics.BitmapFactory.decodeByteArray(it.bytes, 0, it.bytes.size)?.asImageBitmap() }
        }
        AlertDialog(
            onDismissRequest = { lightbox = null },
            title = { Text("第 ${i + 1} 张") },
            text = { bmp?.let { Image(bitmap = it, contentDescription = "图片原图", modifier = Modifier.fillMaxWidth()) } ?: Text("读取中……") },
            confirmButton = { TextButton(onClick = { lightbox = null }) { Text("关闭") } },
        )
    }

    turn?.pendingAsk?.let { ask ->
        var free by remember(ask.askId) { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { vm.answer(ask.askId, AskAnswer.Dismissed) },
            title = { Text("灵魂问你") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(ask.question)
                    ask.options.forEachIndexed { i, o ->
                        OutlinedButton(
                            onClick = { vm.answer(ask.askId, AskAnswer.Choice(i.toUInt())) },
                            modifier = Modifier.fillMaxWidth().testTag("ask_option_$i"),
                        ) { Text(o) }
                    }
                    if (ask.allowFreeText) {
                        OutlinedTextField(value = free, onValueChange = { free = it }, modifier = Modifier.testTag("ask_free_text"))
                    }
                }
            },
            confirmButton = {
                if (ask.allowFreeText) {
                    TextButton(onClick = { vm.answer(ask.askId, AskAnswer.Text(free)) }, enabled = free.isNotBlank()) { Text("回答") }
                }
            },
            dismissButton = { TextButton(onClick = { vm.answer(ask.askId, AskAnswer.Dismissed) }) { Text("不回答") } },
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
private fun ChatTopBar(title: String, turn: TurnUiState?, onMenu: () -> Unit, onNew: () -> Unit, onManage: () -> Unit, manageEnabled: Boolean) {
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
            IconButton(onClick = onNew, modifier = Modifier.testTag("chat_new_session")) { Icon(SoulIcons.Plus, contentDescription = "新会话", tint = p.accentPrimary) }
            TextButton(onClick = onManage, enabled = manageEnabled, modifier = Modifier.testTag("chat_manage")) { Text("管理") }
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
) {
    val p = Soul.palette
    val listState = rememberLazyListState()
    val items = remember(ui.frames) { groupFrames(ui.frames) }
    val live = turn?.takeIf { it.finished == null }
    val total = items.size + (if (ui.hasMore) 1 else 0) + (if (live != null) 1 else 0)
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
    LaunchedEffect(total, live?.text?.length, live?.tools?.size, live?.reasoning?.length, ui.current) {
        if (stick && total > 0) listState.scrollToItem(total - 1, Int.MAX_VALUE / 2)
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
                when (item) {
                    is ChatItem.Tools -> ToolGroup(item.key, item.calls)
                    is ChatItem.Single -> FrameRow(item.frame, onImage, onQuote)
                }
            }
            live?.let { t ->
                item(key = "live") {
                    Column(Modifier.fillMaxWidth().testTag("live_turn")) {
                        if (t.tools.isNotEmpty()) ToolGroup("live-${t.turnId}", liveCalls(t.tools))
                        AssistantBlock(text = t.text, streaming = true, time = null, reasoning = t.reasoning)
                    }
                }
            }
            if (items.isEmpty() && live == null && !ui.hasMore) {
                item(key = "empty") {
                    Column(Modifier.fillMaxWidth().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("随时展开一段深度对话", style = Soul.type.title)
                        Text("在下面说点什么，或者从左上角打开其他会话。", style = Soul.type.caption)
                    }
                }
            }
        }
        if (!atBottom && total > 0) {
            SoulChip(
                "回到底部",
                selected = true,
                onClick = {
                    stick = true
                    scope.launch { listState.scrollToItem(total - 1, Int.MAX_VALUE / 2) }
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
        "assistant" -> AssistantBlock(text = f.text, streaming = false, time = time, onQuote = onQuote)
        "error" -> NoticeCard("出错了", f.text, NoticeKind.Error)
        "event" -> NoticeCard(
            when (f.subKind) {
                "step-limit" -> "步数到了本轮上限"
                "loop-repeat-break" -> "检测到重复调用，已熔断"
                else -> f.subKind ?: "事件"
            },
            f.text,
            NoticeKind.Warn,
        )
        else -> Text(f.text, style = Soul.type.caption, modifier = Modifier.padding(horizontal = 12.dp))
    }
}

/**
 * 输入框：圆角玻璃容器（编辑类主题 4～5、切角主题 0），生成中描边换强调色；
 * 底部工具条：模型 chip、贴图，右侧发送 / 插话、停止（电脑端 workspace/composer.rs）。
 */
@Composable
private fun Composer(
    input: String,
    onInput: (String) -> Unit,
    running: Boolean,
    images: Int,
    model: String?,
    onClearImages: () -> Unit,
    onPick: () -> Unit,
    onStop: () -> Unit,
    onOpenModels: () -> Unit,
    onSend: () -> Unit,
    canSend: Boolean,
) {
    val p = Soul.palette
    val shape = p.blockShape(15f)
    val pulse by motionPulse(2.4f)
    val ring = if (running) p.accentPrimary.copy(alpha = 0.55f + 0.45f * pulse) else p.hairline
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 10.dp, vertical = 8.dp)
            .clip(shape)
            .background(p.bgGlassStrong)
            .border(if (running) 1.2.dp else p.borderWidth.dp, ring, shape)
            .padding(horizontal = 6.dp, vertical = 4.dp),
    ) {
        if (images > 0) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("已选 $images 张图（发出时交给核心校验）", style = Soul.type.caption, modifier = Modifier.weight(1f))
                TextButton(onClick = onClearImages) { Text("清掉") }
            }
        }
        TextField(
            value = input,
            onValueChange = onInput,
            modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).testTag("chat_input"),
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
            SoulChip(model ?: "模型没配好", selected = false, onClick = onOpenModels, accent = if (model == null) p.warn else p.accentPrimary, modifier = Modifier.weight(1f, fill = false).testTag("chat_model_chip"))
            IconButton(onClick = onPick, enabled = !running, modifier = Modifier.testTag("chat_pick_image")) {
                Icon(SoulIcons.Image, contentDescription = "贴图", tint = if (running) p.textMuted else p.textSecondary)
            }
            Spacer(Modifier.weight(1f))
            if (running) {
                TextButton(onClick = onStop, modifier = Modifier.testTag("chat_stop")) { Text("停止", color = p.err) }
            }
            Button(
                onClick = onSend,
                enabled = canSend,
                modifier = Modifier.testTag("chat_send"),
                colors = if (running) ButtonDefaults.buttonColors(containerColor = p.warn, contentColor = dev.agentsoul.mobile.ui.theme.contrastOn(p.warn)) else ButtonDefaults.buttonColors(),
            ) { Text(if (running) "插话" else "发送") }
        }
    }
}

/**
 * 会话抽屉（电脑端左栏 left_rail.rs）：新会话、搜索、活跃 / 归档切换、会话行（标题、帧数、生成中脉冲点），
 * 长按行：归档 / 删除（归档区里是 恢复 / 删除）。置顶、星标、重命名在电脑端只存本地，手机端以后再加。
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
) {
    val p = Soul.palette
    var q by rememberSaveable { mutableStateOf("") }
    var showArchived by rememberSaveable { mutableStateOf(false) }
    val list = (if (showArchived) archived else sessions).filter { s ->
        q.isBlank() || (s.title ?: "").contains(q.trim(), ignoreCase = true) || s.sessionId.contains(q.trim(), ignoreCase = true)
    }
    Column(Modifier.fillMaxHeight().padding(12.dp).testTag("session_drawer"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("会话", style = Soul.type.title, modifier = Modifier.weight(1f))
            Button(onClick = onNew, modifier = Modifier.testTag("drawer_new_session")) { Text("+ 新会话") }
        }
        OutlinedTextField(
            value = q,
            onValueChange = { q = it },
            placeholder = { Text("检索会话标题或 ID…") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth().testTag("drawer_search"),
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            SoulChip("活跃（${sessions.size}）", selected = !showArchived, onClick = { showArchived = false })
            SoulChip("归档（${archived.size}）", selected = showArchived, onClick = { showArchived = true }, accent = p.warn, modifier = Modifier.testTag("drawer_archived"))
        }
        if (list.isEmpty()) {
            Text(if (showArchived) "归档箱暂无匹配会话" else "暂无匹配会话，点「+ 新会话」开启对话", style = Soul.type.caption)
        }
        LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            items(list, key = { it.sessionId }) { s ->
                var menu by remember { mutableStateOf(false) }
                val selected = s.sessionId == current
                val title = s.title ?: "会话 ${s.sessionId.takeLast(10)}"
                Box {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .heightIn(min = 52.dp)
                            .height(IntrinsicSize.Min)
                            .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
                            .background(if (selected) mix(p.surface2, p.accentPrimary, 0.14f) else Color.Transparent)
                            .combinedClickable(onClick = { if (!showArchived) onSelect(s.sessionId) }, onLongClick = { menu = true })
                            .testTag("session_row_${s.sessionId}"),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(Modifier.width(3.dp).fillMaxHeight().background(if (selected) p.accentPrimary else Color.Transparent))
                        Column(Modifier.weight(1f).padding(horizontal = 10.dp, vertical = 6.dp)) {
                            Text(
                                title,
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
                                    s.archived -> "只读归档"
                                    else -> s.sessionId.takeLast(10)
                                },
                                style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace),
                            )
                        }
                        if (s.activeTurn != null) {
                            val a by motionPulse(3f)
                            Dot(p.ok.copy(alpha = 0.4f + 0.6f * a), modifier = Modifier.padding(end = 10.dp))
                        }
                    }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        if (s.archived) {
                            DropdownMenuItem(text = { Text("恢复会话") }, onClick = { menu = false; onRestore(s.sessionId) })
                        } else {
                            DropdownMenuItem(text = { Text("归档会话") }, onClick = { menu = false; onArchive(s.sessionId) })
                        }
                        DropdownMenuItem(text = { Text("删除会话…", color = p.err) }, onClick = { menu = false; onDelete(s.sessionId) })
                    }
                }
            }
        }
        Text(if (showArchived) "长按会话行：恢复 / 删除" else "长按会话行：归档 / 删除", style = Soul.type.micro)
    }
}
