# 外挂探针扩展契约（Drop-In Sensor Spec · v2.4）

把任意文件放进插件数据目录下的 `sensors/`（路径见 `GET /api/p/always-on-intent/status -> envCatalog.sensorsDir`，默认 `<AgentSoulDataDir>/plugins/always-on-intent/data/sensors/`），然后在工作台「环境探针与触发点」点一次 **「扫描新探针」**（或调用 `POST /api/p/always-on-intent/sensor-registry/rescan`），它就会立刻进入 `envCatalog`、暴露给模型并受用户启停开关控制。

**核心边界**：只有你放入该目录的文件会被加载；模型永远不能自己写文件或私自启用探针，且所有探针均做 `try/catch` 异常隔离。首次启动时，插件会从 `sensors-builtin/` 自动复制 3 个开箱示例探针（`host_long_restart.mjs`、`browser_long_stay.mjs`、`steam_store_browse.mjs`），之后绝不覆盖你的修改或删除。

---

## 方式 A：声明式 `.json`（适合 Python / PowerShell / AHK 外部脚本推信号）

在 `sensors/` 放一个 `my_sensor.json`：

```json
{
  "sensorKey": "my_custom_watcher",
  "label": "自定义外部监控探针",
  "domain": "task",
  "privacyNote": "仅推送结构化事件，不采集正文",
  "supportedTriggerKinds": ["sensor:my_job_done"],
  "supportedTags": ["job_done", "dev_work"],
  "liveSample": "由本地脚本推送至 /api/p/always-on-intent/signal",
  "enabledByDefault": true
}
```

你的外部脚本在条件满足时，直接 `POST http://127.0.0.1:7310/api/p/always-on-intent/signal`（带 `x-soul-token` 头）：

```json
{
  "triggerKind": "sensor:my_job_done",
  "appName": "python",
  "appCategory": "terminal",
  "domain": "task",
  "signalTags": ["job_done"],
  "rhythm": "steady",
  "dwellSec": 60,
  "timeBucket": "evening",
  "untrustedTitle": "Training epoch 50 completed"
}
```

---

## 方式 B：托管式 `.mjs`（直接由插件运行，支持 3 种钩子）

在 `sensors/` 放一个 `my_sensor.mjs`，导出 `meta` 和以下任意一个或多个钩子：

```js
export const meta = {
  sensorKey: 'my_demo_sensor',                 // 必填，小写 [a-z0-9_-]
  label: '我的演示探针',                        // 展示名
  domain: 'life',                              // 'task' | 'life' | 'mixed'
  privacyNote: '仅检查 XXX 状态，零内容采集',
  supportedTriggerKinds: ['sensor:my_event'],  // 必填，须带 sensor:/life:/task:/custom: 命名空间
  supportedTags: ['my_tag'],                   // 可选结构化标签
  pollIntervalMs: 30000,                       // 若使用 poll()，轮询间隔（>=5000ms）
  enabledByDefault: true,
};

export async function probe(probeCtx) {
  return { available: true, liveSample: '就绪' };
}

// 钩子 1（推荐，零额外轮询开销）：复用水位探针的前台窗口样本
export function onDesktopSample(sample, ctx) {
  // sample = { processName, title, idleSec, ts }
  // ctx.emit({ triggerKind, appName, appCategory, domain, signalTags, rhythm, dwellSec, timeBucket, untrustedTitle })
}

// 钩子 2：定时轮询（按 meta.pollIntervalMs）
export async function poll(ctx) {}

// 钩子 3：插件启动/重载时执行一次，可返回 cleanup 函数
export function start(ctx) {
  return () => {};
}
```

---

## 字段白名单速查

| 字段 | 允许值 |
| --- | --- |
| `triggerKind` | `sensor:<slug>` / `life:<slug>` / `task:<slug>` / `custom:<slug>`（小写字母、数字、下划线，2~40 位） |
| `appCategory` | `ide`, `browser_docs`, `browser_general`, `game`, `modding`, `video`, `music`, `creative`, `terminal`, `files`, `social`, `ai_tool`, `notes`, `other` |
| `rhythm` | `high_input_flow`, `low_input_high_switch`, `paused`, `scrolling_review`, `steady` |
| `timeBucket` | `late_night`, `morning`, `noon`, `afternoon`, `evening` |
| `domain` | `task`, `life`, `mixed` |
