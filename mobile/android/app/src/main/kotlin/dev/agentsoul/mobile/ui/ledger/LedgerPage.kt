package dev.agentsoul.mobile.ui.ledger

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.agentsoul.mobile.ui.ErrorLine
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.ledgerTypeLabel
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlinx.coroutines.delay

/** 检索框停手多久才去查。 */
private const val SEARCH_DEBOUNCE_MS = 400L

/**
 * 账本页（对应电脑端《墨》账本管理：统计、按类型筛选、正文 / 感受 / 门牌检索、指定写入会话）。
 *
 * 整页一个列表：标题、写一条、账本概况、筛选和检索、各行一起滚。「写一条」放在概况前面：
 * 小屏、横屏或键盘弹出时，「追加」按钮不会被上面的东西挤出屏幕。
 *
 * [onOpenRef] 是点门牌（如 `墨:12`、`v4log:…`）时的回调，交出去的是门牌原文；不给就只标出来、不能点。
 */
@Composable
fun LedgerPage(vm: LedgerVm, onOpenRef: ((String) -> Unit)?) {
    val list by vm.list.collectAsStateWithLifecycle()
    val stats by vm.stats.collectAsStateWithLifecycle()
    val filter by vm.filter.collectAsStateWithLifecycle()
    val writers by vm.writers.collectAsStateWithLifecycle()
    val writerId by vm.writerId.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    val notice by vm.notice.collectAsStateWithLifecycle()
    val ledgerName by vm.ledgerName.collectAsStateWithLifecycle()
    var type by rememberSaveable { mutableStateOf("fact") }
    var text by rememberSaveable { mutableStateOf("") }
    var ref by rememberSaveable { mutableStateOf("") }
    var feel by rememberSaveable { mutableStateOf("") }
    // 检索框里正在打的字；交给 ViewModel 的是去抖之后的
    var query by rememberSaveable { mutableStateOf(vm.filter.value.keyword) }
    var menu by remember { mutableStateOf(false) }
    // 进账本页就刷新（统计、写入者、列表）；写入成功后 ViewModel 自己再刷
    LaunchedEffect(Unit) { vm.refresh() }
    // 去抖：停手 400ms 才查；清空时马上回到不检索
    LaunchedEffect(query) {
        if (query.isNotBlank()) delay(SEARCH_DEBOUNCE_MS)
        vm.setKeyword(query)
    }
    // 选的会话不在了（归档、删除）就回到默认：最近活动的会话
    val writer = writers.firstOrNull { it.sessionId == writerId } ?: writers.firstOrNull()
    val titles = remember(writers) { writers.associate { actorKey(it.actorUuid) to it.title } }
    val st = stats

    // 整页一个列表：标题、写一条、概况、筛选、各行一起滚。小屏或键盘弹出时，列表不会被表单挤没
    LazyColumn(Modifier.fillMaxSize().testTag("ledger_list")) {
        item(key = "title") {
            Text(
                "$ledgerName · 共 ${st?.total ?: 0uL} 行 · 只追加、不能改",
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.padding(start = SoulSpacing.gutter, end = SoulSpacing.gutter, top = SoulSpacing.m).testTag("ledger_title"),
            )
        }
        item(key = "form") {
            SoulCard(Modifier.fillMaxWidth().padding(SoulSpacing.m), padding = 0.dp) {
                Column(Modifier.padding(SoulSpacing.gutter), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("写一条：", style = MaterialTheme.typography.titleSmall)
                        Box {
                            OutlinedButton(onClick = { menu = true }, modifier = Modifier.testTag("ledger_type")) { Text("${ledgerTypeLabel(type)}（$type）") }
                            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                                LEDGER_WRITE_TYPES.forEach { t ->
                                    DropdownMenuItem(text = { Text("${ledgerTypeLabel(t)}（$t）") }, onClick = { type = t; menu = false }, modifier = Modifier.testTag("ledger_type_$t"))
                                }
                            }
                        }
                    }
                    // 选中类型的说明：承诺、主导照旧给闸门提示，其余给一句话说明
                    Text(
                        when (type) {
                            "promise" -> "承诺：从这里写算你本人签字。它必须由当前主导（lead）的会话写，否则闸门会拦下。"
                            "lead" -> "主导要写明「第 N 代」，并引用一行（下面填行号，如 1）。"
                            else -> ledgerTypeHint(type)
                        },
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.testTag("ledger_type_hint"),
                    )
                    // 最多显示 6 行、超出在框内滚动：写长了也不会把「追加」按钮挤出屏幕
                    OutlinedTextField(value = text, onValueChange = { text = it }, label = { Text("正文") }, maxLines = 6, modifier = Modifier.fillMaxWidth().testTag("ledger_text"))
                    // 引用和感受并排（同电脑端写入表单），少占一行
                    Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                        OutlinedTextField(
                            value = ref,
                            onValueChange = { ref = it },
                            label = { Text("引用（可选）") },
                            placeholder = { Text("行号如 1，或门牌", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            singleLine = true,
                            modifier = Modifier.weight(1f).testTag("ledger_ref"),
                        )
                        OutlinedTextField(
                            value = feel,
                            onValueChange = { feel = it },
                            label = { Text("感受（可选）") },
                            placeholder = { Text("当时的体感、直觉", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            maxLines = 3,
                            modifier = Modifier.weight(1f).testTag("ledger_feel"),
                        )
                    }
                    if (type == "promise") PromiseWriterCheck(writers, writer, st?.let { it.currentLeadRow != null }, vm::pickWriter)
                    // 写入者和「追加」同一行
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                        WriterPicker(writers, writer, vm::pickWriter, Modifier.weight(1f))
                        Button(
                            onClick = {
                                val w = writer
                                if (w != null) {
                                    vm.append(type, text, ref, feel, w.sessionId) {
                                        // 写成功才清空；被闸门拦下时原文留着，改了再交
                                        text = ""
                                        ref = ""
                                        feel = ""
                                    }
                                }
                            },
                            enabled = text.isNotBlank() && writer != null,
                            modifier = Modifier.testTag("ledger_append"),
                        ) { Text("追加") }
                    }
                    ErrorLine(err) { vm.dismissError() }
                    notice?.let { Text(it, style = MaterialTheme.typography.labelSmall) }
                }
            }
        }
        item(key = "stats") {
            LedgerStatsCard(st, ledgerName, onOpenRef, Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.m))
        }
        item(key = "filters") {
            LedgerFilterBar(
                stats = st,
                filter = filter,
                onType = vm::setType,
                query = query,
                onQuery = { query = it },
                modifier = Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.m, vertical = SoulSpacing.s),
            )
        }
        item(key = "list_head") { ListHead(list, filter, loaded = st != null) }
        items(list.rows, key = { it.rowId.toLong() }) { e ->
            LedgerRow(
                e = e,
                ledgerName = ledgerName,
                writerTitle = e.actorSession?.let { titles[actorKey(it)] },
                isCurrentLead = st?.currentLeadRow == e.rowId,
                onOpenRef = onOpenRef,
            )
        }
        if (list.remaining > 0uL) {
            item(key = "more") {
                OutlinedButton(
                    onClick = { vm.loadOlder() },
                    enabled = !list.loading,
                    modifier = Modifier.padding(horizontal = SoulSpacing.gutter, vertical = SoulSpacing.s).testTag("ledger_more"),
                ) { Text("再往前翻（还有 ${list.remaining} 行没翻）") }
            }
        }
    }
}

