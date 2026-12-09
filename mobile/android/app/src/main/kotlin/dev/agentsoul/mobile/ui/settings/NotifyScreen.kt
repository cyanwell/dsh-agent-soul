package dev.agentsoul.mobile.ui.settings

import android.app.Application
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.core.NotifyEventSettings
import dev.agentsoul.mobile.core.NotifyKind
import dev.agentsoul.mobile.core.NotifySettings
import dev.agentsoul.mobile.core.NotifyStatus
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.core.SoundMode
import dev.agentsoul.mobile.core.TtsApiProvider
import dev.agentsoul.mobile.core.TtsAudioFormat
import dev.agentsoul.mobile.core.TtsEngine
import dev.agentsoul.mobile.ui.EngineVm
import dev.agentsoul.mobile.ui.ErrorLine
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import androidx.lifecycle.viewModelScope

class NotifyVm(app: Application) : EngineVm(app) {
    private val notifier get() = (getApplication<Application>() as AgentSoulApp).notifier
    private val _settings = MutableStateFlow<NotifySettings?>(null)
    val settings: StateFlow<NotifySettings?> = _settings.asStateFlow()
    private val _status = MutableStateFlow<NotifyStatus?>(null)
    val status: StateFlow<NotifyStatus?> = _status.asStateFlow()
    private val _fieldError = MutableStateFlow<Pair<String, String>?>(null)
    /** 保存被拒时 Rust 点名的字段（点分字段名，如 `tts.api.baseUrl`）和原因。 */
    val fieldError: StateFlow<Pair<String, String>?> = _fieldError.asStateFlow()
    private val _notice = MutableStateFlow<String?>(null)
    val notice: StateFlow<String?> = _notice.asStateFlow()
    private val _voices = MutableStateFlow<List<Pair<String, String>>>(emptyList())
    val voices: StateFlow<List<Pair<String, String>>> = _voices.asStateFlow()

    fun refresh() = io { e ->
        _settings.value = e.notifySettings()
        _status.value = e.notifyStatus()
        _voices.value = try { notifier.localVoices() } catch (x: Exception) { emptyList() }
    }

    fun save(s: NotifySettings) = io { e ->
        _fieldError.value = null
        try {
            _settings.value = e.setNotifySettings(s)
            _notice.value = "已保存"
        } catch (x: SoulException.Invalid) {
            _fieldError.value = x.field to x.detail
            throw x
        }
    }

    /** 密钥进密钥柜，不回显明文（规则同 API Key）。 */
    fun setKey(engine: TtsEngine, key: String) = io { e ->
        e.setTtsKey(engine, key)
        _status.value = e.notifyStatus()
        _notice.value = "密钥已加密保存"
    }

    fun clearKey(engine: TtsEngine) = io { e ->
        e.clearTtsKey(engine)
        _status.value = e.notifyStatus()
        _notice.value = "已清除密钥"
    }

    fun test(kind: NotifyKind) {
        notifier.test(kind)
        _notice.value = if (kind == NotifyKind.ATTENTION) "已试响「需要你操作」" else "已试响「任务完成」"
    }

    fun preview(text: String) {
        viewModelScope.launch(Dispatchers.IO) {
            val why = try {
                notifier.preview(text)
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                e.message ?: e.javaClass.simpleName
            }
            _notice.value = why?.let { "试听没成功：$it" } ?: "试听已播放"
        }
    }
}

