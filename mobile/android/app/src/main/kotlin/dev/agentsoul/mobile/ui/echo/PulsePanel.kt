package dev.agentsoul.mobile.ui.echo

import android.app.Application
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.background
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.ui.EngineVm
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.describe
import dev.agentsoul.mobile.ui.theme.Soul
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import org.json.JSONObject
import java.util.UUID
import java.text.DateFormat
import java.util.Date

internal class PulseVm(app: Application) : EngineVm(app) {
    val snapshot = MutableStateFlow<PulseSnapshot?>(null)
    var subject by mutableStateOf("")
    var title by mutableStateOf("")
    var labels by mutableStateOf("")
    var sharedLabels by mutableStateOf("")
    var draft by mutableStateOf("")
    var complete by mutableStateOf(false)
    var exchanging by mutableStateOf(false)
    var message by mutableStateOf("")
    var retry by mutableStateOf<String?>(null)
    var checking by mutableStateOf("")
    private var work: Job? = null
    private var generation = 0

    init {
        onEngineRestart {
            generation++
            work?.cancel()
            exchanging = false
            snapshot.value = null
            retry = null
            message = "数据源已切换，请重新连接。"
        }
    }

    fun action(name: String, row: PulseItem? = null) {
        val command = JSONObject().put("action",name).put("op",UUID.randomUUID().toString())
        if (row != null) command.put("id",row.id).put("rev",row.revision)
        if (name == "create") command.put("title",title.trim()).put("checks",sharedLabels.trim()).put("scope",subject.trim())
        exchange(command.toString())
    }

