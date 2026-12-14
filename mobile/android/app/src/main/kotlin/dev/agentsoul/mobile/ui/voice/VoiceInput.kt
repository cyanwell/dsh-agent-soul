package dev.agentsoul.mobile.ui.voice

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.core.content.ContextCompat
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.theme.Soul
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * 语音输入（v4.2.4 对齐 H-12；电脑端是 `plugins/live-voice` 的 VAD + ASR，手机上直接用系统的 [SpeechRecognizer]）。
 *
 * - **默认关**，在「设置 → 语音输入」打开（[VoicePrefs]，只存本机）。打开时说清楚：识别可能由系统的语音服务联网完成，
 *   我们这边不接任何要 Key 的服务、不引新依赖、不录音存盘。
 * - 输入框旁边一个话筒按钮：点一下开始听，再点一下停；识别出来的文字**追加到输入框**，不自动发送，用户看过再发。
 * - 第一次用时申请麦克风权限（RECORD_AUDIO）；系统没有可用的识别服务时按钮置灰并提示。
 * - 识别的语言跟系统语言走（不传 EXTRA_LANGUAGE），说中文的用户系统一般是中文。
 */
class VoicePrefs private constructor(context: Context) {
    private val sp = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)
    private val _enabled = MutableStateFlow(sp.getBoolean(K_ENABLED, false))
    val enabled: StateFlow<Boolean> = _enabled.asStateFlow()

    fun setEnabled(on: Boolean) {
        sp.edit().putBoolean(K_ENABLED, on).apply()
        _enabled.value = on
    }

    companion object {
        private const val FILE = "voice"
        private const val K_ENABLED = "voice_input_enabled"

        @Volatile
        private var instance: VoicePrefs? = null

        fun get(context: Context): VoicePrefs =
            instance ?: synchronized(this) { instance ?: VoicePrefs(context.applicationContext).also { instance = it } }
    }
}

/** 听写的状态。 */
sealed interface VoiceState {
    data object Idle : VoiceState
    /** 正在听；[partial] 是识别到一半的文字（可能为空）。 */
    data class Listening(val partial: String) : VoiceState
    data class Failed(val message: String) : VoiceState
}

/** 系统识别器的错误码 → 给人看的一句话。 */
internal fun voiceErrorText(code: Int): String = when (code) {
    SpeechRecognizer.ERROR_NO_MATCH, SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> "没听清，再说一次试试"
    SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "没有麦克风权限"
    SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT -> "系统语音服务连不上网"
    SpeechRecognizer.ERROR_RECOGNIZER_BUSY -> "系统语音服务正忙，稍后再试"
    SpeechRecognizer.ERROR_AUDIO -> "麦克风读不到声音"
    SpeechRecognizer.ERROR_CLIENT -> "已停止"
    else -> "语音识别出错（$code）"
}

/** 一个会话页一份的听写控制器：管系统识别器的生命周期。 */
class VoiceController(private val context: Context, private val onText: (String) -> Unit) {
    var state by mutableStateOf<VoiceState>(VoiceState.Idle)
        private set
    private var recognizer: SpeechRecognizer? = null

    val available: Boolean get() = SpeechRecognizer.isRecognitionAvailable(context)

    fun start() {
        if (state is VoiceState.Listening) return
        if (!available) {
            state = VoiceState.Failed("这台手机没有可用的系统语音识别服务")
            return
        }
        val r = recognizer ?: SpeechRecognizer.createSpeechRecognizer(context).also { recognizer = it }
        r.setRecognitionListener(object : RecognitionListener {
            override fun onReadyForSpeech(params: Bundle?) {}
            override fun onBeginningOfSpeech() {}
            override fun onRmsChanged(rmsdB: Float) {}
            override fun onBufferReceived(buffer: ByteArray?) {}
            override fun onEndOfSpeech() {}
            override fun onEvent(eventType: Int, params: Bundle?) {}
            override fun onPartialResults(partialResults: Bundle?) {
                val t = partialResults?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull().orEmpty()
                if (state is VoiceState.Listening) state = VoiceState.Listening(t)
            }
            override fun onResults(results: Bundle?) {
                val t = results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()?.trim().orEmpty()
                state = VoiceState.Idle
                if (t.isNotEmpty()) onText(t)
            }
            override fun onError(error: Int) {
                state = if (error == SpeechRecognizer.ERROR_CLIENT) VoiceState.Idle else VoiceState.Failed(voiceErrorText(error))
            }
        })
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
            .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            .putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
        state = VoiceState.Listening("")
        runCatching { r.startListening(intent) }.onFailure { state = VoiceState.Failed("启动语音识别失败") }
    }

