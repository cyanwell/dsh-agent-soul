package dev.agentsoul.mobile.ui.remote

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.describe
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** 预设档（秒）：0 = 关掉。合法值是 0 或 10..3600（FFI 20 §1.20 E）。 */
internal val SYNC_PRESETS = listOf(0u to "关", 30u to "30 秒", 60u to "1 分钟", 300u to "5 分钟")

/** 自定义输入合不合法：0 或 10..3600；不合法返回 null（界面给的就是用户选的，不悄悄夹值）。 */
internal fun parseSyncSecs(raw: String): UInt? {
    val n = raw.trim().toUIntOrNull() ?: return null
    return if (n == 0u || n in 10u..3600u) n else null
}

/** 间隔的说法。 */
internal fun syncLabel(secs: UInt): String = when {
    secs == 0u -> "关掉了（只在连上、切会话时同步）"
    secs < 60u -> "每 $secs 秒"
    secs % 60u == 0u -> "每 ${secs / 60u} 分钟"
    else -> "每 $secs 秒"
}

/**
 * 远程连接页高级区「定时同步」（dshgo，FFI 20 §1.20 E）：连着电脑时，每隔多久补拉一次电脑那边的新消息。
 * 存在 link.json，连之前就能设；已连着时立即按新间隔重新计时。测试标签：remote_sync_<秒>、remote_sync_custom、remote_sync_save。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RemoteSyncIntervalRow() {
    val ctx = LocalContext.current
    val holder = remember { (ctx.applicationContext as AgentSoulApp).engineHolder }
    val scope = rememberCoroutineScope()
    var current by remember { mutableStateOf<UInt?>(null) }
    var custom by remember { mutableStateOf("") }
    LaunchedEffect(Unit) { current = withContext(Dispatchers.IO) { holder.engine().remoteSyncInterval() } }

    fun set(secs: UInt) {
        scope.launch {
            try {
                withContext(Dispatchers.IO) { holder.engine().setRemoteSyncInterval(secs) }
                current = secs
                custom = ""
                Toasts.show("定时同步：${syncLabel(secs)}")
            } catch (e: SoulException) {
                Toasts.show(describe(e), ok = false)
            }
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(SoulSpacing.s), modifier = Modifier.fillMaxWidth()) {
        Text("定时同步", style = Soul.type.body)
        Text(current?.let { "现在：${syncLabel(it)}" } ?: "读取中…", style = Soul.type.caption)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
            SYNC_PRESETS.forEach { (secs, label) ->
                SoulChip(label, selected = current == secs, onClick = { set(secs) }, modifier = Modifier.testTag("remote_sync_$secs"))
            }
        }
        val parsed = parseSyncSecs(custom)
        OutlinedTextField(
            value = custom,
            onValueChange = { custom = it.filter { c -> c.isDigit() }.take(5) },
            label = { Text("自定义（秒，0 或 10～3600）") },
            isError = custom.isNotEmpty() && parsed == null,
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            modifier = Modifier.fillMaxWidth().testTag("remote_sync_custom"),
        )
        TextButton(onClick = { parsed?.let { set(it) } }, enabled = parsed != null, modifier = Modifier.testTag("remote_sync_save")) { Text("用这个间隔") }
        Text("连着电脑时，每隔这么久补拉一次电脑那边的新消息；关掉就只在连上、切会话时同步。已连着时马上按新间隔重新计时。", style = Soul.type.micro)
    }
}
