package dev.agentsoul.mobile.ui

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/** 把引擎错误翻成一句人话（界面统一用）。 */
fun describe(e: SoulException): String = when (e) {
    is SoulException.NotConfigured -> "还没配好模型：${e.detail}"
    is SoulException.Busy -> "正忙：${e.detail}"
    is SoulException.ReadOnly -> "只读：${e.detail}"
    is SoulException.Gate -> "被闸门拦下（${e.code}）：${e.detail}"
    is SoulException.Invalid -> e.detail
    is SoulException.NotFound -> "找不到：${e.what}"
    is SoulException.Network -> "网络：${e.detail}"
    is SoulException.Http -> "服务商返回 ${e.status}：${e.detail}"
    is SoulException.Cipher -> "密钥需要重新输入：${e.detail}"
    else -> e.message ?: e.javaClass.simpleName
}

/** 各页 ViewModel 的公共底座：引擎一律在 IO 线程上调用，错误归到 [error]。 */
open class EngineVm(app: Application) : AndroidViewModel(app) {
    protected val holder = (app as AgentSoulApp).engineHolder

    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error.asStateFlow()

    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy.asStateFlow()

    fun dismissError() {
        _error.value = null
    }

    /**
     * 引擎重开（[dev.agentsoul.mobile.engine.EngineHolder.restartEngine]，方舟导回手机导出包之后）时调 [block]：
     * 旧引擎上取到的列表、句柄都作废，页面要整页重载。跳过订阅时的当前值。在 init 里调一次。
     */
    protected fun onEngineRestart(block: () -> Unit) {
        viewModelScope.launch {
            holder.generation.drop(1).collect { block() }
        }
    }

    protected fun io(block: suspend (SoulEngine) -> Unit) {
        viewModelScope.launch(Dispatchers.IO) {
            _busy.value = true
            try {
                block(holder.engine())
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: SoulException) {
                _error.value = describe(e)
            } catch (e: Exception) {
                // 引擎内部错误、IO / 权限错误等：显示出来，不让 App 崩
                _error.value = "出错了：${e.message ?: e.javaClass.simpleName}"
            } finally {
                _busy.value = false
            }
        }
    }
}
