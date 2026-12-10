package dev.agentsoul.mobile.ui.probe

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.core.BootstrapReport
import dev.agentsoul.mobile.core.DoctorMode
import dev.agentsoul.mobile.core.EngineInfo
import dev.agentsoul.mobile.core.EngineStatus
import dev.agentsoul.mobile.core.InternalException
import dev.agentsoul.mobile.core.LedgerDraft
import dev.agentsoul.mobile.core.LedgerEntryView
import dev.agentsoul.mobile.core.LedgerQuery
import dev.agentsoul.mobile.core.LlmReadiness
import dev.agentsoul.mobile.core.ModelSelection
import dev.agentsoul.mobile.core.ProbeInput
import dev.agentsoul.mobile.core.ProviderView
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.core.TurnHandle
import dev.agentsoul.mobile.engine.TurnSession
import dev.agentsoul.mobile.engine.TurnUiState
import dev.agentsoul.mobile.ui.providers.pickEffort
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.security.KeyStore

/** 账本卡片的状态。 */
data class LedgerUi(
    val status: EngineStatus? = null,
    val bootstrap: BootstrapReport? = null,
    /** 最近几行，新的在前。 */
    val recent: List<LedgerEntryView> = emptyList(),
)

/** 供应商卡片的状态（绝不含密钥原文）。 */
data class ProviderUi(
    val readiness: LlmReadiness? = null,
    val providers: List<ProviderView> = emptyList(),
    /** 最近一次探测到的模型。 */
    val probed: List<String> = emptyList(),
    val probedFor: String? = null,
)

/** 探针页的状态：P0 逐项验证 Rust → UniFFI → Kotlin/Compose 这条链，P1 加上账本和快检（DESIGN.md v0.2 §8）。 */
class ProbeViewModel(app: Application) : AndroidViewModel(app) {

    private val holder = (app as AgentSoulApp).engineHolder

    private val _info = MutableStateFlow<EngineInfo?>(null)
    val info: StateFlow<EngineInfo?> = _info.asStateFlow()

    private val _log = MutableStateFlow<List<String>>(emptyList())
    val log: StateFlow<List<String>> = _log.asStateFlow()

    private val _turn = MutableStateFlow(TurnUiState())
    val turn: StateFlow<TurnUiState> = _turn.asStateFlow()

    private val _ledger = MutableStateFlow(LedgerUi())
    val ledger: StateFlow<LedgerUi> = _ledger.asStateFlow()

    private val _providers = MutableStateFlow(ProviderUi())
    val providers: StateFlow<ProviderUi> = _providers.asStateFlow()

    val readOnly = holder.events.readOnly

    /** 引擎推过来的体检报告（不是 runDoctor 的返回值），用来验证推送这条路。 */
    val doctor = holder.events.lastDoctor

    private var handle: TurnHandle? = null
    private var collectJob: Job? = null

    init {
        viewModelScope.launch(Dispatchers.IO) {
            val t0 = SystemClock.elapsedRealtime()
            runCatching { holder.engine() }
                .onSuccess { engine ->
                    _info.value = engine.info()
                    add("引擎已打开，用时 ${SystemClock.elapsedRealtime() - t0} 毫秒")
                    val b = engine.bootstrapReport()
                    _ledger.update { it.copy(bootstrap = b) }
                    add("首装：新建 ${b.created.size} 项，已有 ${b.skipped.size} 项" + (b.seedError?.let { "，种子没写成：$it" } ?: ""))
                    refreshLedger(engine)
                    refreshProviders(engine)
                }
                .onFailure { add("打开引擎失败 → ${it.describe()}") }
        }
    }

    fun ping() = run("同步调用 debugPing") { it.debugPing() }

    fun pingAsync() = run("suspend 调用 debugPingAsync") { engine ->
        val t0 = SystemClock.elapsedRealtime()
        val r = engine.debugPingAsync(300uL)
        "$r（Kotlin 侧等了 ${SystemClock.elapsedRealtime() - t0} 毫秒）"
    }

    fun startDemo() {
        viewModelScope.launch(Dispatchers.IO) {
            if (handle?.isFinished() == false) {
                add("演示回合还在跑，先等它结束或取消")
                return@launch
            }
            handle?.close()
            val session = TurnSession()
            collectJob?.cancel()
            collectJob = viewModelScope.launch { session.ui.collect { _turn.value = it } }
            runCatching { holder.engine().debugDemoTurn(session) }
                .onSuccess { handle = it }
                .onFailure { add("启动演示回合失败 → ${it.describe()}") }
        }
    }

    fun cancelDemo() {
        viewModelScope.launch(Dispatchers.IO) {
            handle?.cancel()
            handle?.cancel()   // 幂等：第二次调用不应有任何效果
        }
    }

    fun cipherRoundtrip() = run("密钥往返（Rust 调 Kotlin 的 Keystore）") { engine ->
        val ok = engine.debugCipherRoundtrip("sk-p0-探针-${System.nanoTime()}")
        if (ok) "一致" else "不一致！"
    }

    fun tlsSelftest() = run("TLS 自检") { it.debugTlsSelftest() }

    fun fail(code: String) = run("错误映射 $code") { engine ->
        engine.debugFail(code)
        "（不应走到这里）"
    }

    fun panic() = run("故意 panic") { engine ->
        engine.debugPanic()
        "（不应走到这里）"
    }

    fun echo(text: String) = add("中文输入框：收到 ${text.codePointCount(0, text.length)} 个字符")

    // —— P1：账本与快检 ——

    fun quickCheck() = run("快检") { engine ->
        val r = engine.runDoctor(DoctorMode.FAST)
        "${r.overall}：ok ${r.counts.ok} · warn ${r.counts.warn} · error ${r.counts.error} · 未实现 ${r.counts.pending} · 用时 ${r.ms} 毫秒"
    }