    fun exchange(command: String? = null) {
        if (exchanging) return
        val ticket = ++generation
        exchanging = true
        message = ""
        work = viewModelScope.launch {
            try {
                val next = withContext(Dispatchers.IO) { PulseSnapshot.read(holder.engine().pulseReview(command)) }
                if (ticket != generation) return@launch
                snapshot.value = next
                retry = null
                val action = command?.let { JSONObject(it).optString("action") }
                if(action=="create"){ title=""; subject=""; sharedLabels="" }
                message = when (action) {
                    "create" -> "已添加到电脑共享区。"
                    "rotate" -> "复核了 "+next.cold.size+" 项。没有发送通知。"
                    null -> "电脑共享区已更新。"
                    else -> "状态已同步。"
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (ticket != generation) return@launch
                snapshot.value = null
                retry = command
                message = when (e) {
                    is SoulException.Http -> when(e.status.toInt()){ 404 -> "电脑端还没有该接口，或约定已撤销共享。"; 409 -> "另一端已修改这项约定，请刷新。"; else -> "电脑复核未完成，请刷新后重试。" }
                    is SoulException -> describe(e)
                    else -> "无法读取共享区，请检查配对与电脑端版本。"
                } + "  本机草稿仍可核对。"
            } finally {
                if (ticket == generation) exchanging = false
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun PulsePanel(vm: PulseVm = viewModel()) {
    val state by vm.snapshot.collectAsStateWithLifecycle()
    val p = Soul.palette
    var remote by remember { mutableStateOf(false) }
    val active = state?.items?.count { it.state == "open" } ?: 0
    val result = remember(vm.labels,vm.draft,vm.complete) { checkDraft(vm.labels,vm.draft,vm.complete) }
    Column(Modifier.fillMaxSize().background(p.surface0).padding(horizontal = 14.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            FilterChip(selected = !remote, onClick = { remote=false }, label = { Text("本机核对") })
            FilterChip(selected = remote, onClick = { remote=true; vm.exchange() }, label = { Text("电脑共享") },
                modifier = Modifier.testTag("pulse_shared"))
        }
        LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(bottom=36.dp)) {
            if (!remote) {
                item {
                    SoulCard(Modifier.fillMaxWidth()) {
                        Text("图脉冲  ·  原文核对", color = p.accentPrimary, style = MaterialTheme.typography.titleMedium)
                        Text(vm.checking.ifBlank { "粘贴草稿，检查约定的词是否出现。内容只在手机上比对。" }, color=p.textSecondary)
                        OutlinedTextField(value=vm.labels,onValueChange={ vm.labels=it.take(380);vm.checking="" },
                            label={Text("核对项，用逗号分隔")},placeholder={Text("版本号，测试范围，原文链接")},
                            modifier=Modifier.fillMaxWidth().testTag("pulse_checks"))
                        OutlinedTextField(value=vm.draft,onValueChange={ vm.draft=it.take(16384) },
                            minLines=4,maxLines=8,label={Text("当前草稿")},modifier=Modifier.fillMaxWidth().testTag("pulse_draft"))
                        Row(verticalAlignment=androidx.compose.ui.Alignment.CenterVertically) {
                            Checkbox(vm.complete,{vm.complete=it},Modifier.testTag("pulse_complete"))
                            Text("这是完整草稿",color=p.textPrimary)
                        }
                        if (vm.labels.isNotBlank()) {
                            Text("字面覆盖  "+result.found.size+" / "+(result.found.size+result.missing.size+result.unclear.size),
                                color=p.accentPrimary,style=MaterialTheme.typography.titleLarge)
                            if(result.found.isNotEmpty()) Text("已出现  "+result.found.joinToString("、"),color=p.textPrimary)
                            if(result.missing.isNotEmpty()) Text("未出现  "+result.missing.joinToString("、"),color=p.textPrimary)
                            if(result.unclear.isNotEmpty()) Text("待核实  "+result.unclear.joinToString("、"),color=p.textSecondary)
                            Text("只检查字面线索，任务进展由你确认。",color=p.textSecondary,style=MaterialTheme.typography.bodySmall)
                        }
                        TextButton(onClick={vm.draft="";vm.complete=false;vm.checking="";vm.labels=""}) { Text("清空本机核对") }
                    }
                }
            } else {
                item {
                    SoulCard(Modifier.fillMaxWidth()) {
                        Text("图脉冲  ·  电脑共享",color=p.accentPrimary,style=MaterialTheme.typography.titleMedium)
                        Text("只显示已共享给配对设备的约定。电脑需运行 4.4。",color=p.textSecondary)
                        if(vm.exchanging) LinearProgressIndicator(Modifier.fillMaxWidth())
                        if(vm.message.isNotBlank()) Text(vm.message,color=p.textPrimary,modifier=Modifier.testTag("pulse_status"))
                        Row {
                            TextButton(onClick={vm.exchange()},enabled=!vm.exchanging){ Text("刷新") }
                            if(vm.retry!=null) TextButton(onClick={vm.exchange(vm.retry)},enabled=!vm.exchanging){ Text("重试原操作") }
                            if(state?.readOnly==false) TextButton(onClick={vm.action("rotate")},enabled=!vm.exchanging&&active>0){ Text("复核低热项") }
                        }
                        if(state!=null) Text(if(state!!.readOnly) "只读模式" else "待处理 $active 项",color=p.textSecondary)
                    }
                }
                if(state?.readOnly==false) item {
                    var adding by remember { mutableStateOf(false) }
                    SoulCard(Modifier.fillMaxWidth()) {
                        TextButton(onClick={adding=!adding}){ Text(if(adding) "收起" else "＋ 新建共享约定") }
                        if(adding) {
                            OutlinedTextField(vm.subject,{vm.subject=it.take(64)},label={Text("主题")},modifier=Modifier.fillMaxWidth())
                            OutlinedTextField(vm.title,{vm.title=it.take(160)},label={Text("约定")},modifier=Modifier.fillMaxWidth())
                            OutlinedTextField(vm.sharedLabels,{vm.sharedLabels=it.take(380)},label={Text("核对项，用逗号分隔")},modifier=Modifier.fillMaxWidth())
                            Text("只发送以上三项。不会发送本机草稿。",color=p.textSecondary)
                            Button(onClick={vm.action("create")},enabled=!vm.exchanging&&vm.title.isNotBlank()&&vm.subject.isNotBlank()&&vm.sharedLabels.isNotBlank()){
                                Text("保存到电脑并共享")
                            }
                        }
                    }
                }
                items(state?.items.orEmpty(),key={it.id}) { row ->
                    val editable = state?.readOnly==false&&!vm.exchanging
                    val status = when(row.state){
                        "open"->"待处理"
                        "done"->"已完成"
                        "later"->"延后至 "+DateFormat.getDateTimeInstance(DateFormat.SHORT,DateFormat.SHORT).format(Date(row.until))
                        "stopped"->"已停止"
                        else->"等待核实"
                    }
                    SoulCard(Modifier.fillMaxWidth()) {
                        Text(row.scope+"  ·  "+status+(if(state?.cold?.contains(row.id)==true) "  ·  本轮复核" else ""),color=p.accentPrimary)
                        Text(row.title,color=p.textPrimary,style=MaterialTheme.typography.titleMedium)
                        Text(row.checks.joinToString("  /  "),color=p.textSecondary)
                        if(row.state=="open") {
                            FlowRow {
                                TextButton(onClick={vm.labels=row.checks.joinToString("，");vm.checking=row.title;vm.complete=false;remote=false}){Text("本机核对")}
                                TextButton(onClick={vm.action("done",row)},enabled=editable){Text("已完成")}
                                TextButton(onClick={vm.action("later",row)},enabled=editable){Text("延后一天")}
                            }
                            FlowRow {
                                TextButton(onClick={vm.action("helpful",row)},enabled=editable&&row.feedback!="helpful"){Text(if(row.feedback=="helpful")"已记录帮助" else "有帮助")}
                                TextButton(onClick={vm.action("irrelevant",row)},enabled=editable&&row.feedback!="irrelevant"){Text("不适用")}
                                TextButton(onClick={vm.action("stop",row)},enabled=editable){Text("停止提醒")}
                            }
                        } else if(row.state!="stopped") {
                            TextButton(onClick={vm.action("reopen",row)},enabled=editable){Text("恢复待处理")}
                        }
                    }
                }
            }
        }
    }
}
