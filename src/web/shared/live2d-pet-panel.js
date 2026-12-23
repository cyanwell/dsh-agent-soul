// src/web/shared/live2d-pet-panel.js
// AgentSoul v4 Wave 10-B (R1 Hardened) — 统一「Live2D 与桌宠」设置面板（零构建 ES Module）
// 对齐规范：docs/v4/wave10-live2d-pet-spec.md（第 3.2 节 7 大功能区）& Wave 10 R1 审计修复
// 严格约束：
//   - 零硬编码颜色字面量，100% 复用 AgentSoul 主题 CSS 变量令牌
//   - 全量安全 DOM 构建（仅使用 textContent 与标准 DOM 节点，杜绝原始 HTML 注入）
//   - 零浏览器持久化凭据存储，不采集、不回显任何明文密钥
//   - 导入轮询严格采用 pollSeq + activeJobId 单调防乱序，终态停轮询且如实展示 alreadyFinished

import {
  apiGet as defaultApiGet,
  apiPost as defaultApiPost,
  apiFetch as defaultApiFetch,
} from './api.js';

export const LIVE2D_PET_PANEL_STYLE_ID = 'as-live2d-pet-panel-styles';
export const LIVE2D_PET_CONFIG_SCHEMA = 'agentsoul.live2d-pet.config/v1';

export const LIVE2D_PET_SECTIONS = Object.freeze([
  Object.freeze({ id: 'models-import', index: 1, title: '活动模型与 Creative Studio 导入' }),
  Object.freeze({ id: 'decomposer', index: 2, title: '双引擎语义拆层后端' }),
  Object.freeze({ id: 'interaction', index: 3, title: '桌宠交互、穿透与全屏策略' }),
  Object.freeze({ id: 'lip-sync', index: 4, title: '四引擎 TTS 口型联动' }),
  Object.freeze({ id: 'emotion-map', index: 5, title: 'Always-On Intent / Presence 情绪映射表' }),
  Object.freeze({ id: 'power-vram', index: 6, title: '性能档位与显存预算' }),
  Object.freeze({ id: 'runtime-telemetry', index: 7, title: '运行时实时遥测与 QA 状态' }),
]);

export const DECOMPOSER_OPTIONS = Object.freeze([
  Object.freeze({
    id: 'nano_banana_3',
    label: 'Nano Banana 3 (云端语义拆层)',
    mode: 'cloud',
    version: 'nb3-semantic-layer-2026.1',
    privacy: '角色原图经加密通道送云端执行语义拆层与遮挡补全；密钥仅存于宿主安全库，不落前端。',
  }),
  Object.freeze({
    id: 'see_through_local',
    label: 'See-Through (本地离线语义分割)',
    mode: 'local',
    version: 'see-through-local-v2.1',
    privacy: '全部拆层与 Alpha 净边在本地完成，图像资产不出本机；低置信度层自动入 QA 复核。',
  }),
  Object.freeze({
    id: 'local_first',
    label: '本地优先 (See-Through 优先，失败可回退云端)',
    mode: 'hybrid',
    version: 'hybrid-local-first-v1',
    privacy: '默认纯离线处理，仅在 QA 检测到复杂遮挡且用户允许时回退云端补全。',
  }),
  Object.freeze({
    id: 'cloud_first',
    label: '云端优先 (Nano Banana 3 优先，断网兜底本地)',
    mode: 'hybrid',
    version: 'hybrid-cloud-first-v1',
    privacy: '优先云端分批拆层，遇限流、超时或离线时自动切换至本地 See-Through。',
  }),
]);

export const POWER_PROFILE_OPTIONS = Object.freeze({
  flagship_60: Object.freeze({
    id: 'flagship_60',
    label: '旗舰 60fps',
    activeFps: 60,
    idleFps: 15,
    recommendedVramMb: 384,
    defaultTextureQuality: 'high',
    summary: '60fps 丝滑动画 / 静止降频 15fps 并在空闲后休眠',
  }),
  balanced_30: Object.freeze({
    id: 'balanced_30',
    label: '平衡 30fps（推荐）',
    activeFps: 30,
    idleFps: 15,
    recommendedVramMb: 256,
    defaultTextureQuality: 'medium',
    summary: '30fps 活动帧率 / 15fps 静止降频 / 默认 256 MiB 显存预算',
  }),
  eco_15: Object.freeze({
    id: 'eco_15',
    label: '节能 15fps',
    activeFps: 15,
    idleFps: 10,
    recommendedVramMb: 128,
    defaultTextureQuality: 'low',
    summary: '15fps 低功耗陪伴 / 128 MiB 轻显存 / 更快进入 0fps 静止休眠',
  }),
});

export const EMOTION_LABELS = Object.freeze({
  calm: '平静 (calm)',
  happy: '愉悦 (happy)',
  focused: '专注 (focused)',
  shy: '害羞 (shy)',
  sleepy: '困倦 (sleepy)',
  alert: '警觉 (alert)',
  surprised: '惊讶 (surprised)',
});

const DEGRADATION_CODE_LABELS = Object.freeze({
  VRAM_OVER_BUDGET_TEXTURE_STEP_DOWN: '显存超预算：已下调纹理质量',
  VRAM_OVER_BUDGET_SECONDARY_FX_DISABLED: '显存超预算：已关闭次要特效',
  VRAM_OVER_BUDGET_CACHE_EVICTED: '显存超预算：已驱逐非活动缓存纹理',
  IDLE_SLEEP_ZERO_FPS: '静止空闲：已进入 0fps 休眠',
  FULLSCREEN_AUTO_HIDDEN: '全屏前景应用：已自动隐藏桌宠',
  BOSS_KEY_HIDDEN: '老板键已启用隐藏',
});

const TERMINAL_JOB_STATUSES = new Set(['completed', 'failed', 'cancelled']);
const EMOTION_KEYS = Object.freeze(Object.keys(EMOTION_LABELS));