    /** 把输入框里的文字写成一条 fact（空着就写一条默认的）。界面上的写入算用户本人。 */
    fun appendFact(text: String) = run("写一条 fact") { engine ->
        val body = text.trim().ifEmpty { "探针写入：${System.currentTimeMillis()}" }
        val e = engine.ledgerAppend(
            LedgerDraft(
                entryType = "fact",
                text = body,
                ledgerRef = null,
                feel = null,
                actorUuid = PROBE_ACTOR,
                audience = null,
                scene = null,
            ),
        )
        refreshLedger(engine)
        "第 ${e.rowId} 行（${e.text.codePointCount(0, e.text.length)} 个字符，受众 ${e.audience}）"
    }

    fun stress() = run("压力写 50 条") { engine ->
        val t0 = SystemClock.elapsedRealtime()
        val n = engine.debugStressLedger(50u)
        refreshLedger(engine)
        "写成 $n 条，用时 ${SystemClock.elapsedRealtime() - t0} 毫秒"
    }

    // —— P2：供应商与密钥 ——

    /** 存 key：明文只经过这一次调用，进 Keystore 加密后就丢掉（界面上的输入框随即清空）。 */
    fun saveKey(provider: String, key: String) = run("保存 key") { engine ->
        engine.setApiKey(provider.trim(), key)
        refreshProviders(engine)
        "已加密存入 Keystore（${provider.trim()}），明文不落盘"
    }

    fun clearKey(provider: String) = run("清除 key") { engine ->
        engine.clearApiKey(provider.trim())
        refreshProviders(engine)
        "已删除 ${provider.trim()} 的 key"
    }

    fun testProvider(provider: String) = run("测试连接") { engine ->
        val c = engine.testProvider(provider.trim())
        "${c.provider} / ${c.model}：「${c.replyPreview}」（${c.latencyMs} 毫秒，输出 ${c.usage.completionTokens}）"
    }

    fun probeModels(provider: String) = run("探测模型") { engine ->
        val id = provider.trim()
        val p = engine.providers().firstOrNull { it.id == id } ?: return@run "没有这个供应商：$id"
        val r = engine.probeModels(ProbeInput(protocol = p.protocol, baseUrl = p.baseUrl, apiKey = null, provider = id))
        if (r.ok) {
            _providers.update { it.copy(probed = r.models, probedFor = id) }
            "${r.endpoint}：${r.models.size} 个模型"
        } else {
            "${r.error}" + (r.hint?.let { "（$it）" } ?: "")
        }
    }

    /** 思考强度和供应商页同一规则（A31）：不支持思考就不发；支持时沿用当前挡位，或用模型的默认挡。 */
    fun selectModel(provider: String, model: String) = run("选用模型") { engine ->
        val id = provider.trim()
        val prof = runCatching { engine.modelProfile(id, model) }.getOrNull()
        val effort = pickEffort(prof, engine.status().llm.reasoningEffort)
        val r = engine.selectModel(ModelSelection(provider = id, model = model, reasoningEffort = effort))
        refreshProviders(engine)
        "当前：${r.provider} / ${r.model}" + (r.reasoningEffort?.let { " · 思考 $it" } ?: "") + if (r.ready) "，可以用" else "，还不能用：${r.reason}"
    }

    /** 调试用：删掉 Keystore 里的密钥（模拟换机、恢复出厂），再跑一次快检让引擎发现，界面应显示「需要重新输入」。 */
    fun debugInvalidateKey() = run("调试：让密钥失效") { engine ->
        KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.deleteEntry(APP_KEY_ALIAS)
        engine.runDoctor(DoctorMode.FAST)
        refreshProviders(engine)
        val r = engine.status().llm
        "Keystore 里的密钥已删除；当前供应商：" + (r.reason ?: "可以用")
    }

    private fun refreshProviders(engine: SoulEngine) {
        val list = engine.providers()
        val readiness = engine.status().llm
        _providers.update { it.copy(readiness = readiness, providers = list) }
    }

    private fun refreshLedger(engine: SoulEngine) {
        val status = engine.status()
        val after = if (status.ledgerRows > RECENT) status.ledgerRows - RECENT else 0uL
        val page = engine.ledgerPage(LedgerQuery(afterRow = after, limit = RECENT.toUInt()))
        _ledger.update { it.copy(status = status, recent = page.entries.reversed()) }
    }

    private fun run(label: String, block: suspend (SoulEngine) -> String) {
        viewModelScope.launch(Dispatchers.IO) {
            val r = runCatching { block(holder.engine()) }
            add(r.fold({ "$label：$it" }, { "$label → ${it.describe()}" }))
        }
    }

    private fun Throwable.describe(): String = when (this) {
        is SoulException -> "${javaClass.name.substringAfterLast('.').replace('$', '.')}（$message）"
        is InternalException -> "InternalException：Rust 的 panic 已在边界上被拦下（${message?.take(60)}）"
        else -> "${javaClass.simpleName}：${message?.take(120)}"
    }

    private fun add(line: String) = _log.update { (listOf(line) + it).take(50) }

    override fun onCleared() {
        handle?.close()
        super.onCleared()
    }

    private companion object {
        /** 探针页写账本用的写入者身份（P3 起改为按会话解析）。 */
        const val PROBE_ACTOR = "00000000-0000-4000-8000-0000000000a1"
        const val RECENT = 5uL
        /** 引擎用的 Keystore 别名（与 Rust 侧 CIPHER_ALIAS 一致）。 */
        const val APP_KEY_ALIAS = "agentsoul.secret.v1"
    }
}