    /** 说完了：让识别器把已经听到的交出来（结果走 onResults）。 */
    fun stop() {
        recognizer?.stopListening()
    }

    fun dispose() {
        recognizer?.destroy()
        recognizer = null
        state = VoiceState.Idle
    }
}

/**
 * 输入框旁边的话筒按钮。没打开语音输入时什么都不画（调用方也可以干脆不放）。
 * [onText] 收到一段识别结果，由调用方追加进输入框。
 */
@Composable
fun VoiceInputButton(enabled: Boolean, onText: (String) -> Unit, modifier: Modifier = Modifier) {
    val ctx = LocalContext.current
    val latest by rememberUpdatedState(onText)
    val controller = remember { VoiceController(ctx.applicationContext) { latest(it) } }
    DisposableEffect(controller) { onDispose { controller.dispose() } }
    val askMic = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) controller.start()
    }
    val p = Soul.palette
    val listening = controller.state is VoiceState.Listening
    val usable = enabled && controller.available
    IconButton(
        onClick = {
            when {
                listening -> controller.stop()
                ContextCompat.checkSelfPermission(ctx, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED -> controller.start()
                else -> askMic.launch(Manifest.permission.RECORD_AUDIO)
            }
        },
        enabled = usable,
        modifier = modifier.testTag("chat_voice"),
    ) {
        val desc = when (val s = controller.state) {
            is VoiceState.Listening -> if (s.partial.isBlank()) "正在听，点一下结束" else "正在听：${s.partial}"
            is VoiceState.Failed -> "语音输入：${s.message}"
            VoiceState.Idle -> if (controller.available) "语音输入" else "这台手机没有可用的系统语音识别服务"
        }
        Icon(SoulIcons.Mic, contentDescription = desc, tint = if (listening) p.accentPrimary else if (usable) p.textSecondary else p.textMuted.copy(alpha = 0.5f))
    }
}

/** 输入框里的语音位：设置里打开了才画话筒。 */
@Composable
fun VoiceSlot(onText: (String) -> Unit) {
    val ctx = LocalContext.current
    val prefs = remember { VoicePrefs.get(ctx) }
    val on by prefs.enabled.collectAsState()
    if (on) VoiceInputButton(enabled = true, onText = onText)
}

/** 「设置 → 语音输入」一节的内容（标题和卡片由设置页给）。 */
@Composable
fun VoiceSettingContent() {
    val ctx = LocalContext.current
    val prefs = remember { VoicePrefs.get(ctx) }
    val on by prefs.enabled.collectAsState()
    val available = remember { SpeechRecognizer.isRecognitionAvailable(ctx) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text("在输入框旁边显示话筒", style = Soul.type.body)
            Text("点话筒说话，识别出的文字放进输入框，你看过再发。用的是手机系统自带的语音识别，不接别的服务。", style = Soul.type.caption)
        }
        Switch(checked = on, onCheckedChange = { prefs.setEnabled(it) }, enabled = available || on, modifier = Modifier.testTag("voice_switch"))
    }
    Text("识别可能由系统的语音服务联网完成（取决于手机厂商和系统设置）；我们这边不录音存盘，也不把声音发给模型服务。", style = Soul.type.micro)
    if (!available) Text("这台手机没有可用的系统语音识别服务，暂时用不了。", style = Soul.type.micro.copy(color = Soul.palette.warn))
}