/**
 * 提示与语音（电脑端 notify/panel.rs，UI-CONTRACT §1.7a）。该不该响由 Rust 判，界面只改设置和试听。
 * 和电脑端有意不同：没有 Edge 引擎、没有常用语音库、没有播放端选择（只有本机）。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun NotifyScreen(vm: NotifyVm = viewModel()) {
    val saved by vm.settings.collectAsStateWithLifecycle()
    val status by vm.status.collectAsStateWithLifecycle()
    val fieldError by vm.fieldError.collectAsStateWithLifecycle()
    val notice by vm.notice.collectAsStateWithLifecycle()
    val voices by vm.voices.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    val s0 = saved ?: return
    var s by remember(s0) { mutableStateOf(s0) }
    fun fe(field: String) = fieldError?.takeIf { it.first == field }?.second
    val dirty = s != s0

    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.pageMargin).testTag("notify_page"),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        ErrorLine(err) { vm.dismissError() }
        notice?.let { Text(it, style = Soul.type.caption, modifier = Modifier.testTag("notify_notice")) }

        SoulCard {
            CardTitle("提示音") { Switch(checked = s.enabled, onCheckedChange = { s = s.copy(enabled = it) }, modifier = Modifier.testTag("notify_enabled")) }
            Text("音量 ${s.volume}", style = Soul.type.caption)
            Slider(value = s.volume.toFloat(), onValueChange = { s = s.copy(volume = it.toInt().toUInt()) }, valueRange = 0f..100f)
            NumField("两次提示至少间隔（秒，0～3600）", s.cooldownSec, fe("cooldownSec")) { s = s.copy(cooldownSec = it) }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { vm.test(NotifyKind.ATTENTION) }, modifier = Modifier.testTag("notify_test_attention")) { Text("测试：需要你操作") }
                OutlinedButton(onClick = { vm.test(NotifyKind.DONE) }, modifier = Modifier.testTag("notify_test_done")) { Text("测试：完成") }
            }
            Text("测试用的是已保存的设置。勿扰模式下不出声。", style = Soul.type.micro)
        }

        EventCard("需要你操作时（ask_user、审批、回合停在半路）", "attention", s.attention, { s = s.copy(attention = it) }, ::fe)
        EventCard("任务完成时", "done", s.done, { s = s.copy(done = it) }, ::fe)
        SoulCard {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("自主回合做完也响", style = Soul.type.body)
                    Text("默认关", style = Soul.type.caption)
                }
                Switch(checked = s.includeAutonomy, onCheckedChange = { s = s.copy(includeAutonomy = it) })
            }
        }

        // —— 语音引擎 ——
        SoulCard {
            CardTitle("语音播报引擎")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                listOf(TtsEngine.LOCAL to "本机语音", TtsEngine.BREEZEBLUE to "BreezeBlue", TtsEngine.API to "在线 API").forEach { (e, l) ->
                    SoulChip(l, selected = s.tts.engine == e, onClick = { s = s.copy(tts = s.tts.copy(engine = e)) }, modifier = Modifier.testTag("tts_engine_${e.name}"))
                }
            }
            when (s.tts.engine) {
                TtsEngine.LOCAL -> {
                    val loc = s.tts.local
                    Text("本机语音", style = Soul.type.caption)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        SoulChip("系统默认", selected = loc.voice.isEmpty(), onClick = { s = s.copy(tts = s.tts.copy(local = loc.copy(voice = ""))) })
                        voices.take(12).forEach { (name, lang) ->
                            SoulChip("$name（$lang）", selected = loc.voice == name, onClick = { s = s.copy(tts = s.tts.copy(local = loc.copy(voice = name))) })
                        }
                    }
                    Text("语速 ${loc.rate}（-10～10）", style = Soul.type.caption)
                    Slider(value = loc.rate.toFloat(), onValueChange = { s = s.copy(tts = s.tts.copy(local = loc.copy(rate = it.toInt()))) }, valueRange = -10f..10f, steps = 19)
                    Text("语音音量 ${loc.volume}", style = Soul.type.caption)
                    Slider(value = loc.volume.toFloat(), onValueChange = { s = s.copy(tts = s.tts.copy(local = loc.copy(volume = it.toInt().toUInt()))) }, valueRange = 0f..100f)
                }
                TtsEngine.BREEZEBLUE -> {
                    val b = s.tts.breezeblue
                    TextIn("服务地址（空着用默认）", b.baseUrl, fe("tts.breezeblue.baseUrl"), KeyboardType.Uri) { s = s.copy(tts = s.tts.copy(breezeblue = b.copy(baseUrl = it))) }
                    TextIn("音色 ID（中文）", b.voiceId, fe("tts.breezeblue.voiceId")) { s = s.copy(tts = s.tts.copy(breezeblue = b.copy(voiceId = it))) }
                    TextIn("音色 ID（英文，可空）", b.voiceIdEn, fe("tts.breezeblue.voiceIdEn")) { s = s.copy(tts = s.tts.copy(breezeblue = b.copy(voiceIdEn = it))) }
                    TextIn("音色 ID（日文，可空）", b.voiceIdJa, fe("tts.breezeblue.voiceIdJa")) { s = s.copy(tts = s.tts.copy(breezeblue = b.copy(voiceIdJa = it))) }
                    Text("稳定度 %.2f".format(b.stability), style = Soul.type.caption)
                    Slider(value = b.stability, onValueChange = { s = s.copy(tts = s.tts.copy(breezeblue = b.copy(stability = it))) }, valueRange = 0f..1f)
                    Text("相似度 %.2f".format(b.similarityBoost), style = Soul.type.caption)
                    Slider(value = b.similarityBoost, onValueChange = { s = s.copy(tts = s.tts.copy(breezeblue = b.copy(similarityBoost = it))) }, valueRange = 0f..1f)
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("念之前去掉 Markdown 记号", style = Soul.type.body, modifier = Modifier.weight(1f))
                        Switch(checked = b.cleanMarkdown, onCheckedChange = { s = s.copy(tts = s.tts.copy(breezeblue = b.copy(cleanMarkdown = it))) })
                    }
                    KeyBox(TtsEngine.BREEZEBLUE, status?.breezeblueHasKey == true, status?.breezeblueKeyNeedsReentry == true, vm)
                }
                TtsEngine.API -> {
                    val a = s.tts.api
                    Text("协议", style = Soul.type.caption)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        TtsApiProvider.entries.forEach { pv -> SoulChip(pv.name.lowercase(), selected = a.provider == pv, onClick = { s = s.copy(tts = s.tts.copy(api = a.copy(provider = pv))) }) }
                    }
                    status?.presets?.firstOrNull { it.provider == a.provider }?.let { pre ->
                        TextButton(onClick = { s = s.copy(tts = s.tts.copy(api = a.copy(baseUrl = pre.baseUrl, model = pre.model, voice = pre.voice, format = pre.format))) }) {
                            Text("套用「${pre.name}」模板")
                        }
                        if (pre.note.isNotBlank()) Text(pre.note, style = Soul.type.micro)
                    }
                    TextIn("Base URL", a.baseUrl, fe("tts.api.baseUrl"), KeyboardType.Uri) { s = s.copy(tts = s.tts.copy(api = a.copy(baseUrl = it))) }
                    TextIn("模型", a.model, fe("tts.api.model")) { s = s.copy(tts = s.tts.copy(api = a.copy(model = it))) }
                    TextIn("音色", a.voice, fe("tts.api.voice")) { s = s.copy(tts = s.tts.copy(api = a.copy(voice = it))) }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        TtsAudioFormat.entries.forEach { f -> SoulChip(f.name.lowercase(), selected = a.format == f, onClick = { s = s.copy(tts = s.tts.copy(api = a.copy(format = f))) }) }
                    }
                    KeyBox(TtsEngine.API, status?.apiHasKey == true, status?.apiKeyNeedsReentry == true, vm)
                }
            }
            var sample by remember { mutableStateOf("你好，我是你的 AgentSoul。") }
            OutlinedTextField(value = sample, onValueChange = { sample = it }, label = { Text("试听文字") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedButton(onClick = { vm.preview(sample) }, enabled = sample.isNotBlank(), modifier = Modifier.testTag("tts_preview")) { Text("立即试听（用已保存的引擎）") }
        }

        fieldError?.let { (f, d) -> Text("$f：$d", style = Soul.type.caption.copy(color = Soul.palette.err), modifier = Modifier.testTag("notify_field_error")) }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { vm.save(s) }, enabled = dirty, modifier = Modifier.testTag("notify_save")) { Text("保存") }
            OutlinedButton(onClick = { s = s0 }, enabled = dirty) { Text("还原") }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun EventCard(
    title: String,
    key: String,
    e: NotifyEventSettings,
    onChange: (NotifyEventSettings) -> Unit,
    fe: (String) -> String?,
) {
    SoulCard {
        CardTitle(title) { Switch(checked = e.enabled, onCheckedChange = { onChange(e.copy(enabled = it)) }, modifier = Modifier.testTag("notify_${key}_enabled")) }
        NumField("回合至少多长才响（秒）", e.minTurnSec, fe("$key.minTurnSec")) { onChange(e.copy(minTurnSec = it)) }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            SoulChip("默认提示音", selected = e.mode == SoundMode.CHIME, onClick = { onChange(e.copy(mode = SoundMode.CHIME)) })
            SoulChip("念一句话", selected = e.mode == SoundMode.TTS, onClick = { onChange(e.copy(mode = SoundMode.TTS)) }, modifier = Modifier.testTag("notify_${key}_tts"))
        }
        if (e.mode == SoundMode.TTS) {
            TextIn("播报文字（≤500 字）", e.text, fe("$key.text")) { onChange(e.copy(text = it)) }
        }
    }
}

@Composable
private fun TextIn(label: String, value: String, error: String?, type: KeyboardType = KeyboardType.Text, onChange: (String) -> Unit) {
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label) },
        isError = error != null,
        supportingText = error?.let { { Text(it) } },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = type),
        modifier = Modifier.fillMaxWidth(),
    )
}

@Composable
private fun NumField(label: String, value: UInt, error: String?, onChange: (UInt) -> Unit) {
    var text by remember(value) { mutableStateOf(value.toString()) }
    OutlinedTextField(
        value = text,
        onValueChange = { t ->
            text = t.filter { it.isDigit() }.take(6)
            text.toUIntOrNull()?.let(onChange)
        },
        label = { Text(label) },
        isError = error != null,
        supportingText = error?.let { { Text(it) } },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
        modifier = Modifier.fillMaxWidth(),
    )
}

/** 密钥：只在输入框里待到点「保存密钥」，提交后立刻清空；不回显明文（UI-CONTRACT §3.1 第 4 条）。 */
@Composable
private fun KeyBox(engine: TtsEngine, has: Boolean, needsReentry: Boolean, vm: NotifyVm) {
    val key = remember(engine) { TextFieldState() }
    // 存过但解不开（比如换机、Keystore 被清）：提示重新输入，样式同供应商页的 KeyState.NeedsReentry
    if (needsReentry) {
        Text("密钥需要重新输入（存过，但现在解不开）", style = Soul.type.caption.copy(color = Soul.palette.err), modifier = Modifier.testTag("tts_key_reentry_${engine.name}"))
    }
    OutlinedSecureTextField(
        state = key,
        label = {
            Text(
                when {
                    needsReentry -> "密钥（需要重新输入）"
                    has -> "密钥（已保存；重新填会覆盖）"
                    else -> "密钥（只存加密后的密文）"
                },
            )
        },
        isError = needsReentry,
        modifier = Modifier.fillMaxWidth().testTag("tts_key_${engine.name}"),
    )
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(onClick = {
            vm.setKey(engine, key.text.toString())
            key.clearText()
        }) { Text("保存密钥") }
        if (has || needsReentry) OutlinedButton(onClick = { vm.clearKey(engine) }) { Text("清除密钥") }
    }
}