/** 列表上方一句话：在翻、没找到、按什么条件列出了几条、往前还剩多少。不筛选、有行时不占地方。 */
@Composable
private fun ListHead(list: LedgerList, filter: LedgerFilter, loaded: Boolean) {
    val cond = listOfNotNull(
        filter.entryType?.let { "「${ledgerTypeLabel(it)}」" },
        filter.keyword.takeIf { it.isNotEmpty() }?.let { "含「$it」" },
    ).joinToString("、")
    val line = when {
        !loaded || (list.loading && list.rows.isEmpty()) -> "读取中…"
        list.rows.isEmpty() && filter.active ->
            if (list.remaining > 0uL) "筛选 $cond：往前翻了一段还没找到，可以接着往前翻" else "筛选 $cond：没找到"
        list.rows.isEmpty() -> "账本还是空的"
        filter.active ->
            "筛选 $cond：列出 ${list.rows.size} 条" + if (list.remaining > 0uL) "（往前还有 ${list.remaining} 行没翻）" else "（已经翻到第 1 行）"
        else -> null
    }
    line?.let {
        Text(
            it,
            style = Soul.type.caption,
            modifier = Modifier.padding(horizontal = SoulSpacing.gutter, vertical = SoulSpacing.xs).testTag("ledger_list_head"),
        )
    }
}