const DEFAULT_EMOTION_MAP = Object.freeze({
  calm: Object.freeze({ ParamAngleX: 0, ParamAngleY: 0, ParamEyeLOpen: 0.92, ParamEyeROpen: 0.92, ParamMouthForm: 0.15, expressionPreset: 'neutral_soft' }),
  happy: Object.freeze({ ParamAngleX: 4, ParamAngleY: 3, ParamEyeLOpen: 0.78, ParamEyeROpen: 0.78, ParamMouthForm: 0.85, expressionPreset: 'smile_warm' }),
  focused: Object.freeze({ ParamAngleX: -2, ParamAngleY: -2, ParamEyeLOpen: 0.96, ParamEyeROpen: 0.96, ParamMouthForm: 0.0, expressionPreset: 'focus_steady' }),
  shy: Object.freeze({ ParamAngleX: -7, ParamAngleY: -4, ParamEyeLOpen: 0.72, ParamEyeROpen: 0.72, ParamMouthForm: 0.28, expressionPreset: 'blush_subtle' }),
  sleepy: Object.freeze({ ParamAngleX: 2, ParamAngleY: -6, ParamEyeLOpen: 0.35, ParamEyeROpen: 0.35, ParamMouthForm: -0.05, expressionPreset: 'drowsy_calm' }),
  alert: Object.freeze({ ParamAngleX: 0, ParamAngleY: 4, ParamEyeLOpen: 1.0, ParamEyeROpen: 1.0, ParamMouthForm: -0.18, expressionPreset: 'alert_guard' }),
  surprised: Object.freeze({ ParamAngleX: 1, ParamAngleY: 6, ParamEyeLOpen: 1.0, ParamEyeROpen: 1.0, ParamMouthForm: -0.32, expressionPreset: 'surprised_wide' }),
});

const VALID_CARRIERS = new Set(['soulrig_v5', 'microrig_v4', 'webgl2_open_rig', 'legacy_live2d']);
const VALID_BACKENDS = new Set(['nano_banana_3', 'see_through_local', 'local_first', 'cloud_first']);
const VALID_TIERS = new Set(['flagship_60', 'balanced_30', 'eco_15']);
const VALID_QUALITIES = new Set(['high', 'medium', 'low']);
const VALID_FALLBACKS = new Set(['breath_idle', 'closed_mouth', 'micro_smile']);
const VALID_FS_POLICIES = new Set(['auto_hide', 'dnd_bubble_only', 'keep_visible']);

function clampNum(v, min, max, fallback) {
  const n = Number(v);
  if (!Number.isFinite(n)) return fallback;
  return Math.min(max, Math.max(min, n));
}

function isTerminalJobStatus(status) {
  return TERMINAL_JOB_STATUSES.has(String(status || ''));
}

// ============================================================================
// 纯辅助函数（导出供 Web / 测试共享）
// ============================================================================

export function normalizeLive2dConfig(raw) {
  const src = raw && typeof raw === 'object' ? raw : {};
  const dec = src.decomposer && typeof src.decomposer === 'object' ? src.decomposer : {};
  const inter = src.interaction && typeof src.interaction === 'object' ? src.interaction : {};
  const bubbles = inter.bubbleEvents && typeof inter.bubbleEvents === 'object' ? inter.bubbleEvents : {};
  const lip = src.lipSync && typeof src.lipSync === 'object' ? src.lipSync : {};
  const pow = src.power && typeof src.power === 'object' ? src.power : {};
  const emoSrc = src.emotionMap && typeof src.emotionMap === 'object' ? src.emotionMap : {};

  const emotionMap = {};
  for (const key of EMOTION_KEYS) {
    const base = DEFAULT_EMOTION_MAP[key];
    const row = emoSrc[key] && typeof emoSrc[key] === 'object' ? emoSrc[key] : {};
    emotionMap[key] = {
      ParamAngleX: clampNum(row.ParamAngleX, -30, 30, base.ParamAngleX),
      ParamAngleY: clampNum(row.ParamAngleY, -30, 30, base.ParamAngleY),
      ParamEyeLOpen: clampNum(row.ParamEyeLOpen, 0, 1.2, base.ParamEyeLOpen),
      ParamEyeROpen: clampNum(row.ParamEyeROpen, 0, 1.2, base.ParamEyeROpen),
      ParamMouthForm: clampNum(row.ParamMouthForm, -1, 1, base.ParamMouthForm),
      expressionPreset: typeof row.expressionPreset === 'string' && row.expressionPreset.trim()
        ? row.expressionPreset.trim().slice(0, 48)
        : base.expressionPreset,
    };
  }

  const tier = VALID_TIERS.has(pow.tier) ? pow.tier : 'balanced_30';
  const tierMeta = POWER_PROFILE_OPTIONS[tier];

  return {
    schema: LIVE2D_PET_CONFIG_SCHEMA,
    revision: Math.max(1, Math.round(Number(src.revision) || 1)),
    activeModelId: typeof src.activeModelId === 'string' && src.activeModelId.trim()
      ? src.activeModelId.trim()
      : 'soulrig-default-v5',
    carrier: VALID_CARRIERS.has(src.carrier) ? src.carrier : 'soulrig_v5',
    decomposer: {
      backend: VALID_BACKENDS.has(dec.backend) ? dec.backend : 'local_first',
      strictQaGate: true,
      autoRepairRounds: Math.round(clampNum(dec.autoRepairRounds, 0, 2, 2)),
      lockedModelVersion: typeof dec.lockedModelVersion === 'string' ? dec.lockedModelVersion.trim() : '',
    },
    interaction: {
      gazeFollow: inter.gazeFollow !== false,
      mouseInteract: inter.mouseInteract !== false,
      pixelClickThrough: inter.pixelClickThrough !== false,
      fullscreenAutoHide: inter.fullscreenAutoHide !== false,
      fullscreenPolicy: VALID_FS_POLICIES.has(inter.fullscreenPolicy) ? inter.fullscreenPolicy : 'auto_hide',
      bossKey: typeof inter.bossKey === 'string' && inter.bossKey.trim() ? inter.bossKey.trim() : 'Ctrl+Alt+H',
      bubbleEvents: {
        waker: bubbles.waker !== false,
        presence: bubbles.presence !== false,
        tasks: bubbles.tasks !== false,
      },
    },
    lipSync: {
      ttsLipSync: lip.ttsLipSync !== false,
      amplitudeSensitivity: Math.round(clampNum(lip.amplitudeSensitivity, 0.2, 4.0, 1.25) * 100) / 100,
      smoothingMs: Math.round(clampNum(lip.smoothingMs, 10, 400, 65)),
      silentFallback: VALID_FALLBACKS.has(lip.silentFallback) ? lip.silentFallback : 'breath_idle',
      phonemeHintEnabled: lip.phonemeHintEnabled !== false,
    },
    emotionMap,
    power: {
      tier,
      idleSleepSec: Math.round(clampNum(pow.idleSleepSec, 5, 600, 45)),
      vramBudgetMb: Math.round(clampNum(pow.vramBudgetMb, 64, 1024, tierMeta.recommendedVramMb)),
      textureQuality: VALID_QUALITIES.has(pow.textureQuality) ? pow.textureQuality : tierMeta.defaultTextureQuality,
    },
  };
}

