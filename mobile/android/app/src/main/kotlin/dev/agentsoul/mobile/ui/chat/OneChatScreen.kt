package dev.agentsoul.mobile.ui.chat

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.agentsoul.mobile.core.FrameView
import dev.agentsoul.mobile.core.SessionSummary
import dev.agentsoul.mobile.engine.TurnUiState
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.theme.Soul

internal fun SessionSummary.topicRef(label: String) = TopicRef(sessionId, actorUuid, createdAt, label)

@Composable
internal fun ColumnScope.OneChatScreen(
    vm: ChatViewModel,
    ui: ChatUi,
    turn: TurnUiState?,
    onBack: () -> Unit,
    onImage: (FrameView, Int) -> Unit,
    onFullText: (ULong) -> Unit,
    onOpenRecall: (String, String?) -> Unit,
) {
    val labels by vm.topics.collectAsStateWithLifecycle()
    val lease by vm.oneLease.collectAsStateWithLifecycle()
    val sending by vm.oneSending.collectAsStateWithLifecycle()
    val coreState by vm.oneCoreState.collectAsStateWithLifecycle()
    val coreTopics by vm.oneCoreTopics.collectAsStateWithLifecycle()
    val coreError by vm.oneCoreError.collectAsStateWithLifecycle()
    val linkStatus by dev.agentsoul.mobile.ui.desktop.DesktopLinkState.status.collectAsStateWithLifecycle()
    val pairedOfflineReadOnly = linkStatus is dev.agentsoul.mobile.ui.desktop.LinkStatus.Paired &&
        (coreState == OneChatCoreSyncState.OfflineFallback || coreState == OneChatCoreSyncState.AuthDenied)
    LaunchedEffect(linkStatus) {
        val paired = linkStatus as? dev.agentsoul.mobile.ui.desktop.LinkStatus.Paired
        if (paired != null) {
            val token = OneChatRemoteClient.tokenProvider?.invoke()
            vm.refreshOneChatCore(paired.address, token)
        } else {
            vm.refreshOneChatCore(null, null)
        }
    }
    val running = turn?.let { it.finished == null } == true
    val locked = sending || running || lease != null || ui.compacting || pairedOfflineReadOnly
    val enrolled = remember(ui.sessions,labels) {
        ui.sessions.filterNot { it.archived }.mapNotNull { s ->
            val ref = s.topicRef("")
            labels[ref.key]?.let { ref.copy(label = it) }
        }
    }
    val local = ui.sessions.firstOrNull { it.sessionId == ui.current && !it.archived }
    val enrolledHere = enrolled.firstOrNull { it.sid == ui.current }
    var name by rememberSaveable { mutableStateOf("") }
    var draft by rememberSaveable { mutableStateOf("") }
    var pin by rememberSaveable { mutableStateOf<String?>(null) }
    var create by rememberSaveable { mutableStateOf(false) }
    var armed by remember { mutableStateOf(false) }
    var confirmRemove by remember { mutableStateOf<TopicRef?>(null) }
    val plan = remember(draft,pin,enrolled,create) {
        if (create) Destination.Create else TopicRouting.route(draft,enrolled,pin)
    }
    val routed = (plan as? Destination.Resume)?.topic
    fun goBack() {
        if (!sending) {
            vm.disarm()
            onBack()
        }
    }
    BackHandler { goBack() }
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    DisposableEffect(vm,lifecycle) {
        val stop = androidx.lifecycle.LifecycleEventObserver { _,event ->
            if (event == androidx.lifecycle.Lifecycle.Event.ON_STOP) vm.disarm()
        }
        lifecycle.addObserver(stop)
        onDispose { lifecycle.removeObserver(stop);vm.disarm() }
    }
    val p = Soul.palette
    Row(Modifier.fillMaxWidth().background(p.surface1).padding(horizontal = 10.dp),verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text("OneChat",style = Soul.type.subtitle)
            val syncLabel = when (coreState) {
                OneChatCoreSyncState.Synced -> "核心已同步（${coreTopics.size}）"
                OneChatCoreSyncState.Syncing -> "正在同步 Core…"
                OneChatCoreSyncState.OfflineFallback -> "离线只读回退"
                OneChatCoreSyncState.AuthDenied -> "Core 鉴权被拒（只读）"
                OneChatCoreSyncState.Error -> "Core 同步异常"
                OneChatCoreSyncState.Unpaired -> enrolledHere?.label ?: "本机话题"
            }
            Text(syncLabel,style = Soul.type.caption,maxLines = 1,overflow = TextOverflow.Ellipsis)
        }
        if (enrolledHere != null && !locked) TextButton(onClick = { confirmRemove = enrolledHere }) { Text("移除") }
        TextButton(enabled = !sending,onClick = { goBack() },modifier = Modifier.testTag("onechat_back")) { Text("常规对话") }
    }
    if (pairedOfflineReadOnly && !coreError.isNullOrBlank()) {
        Text(coreError.orEmpty(), style = Soul.type.caption, color = p.warn,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp))
    }
    if (coreState == OneChatCoreSyncState.Synced && coreTopics.isNotEmpty()) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            coreTopics.forEach { ct ->
                SoulChip("Core · ${ct.title.take(10)}", selected = false, onClick = {
                    ct.sessionId?.let { sid ->
                        if (!locked && ui.sessions.any { it.sessionId == sid }) vm.select(sid)
                    }
                })
            }
        }
    }
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        SoulChip("自动分流",selected = pin == null && !create,onClick = {
            if (!locked) {pin = null;create = false}
        })
        SoulChip("新话题",selected = create,onClick = {
            if (!locked) {create = true;pin = null}
        })
        enrolled.forEach { t ->
            SoulChip(t.label.take(12),selected = pin == t.key,onClick = {
                if (!locked) {pin = t.key;create = false;vm.select(t.sid)}
            })
        }
    }
    Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
        if (enrolledHere == null && !running) {
            Text("只按已接入的话题名分流。每条消息只进入一个本机会话。",style = Soul.type.caption)
        }
        if (create || plan is Destination.Create || enrolledHere == null && local != null) {
            Row(Modifier.fillMaxWidth(),verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(value = name,onValueChange = {name = it.take(48)},enabled = !locked,
                    modifier = Modifier.weight(1f).testTag("onechat_topic"),singleLine = true,label = {Text("话题名")})
                if (local != null && enrolledHere == null && !create) TextButton(
                    enabled = !locked && name.isNotBlank(),
                    onClick = {
                        val ref = local.topicRef(name.trim())
                        vm.enroll(ref);pin = ref.key;name = ""
                    }) {Text("接入当前会话")}
            }
        }
    }
    Box(Modifier.weight(1f).fillMaxWidth()) {
        if (enrolledHere != null) {
            key(enrolledHere.key) {
                MessageList(ui,turn,onImage,{vm.loadEarlier()},{ draft = "> " + it.take(120) + "\n" + draft },
                    { draft = it },onFullText,
                    stepLimit = ui.stepLimit?.takeIf { it.sessionId == ui.current && lease == null },
                    stepLimitEnabled = !locked,
                    onContinue = {vm.continueAfterLimit(it)},onDismissLimit = {vm.dismissStepLimit()},
                    onJumped = {vm.consumeJump()},sessionTitleOf = {sid->enrolled.firstOrNull {it.sid == sid}?.label},
                    onOpenRecall = onOpenRecall)
            }
        } else {
            Column(Modifier.align(Alignment.Center).padding(18.dp)) {
                Text("从一个话题开始",style = Soul.type.title)
                Text("给新话题取名，或把当前会话接到这里。切换后不会把其他会话正文一起发送。",style = Soul.type.body)
            }
        }
    }
    turn?.pendingAsk?.let { ask -> AskCard(ask,onAnswer = { vm.answer(ask.askId,it) }) }
    val currentPlan = when {
        running -> "当前话题执行中"
        sending -> "正在确认提交"
        plan is Destination.Create -> "新建话题 · "+name.ifBlank { "请先取名" }
        routed != null -> "发送到 · "+routed.label
        (plan as? Destination.Choose)?.topics?.isNotEmpty() == true ->
            "请在上方选择 · "+(plan as Destination.Choose).topics.take(3).joinToString(" / "){it.label}
        draft.isBlank() -> "本机分流"
        pin == null -> "请在上方明确选择话题或新建。"
        else -> "原话题不可用，请重新选择。"
    }
    Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
        ui.error?.let { Text(it,style=Soul.type.caption,color=p.err) }
        if (ui.pending != null && lease == null) Text("此会话有未处理的请求，请在常规对话中核对。",style = Soul.type.caption)
        if (!locked) {
            val prior=if (enrolledHere != null && pin == enrolledHere.key)
                ui.frames.lastOrNull { it.kind=="user" && !it.steer && !it.transient }?.text else null
            LocalAdvisor(pin,draft,prior) { draft=it }
        }
        Text(currentPlan,style = Soul.type.caption,maxLines=2,overflow=TextOverflow.Ellipsis)
        OutlinedTextField(value=draft,onValueChange={draft=it.take(24000)},enabled=!sending,
            placeholder={Text("写一条消息…")},maxLines=4,modifier=Modifier.fillMaxWidth().testTag("onechat_draft"))
        Row(Modifier.fillMaxWidth(),verticalAlignment=Alignment.CenterVertically){
            if (lease != null) {
                Text("持续 · 第 "+lease?.round+" / 3 轮",style = Soul.type.caption)
                TextButton(onClick={vm.disarm()}){Text("不再续跑")}
            } else {
                Switch(checked=armed,enabled=!locked,onCheckedChange={armed=it},modifier=Modifier.testTag("onechat_persistent"))
                Text(" 持续",style=Soul.type.caption)
            }
            Spacer(Modifier.weight(1f))
            if (running) OutlinedButton(onClick={vm.stop()}){Text("停止")}
            else Button(modifier=Modifier.testTag("onechat_send"),
                enabled = !locked && draft.isNotBlank() && ui.queue.isEmpty() && ui.images.isEmpty() &&
                    (routed != null || plan is Destination.Create && name.isNotBlank()),
                onClick={
                    val quoted = draft
                    vm.submitOne(routed,name.trim(),quoted,armed) { target ->
                        if (draft == quoted) draft = ""
                        if (pin != null) pin = target.key
                        create=false;name="";armed=false
                    }
                }) { Text("发送") }
        }
        if (armed || lease != null) Text(
            "仅步数到顶才续跑，每轮最多 24 步，共 3 轮。30 分钟后不再开新轮，可能计费。等待审批、切出本页或异常时暂停。",
            style = Soul.type.caption)
    }
    confirmRemove?.let { ref ->
        AlertDialog(onDismissRequest={confirmRemove=null},title={Text("移除话题")},
            text={Text("只移除本机话题关联，原会话保留。")},
            dismissButton={TextButton(onClick={confirmRemove=null}){Text("取消")}},
            confirmButton={TextButton(onClick={vm.unlink(ref);if(pin==ref.key)pin=null;confirmRemove=null}){Text("移除")}})
    }
}