export function describePowerProfile(powerInput) {
  const pow = powerInput && typeof powerInput === 'object' ? powerInput : {};
  const tierId = VALID_TIERS.has(pow.tier) ? pow.tier : 'balanced_30';
  const meta = POWER_PROFILE_OPTIONS[tierId];
  const idleSleepSec = Math.round(clampNum(pow.idleSleepSec, 5, 600, 45));
  const vramBudgetMb = Math.round(clampNum(pow.vramBudgetMb, 64, 1024, meta.recommendedVramMb));
  const textureQuality = VALID_QUALITIES.has(pow.textureQuality) ? pow.textureQuality : meta.defaultTextureQuality;
  const qualityLabel = textureQuality === 'high' ? '高纹理' : (textureQuality === 'low' ? '低纹理' : '中纹理');

  return {
    tier: tierId,
    label: meta.label,
    activeFps: meta.activeFps,
    idleFps: meta.idleFps,
    idleSleepSec,
    vramBudgetMb,
    textureQuality,
    summary: `${meta.label} · 活动 ${meta.activeFps}fps / 静止 ${meta.idleFps}fps / ${idleSleepSec}s 休眠 · 显存上限 ${vramBudgetMb} MiB (${qualityLabel})`,
  };
}

// ============================================================================
// 零硬编码色值样式注入（100% CSS 变量令牌）
// ============================================================================

function injectPanelStyles(doc) {
  if (!doc || !doc.head) return;
  if (typeof doc.getElementById === 'function' && doc.getElementById(LIVE2D_PET_PANEL_STYLE_ID)) return;
  const style = doc.createElement('style');
  style.id = LIVE2D_PET_PANEL_STYLE_ID;
  style.textContent = `
.l2d-root {
  max-width: 1120px;
  width: 100%;
  margin: 0 auto;
  padding: 20px 24px;
  display: flex;
  flex-direction: column;
  gap: 16px;
  color: var(--text-primary);
  font-family: var(--font-sans);
  box-sizing: border-box;
}
.l2d-header {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 16px 20px;
  background: var(--bg-surface);
  border: var(--surface-border-width) solid var(--border-default);
  border-radius: var(--radius-lg);
  box-shadow: var(--shadow-glass);
}
.l2d-title {
  margin: 0;
  font-size: 1.15rem;
  font-weight: 600;
  color: var(--text-primary);
}
.l2d-subtitle {
  margin: 4px 0 0;
  font-size: 0.85rem;
  color: var(--text-secondary);
}
.l2d-card {
  padding: 18px 20px;
  background: var(--bg-surface);
  border: var(--surface-border-width) solid var(--border-subtle);
  border-radius: var(--radius-md);
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.l2d-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}
.l2d-card-title {
  margin: 0;
  font-size: 0.98rem;
  font-weight: 600;
  color: var(--text-primary);
}
.l2d-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
  gap: 12px;
}
.l2d-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 10px 12px;
  background: var(--bg-elevated);
  border: var(--surface-border-width) solid var(--border-subtle);
  border-radius: var(--radius-sm);
}
.l2d-label {
  font-size: 0.88rem;
  color: var(--text-primary);
  font-weight: 500;
}
.l2d-hint {
  font-size: 0.822rem;
  color: var(--text-secondary);
}
.l2d-input,
.l2d-select {
  background: var(--bg-input);
  color: var(--text-primary);
  border: var(--surface-border-width) solid var(--border-default);
  border-radius: var(--radius-sm);
  padding: 6px 10px;
  font-size: 0.85rem;
  font-family: var(--font-sans);
}
.l2d-btn {
  padding: 7px 14px;
  border-radius: var(--radius-sm);
  border: var(--surface-border-width) solid var(--border-default);
  background: var(--bg-elevated);
  color: var(--text-primary);
  font-size: 0.84rem;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease-out);
}
.l2d-btn:hover {
  background: var(--bg-hover);
}
.l2d-btn-primary {
  background: var(--accent-gradient);
  border-color: var(--border-glow);
  color: var(--text-primary);
  font-weight: 600;
}
.l2d-badge {
  display: inline-flex;
  align-items: center;
  padding: 2px 10px;
  border-radius: var(--radius-pill);
  font-size: 0.822rem;
  border: var(--surface-border-width) solid var(--border-subtle);
  background: var(--bg-elevated);
  color: var(--text-secondary);
}
.l2d-badge-ok {
  background: var(--status-ok-bg);
  border-color: var(--status-ok-border);
  color: var(--status-ok);
}
.l2d-badge-warn {
  background: var(--status-warn-bg);
  border-color: var(--status-warn-border);
  color: var(--status-warn);
}
.l2d-badge-bad {
  background: var(--status-bad-bg);
  border-color: var(--status-bad-border);
  color: var(--status-bad);
}
.l2d-badge-info {
  background: var(--status-info-bg);
  border-color: var(--status-info-border);
  color: var(--status-info);
}
.l2d-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 0.822rem;
}
.l2d-table th,
.l2d-table td {
  padding: 8px 10px;
  text-align: left;
  border-bottom: var(--surface-border-width) solid var(--border-subtle);
  color: var(--text-primary);
}
.l2d-table th {
  color: var(--text-secondary);
  font-weight: 600;
}
.l2d-mono {
  font-family: var(--font-mono);
}
.l2d-banner {
  padding: 10px 14px;
  border-radius: var(--radius-sm);
  border: var(--surface-border-width) solid var(--status-info-border);
  background: var(--status-info-bg);
  color: var(--text-primary);
  font-size: 0.84rem;
}
.l2d-banner-error {
  border-color: var(--status-bad-border);
  background: var(--status-bad-bg);
  color: var(--status-bad);
}
.l2d-banner-ok {
  border-color: var(--status-ok-border);
  background: var(--status-ok-bg);
  color: var(--status-ok);
}
@media (prefers-reduced-motion: reduce) {
  .l2d-btn {
    transition: none;
  }
}
`;
  doc.head.appendChild(style);
}

// ============================================================================
// 安全 DOM 创建辅助（严禁使用原始 HTML 注入）
// ============================================================================

function el(doc, tag, attrs = {}, children = []) {
  const node = doc.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === undefined || v === null) continue;
    if (k === 'className') {
      node.className = String(v);
      node.setAttribute('class', String(v));
    } else if (k === 'textContent') {
      node.textContent = String(v);
    } else if (k === 'checked') {
      node.checked = Boolean(v);
      if (v) node.setAttribute('checked', 'checked');
    } else if (k === 'disabled') {
      node.disabled = Boolean(v);
      if (v) node.setAttribute('disabled', 'disabled');
    } else if (k === 'value') {
      node.value = String(v);
      node.setAttribute('value', String(v));
    } else if (k.startsWith('on') && typeof v === 'function') {
      node.addEventListener(k.slice(2).toLowerCase(), v);
    } else {
      node.setAttribute(k, String(v));
    }
  }
  for (const ch of (Array.isArray(children) ? children : [children])) {
    if (ch === undefined || ch === null || ch === false) continue;
    if (typeof ch === 'string' || typeof ch === 'number') {
      node.appendChild(doc.createTextNode(String(ch)));
    } else {
      node.appendChild(ch);
    }
  }
  return node;
}

function clearNode(node) {
  if (typeof node.replaceChildren === 'function') {
    node.replaceChildren();
    return;
  }
  while (node.firstChild) {
    node.removeChild(node.firstChild);
  }
}

// ============================================================================
// 主挂载入口
// ============================================================================

export function mountLive2dPetPanel(container, options = {}) {
  if (!container) {
    throw new Error('mountLive2dPetPanel 需要有效的容器节点');
  }

  const doc = options.document || container.ownerDocument || (typeof document !== 'undefined' ? document : null);
  if (!doc) {
    throw new Error('缺少可用 document 对象');
  }

  injectPanelStyles(doc);

  const apiGet = options.apiGet || defaultApiGet;
  const apiPost = options.apiPost || defaultApiPost;
  const apiFetch = options.apiFetch || defaultApiFetch;
  const apiPut = options.apiPut || (async (url, body) => apiFetch(url, { method: 'PUT', body }));
  const pollIntervalMs = Number.isFinite(Number(options.pollIntervalMs))
    ? Math.max(0, Number(options.pollIntervalMs))
    : 0;

  const state = {
    config: normalizeLive2dConfig(options.initialConfig || {}),
    models: Array.isArray(options.initialModels) ? options.initialModels : [],
    runtime: options.initialRuntime || null,
    activeJobId: null,
    activeImportJob: null,
    pollSeq: 0,
    pollTimer: null,
    previewEmotion: 'calm',
    notice: null,
    busy: false,
    disposed: false,
  };

  function setNotice(text, tone = 'info') {
    state.notice = text ? { text: String(text), tone } : null;
  }

  function stopPolling() {
    if (state.pollTimer !== null) {
      clearInterval(state.pollTimer);
      state.pollTimer = null;
    }
  }

  function startPollingIfConfigured() {
    stopPolling();
    if (pollIntervalMs <= 0 || state.disposed) return;
    if (!state.activeImportJob || isTerminalJobStatus(state.activeImportJob.status)) return;
    state.pollTimer = setInterval(() => {
      if (state.disposed || !state.activeImportJob || isTerminalJobStatus(state.activeImportJob.status)) {
        stopPolling();
        return;
      }
      pollImportJob();
    }, pollIntervalMs);
    if (state.pollTimer && typeof state.pollTimer.unref === 'function') {
      state.pollTimer.unref();
    }
  }

  async function saveConfig(patch) {
    if (state.disposed) return null;
    state.busy = true;
    render();
    try {
      const payload = { ...patch, expectedRevision: state.config.revision };
      // 严禁通过通用配置接口发送 activeModelId / carrier
      delete payload.activeModelId;
      delete payload.carrier;
      const res = await apiPut('/api/live2d/config', payload);
      const data = (res && res.data) || res || {};
      if (res && res.ok && data.config) {
        state.config = normalizeLive2dConfig(data.config);
        setNotice('Live2D 与桌宠配置已保存并同步', 'ok');
      } else {
        setNotice(data.error || (res && res.error) || '保存配置失败', 'error');
      }
      return res;
    } catch (err) {
      setNotice(String(err && err.message ? err.message : err), 'error');
      return null;
    } finally {
      state.busy = false;
      render();
    }
  }

  async function activateModel(modelId) {
    if (state.disposed) return null;
    state.busy = true;
    render();
    try {
      const res = await apiPost('/api/live2d/active', { modelId });
      const data = (res && res.data) || res || {};
      if (res && res.ok && data.ok !== false) {
        if (data.config) state.config = normalizeLive2dConfig(data.config);
        else state.config.activeModelId = modelId;
        setNotice(`已切换活动模型至 ${modelId}`, 'ok');
        await refreshRuntime();
      } else {
        setNotice(data.error || (res && res.error) || '模型激活失败，已保持原模型', 'error');
      }
      return res;
    } catch (err) {
      setNotice(String(err && err.message ? err.message : err), 'error');
      return null;
    } finally {
      state.busy = false;
      render();
    }
  }

  async function triggerStudioImport(assetHandle = 'studio-project-active') {
    if (state.disposed) return null;
    stopPolling();
    const reqSeq = ++state.pollSeq;
    state.busy = true;
    render();
    try {
      const res = await apiPost('/api/live2d/import', {
        sourceType: 'creative_studio',
        assetHandle: String(assetHandle || 'studio-project-active'),
        targetCarrier: state.config.carrier,
        decomposerBackend: state.config.decomposer.backend,
      });
      if (state.disposed || reqSeq !== state.pollSeq) return res;
      const data = (res && res.data) || res || {};
      if (res && res.ok && data.job) {
        state.activeJobId = data.job.jobId;
        state.activeImportJob = data.job;
        setNotice(`已提交异步导入任务 ${data.job.jobId}（202 Accepted）`, 'info');
        startPollingIfConfigured();
      } else {
        setNotice(data.error || (res && res.error) || '导入任务提交失败', 'error');
      }
      return res;
    } catch (err) {
      if (!state.disposed && reqSeq === state.pollSeq) {
        setNotice(String(err && err.message ? err.message : err), 'error');
      }
      return null;
    } finally {
      state.busy = false;
      render();
    }
  }

  async function pollImportJob() {
    if (state.disposed || !state.activeImportJob || !state.activeImportJob.jobId) return null;
    if (isTerminalJobStatus(state.activeImportJob.status)) {
      stopPolling();
      return null;
    }
    const targetJobId = state.activeImportJob.jobId;
    const reqSeq = ++state.pollSeq;
    const res = await apiGet(`/api/live2d/import/${encodeURIComponent(targetJobId)}`);
    // P2 #9：丢弃过时、乱序或已切换任务的查询响应，防止状态倒退覆盖取消/终态
    if (state.disposed || reqSeq !== state.pollSeq || state.activeJobId !== targetJobId) {
      return res;
    }
    if (state.activeImportJob && isTerminalJobStatus(state.activeImportJob.status)) {
      stopPolling();
      return res;
    }
    const data = (res && res.data) || res || {};
    if (res && res.ok && data.job && data.job.jobId === targetJobId) {
      state.activeImportJob = data.job;
      if (isTerminalJobStatus(data.job.status)) {
        stopPolling();
        if (data.job.status === 'completed') {
          setNotice(`导入完成：${data.job.resultModelId || data.job.jobId}`, 'ok');
          await refreshModels();
        } else if (data.job.status === 'cancelled') {
          setNotice(`任务 ${data.job.jobId} 已取消`, 'info');
        } else {
          setNotice(`导入未通过（${data.job.errorCode || 'IMPORT_FAILED'}）`, 'error');
        }
      }
      render();
    }
    return res;
  }

  async function cancelImportJob() {
    if (state.disposed || !state.activeImportJob || !state.activeImportJob.jobId) return null;
    const targetJobId = state.activeImportJob.jobId;
    // 递增 pollSeq 使所有在途旧 poll 响应立即失效
    const reqSeq = ++state.pollSeq;
    stopPolling();
    const res = await apiPost(`/api/live2d/import/${encodeURIComponent(targetJobId)}/cancel`, {});
    if (state.disposed || reqSeq !== state.pollSeq || state.activeJobId !== targetJobId) {
      return res;
    }
    const data = (res && res.data) || res || {};
    if (res && res.ok && data.job) {
      state.activeImportJob = data.job;
      // P2 #9：后端返回 alreadyFinished: true 时如实提示“任务已结束，未取消”而非宣称“已取消”
      if (data.alreadyFinished === true || data.cancelled === false) {
        setNotice(`任务 ${data.job.jobId} 已结束（${data.job.status}），未执行取消`, 'info');
      } else {
        setNotice(`已取消导入任务 ${data.job.jobId}`, 'info');
      }
      render();
    } else if (res && !res.ok) {
      setNotice(data.error || res.error || '取消导入失败', 'error');
      render();
    }
    return res;
  }

  async function refreshModels() {
    const res = await apiGet('/api/live2d/models');
    const data = (res && res.data) || res || {};
    if (res && res.ok && Array.isArray(data.models)) {
      state.models = data.models;
    }
  }

  async function refreshRuntime() {
    const res = await apiGet('/api/live2d/runtime-status');
    const data = (res && res.data) || res || {};
    if (res && res.ok && data.ok !== false) {
      state.runtime = data;
    }
  }

  async function refreshAll() {
    if (state.disposed) return;
    try {
      const [cfgRes, modelsRes, rtRes] = await Promise.all([
        apiGet('/api/live2d/config'),
        apiGet('/api/live2d/models'),
        apiGet('/api/live2d/runtime-status'),
      ]);
      const cfgData = (cfgRes && cfgRes.data) || cfgRes || {};
      if (cfgRes && cfgRes.ok && cfgData.config) {
        state.config = normalizeLive2dConfig(cfgData.config);
      }
      const modelsData = (modelsRes && modelsRes.data) || modelsRes || {};
      if (modelsRes && modelsRes.ok && Array.isArray(modelsData.models)) {
        state.models = modelsData.models;
      }
      const rtData = (rtRes && rtRes.data) || rtRes || {};
      if (rtRes && rtRes.ok && rtData.ok !== false) {
        state.runtime = rtData;
      }
    } catch (err) {
      setNotice(String(err && err.message ? err.message : err), 'error');
    }
    render();
  }

  function renderSection1Models() {
    const qaInfo = state.activeImportJob && state.activeImportJob.qaSummary
      ? state.activeImportJob.qaSummary
      : (state.runtime && state.runtime.lastQaSummary);
    const qaPassed = qaInfo ? Boolean(qaInfo.passed && qaInfo.publishable !== false) : true;
    const qaBadge = el(doc, 'span', {
      className: `l2d-badge ${qaInfo ? (qaPassed ? 'l2d-badge-ok' : 'l2d-badge-bad') : 'l2d-badge-info'}`,
      'data-role': 'qa-badge',
      textContent: qaInfo
        ? (qaPassed ? 'QA Gate 通过（硬失败 0）' : `QA Gate 拦截（硬失败 ${qaInfo.hardFailures || 1}）`)
        : 'QA Gate 待检',
    });

    const modelRows = state.models.length > 0
      ? state.models.map((m) => {
          const isActive = m.id === state.config.activeModelId;
          const capList = [];
          if (m.capabilities?.gazeFollow) capList.push('视线');
          if (m.capabilities?.ttsLipSync) capList.push('口型');
          if (m.capabilities?.emotionMapping) capList.push('情绪');
          if (m.capabilities?.physicsSpring) capList.push('物理');
          return el(doc, 'div', { className: 'l2d-row', 'data-model-id': m.id }, [
            el(doc, 'div', {}, [
              el(doc, 'div', { className: 'l2d-label', textContent: `${m.name || m.id} (${m.carrier || 'soulrig_v5'})` }),
              el(doc, 'div', {
                className: 'l2d-hint',
                textContent: `能力：${capList.join(' / ') || '基础'} · 预估显存 ${m.estimatedVramMb || 0} MiB${m.licenseRequired ? ' · 需第三方授权' : ''}`,
              }),
            ]),
            el(doc, 'button', {
              type: 'button',
              className: isActive ? 'l2d-btn l2d-btn-primary' : 'l2d-btn',
              disabled: isActive || state.busy,
              'data-action': 'activate-model',
              textContent: isActive ? '当前活动' : '切换启用',
              onClick: () => activateModel(m.id),
            }),
          ]);
        })
      : [el(doc, 'div', { className: 'l2d-hint', textContent: `当前活动模型：${state.config.activeModelId}（载体 ${state.config.carrier}）` })];

    const importControls = [
      el(doc, 'button', {
        type: 'button',
        className: 'l2d-btn l2d-btn-primary',
        disabled: state.busy,
        'data-action': 'import-studio',
        textContent: '从 Creative Studio 一键导入',
        onClick: () => triggerStudioImport(),
      }),
    ];

    if (state.activeImportJob) {
      const terminal = isTerminalJobStatus(state.activeImportJob.status);
      importControls.push(
        el(doc, 'span', {
          className: 'l2d-badge l2d-badge-info',
          'data-role': 'import-status',
          textContent: `任务 ${state.activeImportJob.jobId} · ${state.activeImportJob.status} (${state.activeImportJob.progress || 0}%)`,
        }),
        el(doc, 'button', {
          type: 'button',
          className: 'l2d-btn',
          disabled: terminal,
          'data-action': 'poll-import',
          textContent: terminal ? '已结束' : '刷新进度',
          onClick: () => pollImportJob(),
        }),
        el(doc, 'button', {
          type: 'button',
          className: 'l2d-btn',
          disabled: terminal,
          'data-action': 'cancel-import',
          textContent: '取消导入',
          onClick: () => cancelImportJob(),
        }),
      );
    }

    return el(doc, 'section', { className: 'l2d-card', 'data-section': 'models-import' }, [
      el(doc, 'div', { className: 'l2d-card-head' }, [
        el(doc, 'h3', { className: 'l2d-card-title', textContent: '1. 活动模型与 Creative Studio 导入' }),
        qaBadge,
      ]),
      el(doc, 'div', { className: 'l2d-row' }, importControls),
      ...modelRows,
    ]);
  }

  function renderSection2Decomposer() {
    const current = DECOMPOSER_OPTIONS.find((x) => x.id === state.config.decomposer.backend) || DECOMPOSER_OPTIONS[2];
    const selectNode = el(
      doc,
      'select',
      {
        className: 'l2d-select',
        'data-field': 'decomposer.backend',
        value: state.config.decomposer.backend,
        onChange: (ev) => saveConfig({ decomposer: { backend: ev.target.value } }),
      },
      DECOMPOSER_OPTIONS.map((opt) => el(doc, 'option', {
        value: opt.id,
        selected: opt.id === state.config.decomposer.backend ? 'selected' : null,
        textContent: opt.label,
      })),
    );

    return el(doc, 'section', { className: 'l2d-card', 'data-section': 'decomposer' }, [
      el(doc, 'div', { className: 'l2d-card-head' }, [
        el(doc, 'h3', { className: 'l2d-card-title', textContent: '2. 双引擎语义拆层后端（Nano Banana 3 / See-Through）' }),
        el(doc, 'span', { className: 'l2d-badge l2d-badge-ok', textContent: `版本 ${current.version}` }),
      ]),
      el(doc, 'div', { className: 'l2d-row' }, [
        el(doc, 'div', {}, [
          el(doc, 'div', { className: 'l2d-label', textContent: '拆层引擎路由策略' }),
          el(doc, 'div', { className: 'l2d-hint', textContent: current.privacy }),
        ]),
        selectNode,
      ]),
      el(doc, 'div', { className: 'l2d-row' }, [
        el(doc, 'div', {}, [
          el(doc, 'div', { className: 'l2d-label', textContent: '硬 QA 门禁策略（发布与导入信任边界）' }),
          el(doc, 'div', { className: 'l2d-hint', textContent: '始终强制开启，不可绕过；云端凭据由宿主安全凭据库托管，本面板不保存明文密钥' }),
        ]),
        el(doc, 'span', { className: 'l2d-badge l2d-badge-ok', textContent: '强制开启' }),
      ]),
    ]);
  }

  function renderSection3Interaction() {
    const inter = state.config.interaction;
    const makeSwitch = (field, title, desc, checked, patchBuilder) => el(doc, 'div', { className: 'l2d-row' }, [
      el(doc, 'div', {}, [
        el(doc, 'div', { className: 'l2d-label', textContent: title }),
        el(doc, 'div', { className: 'l2d-hint', textContent: desc }),
      ]),
      el(doc, 'input', {
        type: 'checkbox',
        checked,
        'data-field': field,
        onChange: (ev) => saveConfig(patchBuilder(Boolean(ev.target.checked))),
      }),
    ]);

    return el(doc, 'section', { className: 'l2d-card', 'data-section': 'interaction' }, [
      el(doc, 'div', { className: 'l2d-card-head' }, [
        el(doc, 'h3', { className: 'l2d-card-title', textContent: '3. 视线、鼠标互动、像素穿透与全屏策略' }),
        el(doc, 'span', { className: 'l2d-badge', textContent: `老板键 ${inter.bossKey}` }),
      ]),
      el(doc, 'div', { className: 'l2d-grid' }, [
        makeSwitch('interaction.gazeFollow', '视线跟随', '角色眼球与头部轻微跟随指针方向', inter.gazeFollow, (v) => ({ interaction: { gazeFollow: v } })),
        makeSwitch('interaction.mouseInteract', '鼠标互动（拖拽/摸头/戳一戳）', '在角色实体像素区响应互动与右键菜单', inter.mouseInteract, (v) => ({ interaction: { mouseInteract: v } })),
        makeSwitch('interaction.pixelClickThrough', '逐像素透明点击穿透', '透明像素自动透传给下层窗口，含永久可恢复保险开关', inter.pixelClickThrough, (v) => ({ interaction: { pixelClickThrough: v } })),
        makeSwitch('interaction.fullscreenAutoHide', '全屏应用/游戏自动隐藏', '检测到独占全屏或游戏前景时自动隐藏/免打扰', inter.fullscreenAutoHide, (v) => ({ interaction: { fullscreenAutoHide: v } })),
      ]),
      el(doc, 'div', { className: 'l2d-row' }, [
        el(doc, 'div', {}, [
          el(doc, 'div', { className: 'l2d-label', textContent: '事件气泡订阅（有界队列 + TTL 过期）' }),
          el(doc, 'div', {
            className: 'l2d-hint',
            textContent: `Waker: ${inter.bubbleEvents.waker ? '开' : '关'} · Presence: ${inter.bubbleEvents.presence ? '开' : '关'} · TaskRun: ${inter.bubbleEvents.tasks ? '开' : '关'}`,
          }),
        ]),
        el(doc, 'span', { className: 'l2d-badge l2d-badge-info', textContent: `全屏策略: ${inter.fullscreenPolicy}` }),
      ]),
    ]);
  }

  function renderSection4LipSync() {
    const lip = state.config.lipSync;
    return el(doc, 'section', { className: 'l2d-card', 'data-section': 'lip-sync' }, [
      el(doc, 'div', { className: 'l2d-card-head' }, [
        el(doc, 'h3', { className: 'l2d-card-title', textContent: '4. 四引擎 TTS 口型联动' }),
        el(doc, 'span', { className: 'l2d-badge l2d-badge-info', textContent: `平滑 ${lip.smoothingMs} ms` }),
      ]),
      el(doc, 'div', { className: 'l2d-grid' }, [
        el(doc, 'div', { className: 'l2d-row' }, [
          el(doc, 'div', {}, [
            el(doc, 'div', { className: 'l2d-label', textContent: '启用 TTS 振幅/音素口型同步' }),
            el(doc, 'div', { className: 'l2d-hint', textContent: '统一接入四引擎流式音频能量包络' }),
          ]),
          el(doc, 'input', {
            type: 'checkbox',
            checked: lip.ttsLipSync,
            'data-field': 'lipSync.ttsLipSync',
            onChange: (ev) => saveConfig({ lipSync: { ttsLipSync: Boolean(ev.target.checked) } }),
          }),
        ]),
        el(doc, 'div', { className: 'l2d-row' }, [
          el(doc, 'div', {}, [
            el(doc, 'div', { className: 'l2d-label', textContent: `振幅灵敏度 (${lip.amplitudeSensitivity}x)` }),
            el(doc, 'div', { className: 'l2d-hint', textContent: `无音频回落策略：${lip.silentFallback}` }),
          ]),
          el(
            doc,
            'select',
            {
              className: 'l2d-select',
              'data-field': 'lipSync.silentFallback',
              value: lip.silentFallback,
              onChange: (ev) => saveConfig({ lipSync: { silentFallback: ev.target.value } }),
            },
            [
              el(doc, 'option', { value: 'breath_idle', selected: lip.silentFallback === 'breath_idle' ? 'selected' : null, textContent: '轻呼吸微动 (breath_idle)' }),
              el(doc, 'option', { value: 'closed_mouth', selected: lip.silentFallback === 'closed_mouth' ? 'selected' : null, textContent: '自然合唇 (closed_mouth)' }),
              el(doc, 'option', { value: 'micro_smile', selected: lip.silentFallback === 'micro_smile' ? 'selected' : null, textContent: '轻微笑容 (micro_smile)' }),
            ],
          ),
        ]),
      ]),
    ]);
  }

  function renderSection5EmotionMap() {
    const activeRow = state.config.emotionMap[state.previewEmotion] || state.config.emotionMap.calm;
    const rows = EMOTION_KEYS.map((emo) => {
      const m = state.config.emotionMap[emo];
      const isSelected = state.previewEmotion === emo;
      return el(doc, 'tr', { 'data-emotion': emo }, [
        el(doc, 'td', { textContent: EMOTION_LABELS[emo] }),
        el(doc, 'td', { className: 'l2d-mono', textContent: `${m.ParamAngleX}° / ${m.ParamAngleY}°` }),
        el(doc, 'td', { className: 'l2d-mono', textContent: `${m.ParamEyeLOpen} / ${m.ParamEyeROpen}` }),
        el(doc, 'td', { className: 'l2d-mono', textContent: String(m.ParamMouthForm) }),
        el(doc, 'td', { className: 'l2d-mono', textContent: m.expressionPreset }),
        el(doc, 'td', {}, [
          el(doc, 'button', {
            type: 'button',
            className: isSelected ? 'l2d-btn l2d-btn-primary' : 'l2d-btn',
            'data-action': `preview-emotion-${emo}`,
            textContent: isSelected ? '预览中' : '预览',
            onClick: () => {
              state.previewEmotion = emo;
              render();
            },
          }),
        ]),
      ]);
    });

    return el(doc, 'section', { className: 'l2d-card', 'data-section': 'emotion-map' }, [
      el(doc, 'div', { className: 'l2d-card-head' }, [
        el(doc, 'h3', { className: 'l2d-card-title', textContent: '5. Always-On Intent / Presence 情绪映射表' }),
        el(doc, 'span', {
          className: 'l2d-badge l2d-badge-info',
          'data-role': 'emotion-preview',
          textContent: `预览 ${state.previewEmotion} → ${activeRow.expressionPreset} (Mouth ${activeRow.ParamMouthForm})`,
        }),
      ]),
      el(doc, 'table', { className: 'l2d-table' }, [
        el(doc, 'thead', {}, [
          el(doc, 'tr', {}, [
            el(doc, 'th', { textContent: '情绪状态' }),
            el(doc, 'th', { textContent: 'Angle X / Y' }),
            el(doc, 'th', { textContent: 'Eye L / R' }),
            el(doc, 'th', { textContent: 'MouthForm' }),
            el(doc, 'th', { textContent: '表情预设' }),
            el(doc, 'th', { textContent: '操作' }),
          ]),
        ]),
        el(doc, 'tbody', {}, rows),
      ]),
    ]);
  }

  function renderSection6PowerVram() {
    const profile = describePowerProfile(state.config.power);
    return el(doc, 'section', { className: 'l2d-card', 'data-section': 'power-vram' }, [
      el(doc, 'div', { className: 'l2d-card-head' }, [
        el(doc, 'h3', { className: 'l2d-card-title', textContent: '6. 性能档位、空闲休眠与显存预算' }),
        el(doc, 'span', { className: 'l2d-badge l2d-badge-ok', 'data-role': 'power-summary', textContent: profile.label }),
      ]),
      el(doc, 'div', { className: 'l2d-hint', textContent: profile.summary }),
      el(doc, 'div', { className: 'l2d-grid' }, [
        el(doc, 'div', { className: 'l2d-row' }, [
          el(doc, 'span', { className: 'l2d-label', textContent: '渲染性能档位' }),
          el(
            doc,
            'select',
            {
              className: 'l2d-select',
              'data-field': 'power.tier',
              value: state.config.power.tier,
              onChange: (ev) => {
                const nextTier = ev.target.value;
                const spec = POWER_PROFILE_OPTIONS[nextTier] || POWER_PROFILE_OPTIONS.balanced_30;
                return saveConfig({
                  power: {
                    tier: nextTier,
                    vramBudgetMb: spec.recommendedVramMb,
                    textureQuality: spec.defaultTextureQuality,
                  },
                });
              },
            },
            Object.values(POWER_PROFILE_OPTIONS).map((p) => el(doc, 'option', {
              value: p.id,
              selected: p.id === state.config.power.tier ? 'selected' : null,
              textContent: p.label,
            })),
          ),
        ]),
        el(doc, 'div', { className: 'l2d-row' }, [
          el(doc, 'span', { className: 'l2d-label', textContent: `显存硬预算 (${state.config.power.vramBudgetMb} MiB)` }),
          el(
            doc,
            'select',
            {
              className: 'l2d-select',
              'data-field': 'power.textureQuality',
              value: state.config.power.textureQuality,
              onChange: (ev) => saveConfig({ power: { textureQuality: ev.target.value } }),
            },
            [
              el(doc, 'option', { value: 'high', selected: state.config.power.textureQuality === 'high' ? 'selected' : null, textContent: '高纹理 (high)' }),
              el(doc, 'option', { value: 'medium', selected: state.config.power.textureQuality === 'medium' ? 'selected' : null, textContent: '中纹理 (medium)' }),
              el(doc, 'option', { value: 'low', selected: state.config.power.textureQuality === 'low' ? 'selected' : null, textContent: '低纹理 (low)' }),
            ],
          ),
        ]),
      ]),
    ]);
  }

  function renderSection7Runtime() {
    const rt = state.runtime || {
      actualFps: null,
      rendererBackend: 'native_gl_25d',
      estimatedVramMb: null,
      vramBudgetMb: state.config.power.vramBudgetMb,
      sleeping: false,
      degradationCodes: [],
    };
    const codes = Array.isArray(rt.degradationCodes) ? rt.degradationCodes : [];
    const degradationTexts = codes.map((c) => DEGRADATION_CODE_LABELS[c] || String(c));
    const fpsText = rt.actualFps === null || rt.actualFps === undefined
      ? '待桌面端实测上报'
      : `${rt.actualFps} fps${rt.sleeping ? ' (休眠 0fps)' : ''}`;
    const vramText = rt.estimatedVramMb === null || rt.estimatedVramMb === undefined
      ? `— / ${rt.vramBudgetMb} MiB`
      : `${rt.estimatedVramMb} / ${rt.vramBudgetMb} MiB`;

    return el(doc, 'section', { className: 'l2d-card', 'data-section': 'runtime-telemetry' }, [
      el(doc, 'div', { className: 'l2d-card-head' }, [
        el(doc, 'h3', { className: 'l2d-card-title', textContent: '7. 运行时状态遥测（FPS / 后端 / 显存 / 降级原因）' }),
        el(doc, 'button', {
          type: 'button',
          className: 'l2d-btn',
          'data-action': 'refresh-runtime',
          textContent: '刷新遥测',
          onClick: () => refreshAll(),
        }),
      ]),
      el(doc, 'div', { className: 'l2d-grid' }, [
        el(doc, 'div', { className: 'l2d-row' }, [
          el(doc, 'span', { className: 'l2d-label', textContent: '实际帧率' }),
          el(doc, 'span', { className: 'l2d-mono', textContent: fpsText }),
        ]),
        el(doc, 'div', { className: 'l2d-row' }, [
          el(doc, 'span', { className: 'l2d-label', textContent: '渲染后端' }),
          el(doc, 'span', { className: 'l2d-mono', textContent: String(rt.rendererBackend || 'native_gl_25d') }),
        ]),
        el(doc, 'div', { className: 'l2d-row' }, [
          el(doc, 'span', { className: 'l2d-label', textContent: '估算显存 / 预算' }),
          el(doc, 'span', { className: 'l2d-mono', textContent: vramText }),
        ]),
      ]),
      el(doc, 'div', { className: 'l2d-hint', 'data-role': 'degradation-summary' }, [
        degradationTexts.length > 0
          ? `资源降级原因：${degradationTexts.join('；')}`
          : '资源降级原因：无（当前帧率与显存处于健康预算内）',
      ]),
    ]);
  }

  function render() {
    if (state.disposed) return;
    clearNode(container);

    const children = [
      el(doc, 'header', { className: 'l2d-header' }, [
        el(doc, 'div', {}, [
          el(doc, 'h2', { className: 'l2d-title', textContent: 'Live2D 与桌宠浮窗设置' }),
          el(doc, 'p', {
            className: 'l2d-subtitle',
            textContent: `统一配置协议 ${state.config.schema} · Web 与原生桌面端共用单一真相源`,
          }),
        ]),
        el(doc, 'span', {
          className: 'l2d-badge l2d-badge-info',
          textContent: `Revision #${state.config.revision}`,
        }),
      ]),
    ];

    if (state.notice) {
      const toneClass = state.notice.tone === 'error'
        ? 'l2d-banner l2d-banner-error'
        : (state.notice.tone === 'ok' ? 'l2d-banner l2d-banner-ok' : 'l2d-banner');
      children.push(el(doc, 'div', { className: toneClass, 'data-role': 'notice', textContent: state.notice.text }));
    }

    children.push(
      renderSection1Models(),
      renderSection2Decomposer(),
      renderSection3Interaction(),
      renderSection4LipSync(),
      renderSection5EmotionMap(),
      renderSection6PowerVram(),
      renderSection7Runtime(),
    );

    container.appendChild(el(doc, 'div', { className: 'l2d-root', 'data-panel': 'live2d-pet' }, children));
  }

  render();
  if (options.autoLoad !== false) {
    refreshAll();
  }

  return {
    getState: () => ({
      config: normalizeLive2dConfig(state.config),
      models: state.models.slice(),
      runtime: state.runtime ? { ...state.runtime } : null,
      activeJobId: state.activeJobId,
      activeImportJob: state.activeImportJob ? { ...state.activeImportJob } : null,
      pollSeq: state.pollSeq,
      notice: state.notice ? { ...state.notice } : null,
      previewEmotion: state.previewEmotion,
    }),
    refresh: refreshAll,
    saveConfig,
    activateModel,
    triggerStudioImport,
    pollImportJob,
    cancelImportJob,
    destroy: () => {
      state.disposed = true;
      stopPolling();
      clearNode(container);
    },
  };
}
