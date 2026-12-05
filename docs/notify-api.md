# 提示音与语音播报（notify）—— 内核接口与实现说明

智能体**需要你操作**（attention）或**一轮任务做完**（done）时提示你。提示内容可以是默认提示音、一句语音播报（本机合成或调用接口合成），或常用语音库里存好的一条。音量可调；合成过的语音存在本地重复使用。

- 接口约定：`CONTRACT-notify.md`（v1）。本文按约定实现，**字段只增不删、不改含义**；比约定多出来的字段在下文标「增补」。
- 内核模块：`src/notify/`；网页端：`src/web/notify-client.js`（播放器）、`src/web/notify-settings.js`（设置页一节）。
- 原生桌面端由另一个分支（`feat/notify-native`）按同一份约定实现，本文不涉及它的代码。

## 1. 模块与数据位置

| 文件 | 做什么 |
|---|---|
| `src/notify/hooks.mjs` | 挂钩口（零依赖）：`notifyAttention()`、`notifyTurnEnd()`、`withTurnNotify()`。没装服务时什么都不做 |
| `src/notify/index.mjs` | `installNotify({ config })`：按 dataDir 建一个服务（幂等），挂到挂钩口上 |
| `src/notify/service.mjs` | 把配置、密钥、合成、缓存、事件中心串起来；回合结束的分类与「别吵」规则 |
| `src/notify/events.mjs` | 事件中心：SSE、心跳、轮询兜底、sink 路由、冷却、seq |
| `src/notify/settings.mjs` | 默认值、逐项校验、部分更新、原子落盘 |
| `src/notify/chime.mjs` | 默认提示音（代码现算的 16-bit PCM WAV） |
| `src/notify/wav.mjs` | WAV 编码、解析、规整（流式头修正、统一转 16-bit PCM） |
| `src/notify/tts-local.mjs` | 本机合成：PowerShell 调 Windows `System.Speech` |
| `src/notify/tts-api.mjs` | 接口合成：OpenAI 兼容 `POST {baseUrl}/v1/audio/speech` |
| `src/notify/secret.mjs` | 语音接口密钥：DPAPI，与模型密钥同一种存法 |
| `src/notify/cache.mjs` | 语音缓存 = 常用语音库 |
| `src/notify/powershell.mjs` | 跑固定脚本、数据只走 stdin、单行信封回结果 |
| `src/notify/http.mjs` | `/api/notify/*` 与两个网页脚本的路由 |

| 数据 | 位置 |
|---|---|
| 配置 | `<dataDir>/notify/settings.json`（不进 `config.json`，见 §9） |
| 事件序号 | `<dataDir>/notify/state.json`（`{"seq":N}`，重启后接着往上数） |
| 语音缓存 / 常用语音库 | `<dataDir>/notify/audio/<id>.wav` + `audio/index.json` |
| 语音接口密钥 | `<安装根>/data/secrets/notify-tts.dpapi`（DPAPI 密文，与 SecretStore.exe 同一位置、同一格式） |

## 2. 鉴权与 Host 白名单

沿用内核现有规则，不另起一套：

- **Host 白名单**：两层监听最前面的 `hostAllowed()` 照旧生效（外来 Host 回 421，防 DNS 重绑定）。
- **读**（`GET` / `HEAD`）：和其它只读 `/api/*` 同级，不要令牌。事件流、轮询、配置、提示音、缓存音频、语音清单、常用语音列表、状态都在这一类。
  - 例外的只有一件事、而且不挡请求：`client=native` 的事件流 / 轮询要**带对内核令牌**（`X-Soul-Token` 头，或 `?token=`，判据与其它接口同一个 `auth.ok`）才算「原生端在线」、才影响 `auto` 的路由。没带对的照样能连、照样收事件，只是不算在线（见 §6、§9）。
- **写**（`POST` / `DELETE` / 其它）：和 `POST /api/config` 同级，要令牌（`X-Soul-Token` 头）。判据加在 `src/web/auth.mjs` 的 `needsAuth()` 里一行：`/api/notify` 前缀下非 GET/HEAD 一律要令牌。内外两层（`core-entry.mjs` 的外层闸、`server.mjs` 的内层闸）都用这同一个函数。
- 只读模式（`AGENT_SOUL_READONLY=1`）：写接口不在写面清单里，被只读闸挡下（403）；服务自己也不写盘（不存 seq、不合成新语音、事件里的语音播报只用缓存命中，否则回退默认提示音）。
- 网页拿令牌：页面同源注入的 `window.__SOUL_TOKEN`（`server.mjs` 的 `PAGE_INJECT`）。设置页用现有的 `/shared/api.js` 自动带上；播放器只读不写，需要时放在请求头里，绝不拼进地址。

## 3. 配置

### `GET /api/notify/config`

```json
{
  "enabled": true,
  "volume": 70,
  "playOn": "auto",
  "cooldownSec": 3,
  "events": {
    "attention": { "enabled": true, "minTurnSec": 3, "sound": { "mode": "chime", "text": "需要你来处理一下", "phraseId": null } },
    "done":      { "enabled": true, "minTurnSec": 5, "includeFederation": false, "sound": { "mode": "chime", "text": "任务完成了", "phraseId": null } }
  },
  "tts": {
    "engine": "local",
    "local": { "voice": "", "rate": 0 },
    "api":   { "baseUrl": "", "model": "tts-1", "voice": "alloy", "format": "wav", "hasKey": false, "keySource": "none" }
  },
  "cache": { "maxEntries": 200, "maxMB": 50 }
}
```

`tts.api.keySource`（增补）：`dpapi` / `env` / `none`，只是来源标签。

`events.attention.minTurnSec`、`events.done.includeFederation`（增补，第二轮两端共同约定，见 `wt/R2-DECISIONS.md`）：旧的 `settings.json` 里没有这两项时按默认值补上；原生端设置页由原生端分支按同一份约定加上。

| 字段 | 默认 | 取值 |
|---|---|---|
| `enabled` | `true` | 布尔。`false` 时不发任何事件（测试按钮除外） |
| `volume` | `70` | 0–100 整数；客户端播放增益 = `volume/100` |
| `playOn` | `auto` | `auto` / `native` / `web` / `both`，见 §6 |
| `cooldownSec` | `3` | 0–3600 整数；同一类事件在这么多秒内只发一次 |
| `events.*.enabled` | `true` | 布尔 |
| `events.attention.minTurnSec` | `3` | 0–86400 整数；只管「回合停下待处理」（步数上限、熔断、出错、超时停下）：回合用时不到这么多秒不提示。`ask_user` 提问不受它约束，一律立即提示（见 §7） |
| `events.done.minTurnSec` | `5` | 0–86400 整数；只管「任务完成」：回合用时不到这么多秒不提示（见 §7） |
| `events.done.includeFederation` | `false` | 布尔；联邦投递（别的智能体投进来的消息）触发的回合，做完要不要提示。这类回合里调 `ask_user`、或停下待处理，照样提示（见 §7） |
| `events.*.sound.mode` | `chime` | `chime`（默认提示音）/ `tts`（把 `text` 合成播报）/ `phrase`（常用语音库里 `phraseId` 那一条） |
| `events.*.sound.text` | 见上 | ≤ 500 字（按码点数）；`mode=tts` 时不能为空 |
| `events.*.sound.phraseId` | `null` | `null` 或 16 位十六进制；`mode=phrase` 时必须存在于库里 |
| `tts.engine` | `local` | `local` / `api` |
| `tts.local.voice` | `""` | 空 = 系统默认；要念的文字含中文而默认语音不是中文时，自动换成本机装着的第一个中文语音 |
| `tts.local.rate` | `0` | -10–10 整数 |
| `tts.api.baseUrl` | `""` | 空或 http(s) 地址，不许带账号密码 |
| `tts.api.model` / `voice` | `tts-1` / `alloy` | 1–100 字符单行文字 |
| `tts.api.format` | `wav` | 目前只接受 `wav` |
| `cache.maxEntries` / `maxMB` | `200` / `50` | 1–10000 / 1–2048 整数；只算未固定、未被引用的条目 |

### `POST /api/notify/config`（要令牌）

- 部分更新：只写要改的项，没提的不动。成功返回 200 + 完整配置（与 GET 同形）。
- 校验先攒齐全部错误再返回：**有一条不过就一个字都不改**。400 的形状：
  `{ "ok": false, "error": "音量要是 0 到 100 之间的整数；…", "errors": [ { "field": "volume", "message": "…" } ] }`
- 未知字段报「没有这个配置项」；只读字段 `tts.api.hasKey` / `keySource` 静默忽略（客户端把整份配置原样 POST 回来不会报错）。
- 跨字段：只查这次动到的那一类事件的 `sound`（`tts` 要有文字、`phrase` 要有且存在）。
- **密钥只写不读**：`{"tts":{"api":{"key":"…"}}}` 保存，`""` 清除。不能含空白或控制字符，最长 1024。先存密钥、再写配置：密钥没存进去（500 + 原因），这次整个不改。任何响应、日志、配置文件里都没有密钥。
- 改了事件的语音播报文字或合成参数，会在后台**预先合成**一次放进缓存（第一次真响时不用等）。

## 4. 声音

### `GET /api/notify/chime/attention`、`GET /api/notify/chime/done`

`audio/wav`，44.1 kHz、16-bit PCM、单声道，代码现算、不带素材文件：

- attention：上扬的双音 E5 → A5（约 0.66 秒）；done：柔和的下行大三和弦琶音 G5 → E5 → C5（约 1.2 秒）。
- 每个音 8 ms 余弦起音、20 ms 余弦收尾；整体归一化到峰值 0.6（约 -4.4 dBFS），不削顶；首尾样本为 0。

### `POST /api/notify/tts`（要令牌）

请求 `{ "text": "…", "engine"?: "local"|"api", "voice"?: "…", "save"?: false, "name"?: "…" }`；
返回 `{ "id": "<16 位十六进制>", "cached": true, "bytes": 12345, "durationMs": 900, "url": "/api/notify/audio/<id>" }`，增补 `engine`、`pinned`、`name`。

- `engine` 不给就用配置里的；接口地址 / 模型取当前配置。
- `voice` 三种写法（`POST /api/notify/phrases` 同样）：
  - 不给或 `null`：用配置里存的（本机取 `tts.local.voice`，接口取 `tts.api.voice`）；
  - `""`（空字符串）：本机引擎的**系统默认**语音（念中文时自动换成已安装的中文语音），**不是**「用已保存的语音」。原生端设置页试听草稿时，语音选的是「系统默认」就明确传 `"voice": ""`；
  - 接口引擎传 `""` 回 400（接口没有「系统默认」，也不悄悄换成存的音色）。
- 增补 `rate`（-10–10 整数，只对本机引擎有意义）：不给就用配置里的语速。原生端设置页是「先改草稿、再保存」，试听草稿里的语速要靠它；`POST /api/notify/phrases` 同样认。
- `save: true`：同时存进常用语音库并固定（`name` 为名字，不给就取文字前 24 字）。
- 文字 ≤ 500 字。缓存命中时不需要引擎可用（离线也能拿到合成过的）。

| 状态码 | 什么时候 |
|---|---|
| 400 | 参数不对（空文字、超长、engine 不认识、voice 含换行、接口引擎的 voice 是空字符串…）；接口引擎还没填地址 |
| 503 | 本机引擎不可用（非 Windows） |
| 500 | 本机合成失败（例如语音名不存在，原因原样带回）；文字里只有标点或符号、念不出声音；合成结果超过 20 MB（约 8 分钟，500 字配最慢语速、或满篇表情符号才会到） |
| 502 | 接口合成失败：连不上、HTTP 错误（带状态码与对方的错误说明）、返回的不是 WAV |
| 504 | 接口超时（默认 20 秒，含收完音频） |

### `GET /api/notify/audio/<id>`

`audio/wav`。所有进缓存的音频都规整过：标准 44 字节头、头里长度与实际一致、16-bit PCM。编号格式不对 400，没有 404。GET 一次记一次使用（HEAD 不算）。

### `GET /api/notify/voices`

`{ "available": true, "local": [ { "name": "Microsoft Huihui Desktop", "culture": "zh-CN", "gender": "Female" } ] }`。非 Windows 或列不出来时 `available:false`，增补 `error` 说原因。结果缓存 5 分钟（失败只记 10 秒），`?refresh=1` 强制重列。

## 5. 常用语音库

「缓存」和「常用语音库」是同一份东西：库里每一条都是一段缓存好的 WAV，**固定**的就是常用语音。

- `GET /api/notify/phrases` → `{ "items": [ { "id", "name", "text", "engine", "voice", "bytes", "durationMs", "createdAt", "lastUsedAt", "uses", "pinned" } ] }`
  - `createdAt` / `lastUsedAt` 是 ISO 8601 字符串（如 `2026-12-03T10:00:00.000Z`）；增补 `url`。
  - 固定的排前面，其余按最近使用从新到旧。
- `POST /api/notify/phrases`（要令牌）：`{ "text", "name"?, "engine"?, "voice"? }`，合成或命中缓存后固定这一条并返回它（增补 `cached`）。
- `GET /api/notify/phrases/<id>`（增补）：单条。
- `POST /api/notify/phrases/<id>`（要令牌）：`{ "name"?, "pinned"? }`；别的字段 400。
- `DELETE /api/notify/phrases/<id>`（要令牌）：`{ "ok": true, "id", "referencedBy": ["done"] }`。`referencedBy`（增补）说明哪一类事件正用着它；删掉后那一类会回退默认提示音（事件里带 `fallback`）。

规则：

- **缓存键** = `sha256(engine|voice|rate|model|host|text)`，id 取前 16 位十六进制。本机引擎 `model`、`host` 为空；接口引擎 `rate` 为空，`host` 是接口地址的主机名（含非默认端口、小写）。文字先去首尾空白、统一换行、去控制字符。
- **淘汰**：未固定、且没被事件配置引用（`phrase` 用着的那条、`tts` 文字对应的那条）的条目，超过 `maxEntries` 条或 `maxMB` 时，按最近使用时间从旧到新淘汰；固定的、被引用的永不淘汰，也不占名额。刚合成、马上要返回的那条本轮不淘汰。取消固定不当场淘汰（不让刚点的那条在眼前消失），下次新增时再按规则来。
- **并发**：同一个键并发合成只合成一次（在途合并）；失败不进缓存，下一次重新合成。
- 索引坏了不删音频：没登记的 wav 作为「恢复的语音」重新挂回列表（未固定，按 LRU 慢慢淘汰）。

## 6. 事件流

### `GET /api/notify/stream?client=native|web`

SSE。连上先发一行注释 `: connected`；之后每条事件一行 `data:`；每 15 秒一行注释心跳 `: ping`。

```
data: {"type":"notify","seq":12,"kind":"done","sessionId":"…","title":"任务完成","text":"这一轮做完了（用时 1 分 12 秒，8 步）","audio":{"url":"/api/notify/chime/done","volume":70,"mode":"chime"},"sink":"native","ts":1733240000000,"source":"turn"}
```

| 字段 | 说明 |
|---|---|
| `type` / `seq` / `kind` / `sessionId` / `title` / `text` / `audio.url` / `audio.volume` / `sink` / `ts` | 约定字段。`title` ≤ 60 字、`text` ≤ 160 字，单行 |
| `audio.mode`（增补） | 实际用的声音：`chime` / `tts` / `phrase` |
| `source`（增补） | `turn`（回合结束）/ `ask_user` / `test` |
| `reason`（增补） | 回合停下待处理的原因：`max-steps` / `loop-guard` / `huanqi-break` / `error` / `timeout` |
| `fallback` | 语音播报失败（或常用语音找不到）时为 `"chime"`，`audio.url` 已换成默认提示音 |
| `fallbackReason`（增补） | 回退的中文原因。内核日志里按原因分开说：常用语音找不到（被删了）/ 语音合成超时 / 只读模式下缓存里没有 / 语音合成失败 —— 常用语音被删不记成「语音失败」 |
| `test`（增补） | 测试事件为 `true` |

- `client` 缺省为 `web`；其它值 400。增补 `?after=<seq>`：重连时补发 seq 更大、且 60 秒内的事件（不带 after 不补发旧事件）。
- 每个连接收到同一条事件，客户端只在 `sink` 是自己或 `all` 时出声。
- 连接断开立刻从名单里摘掉；没人连着时心跳定时器停掉。最多 32 个连接，满了回 503。

### sink 路由（在事件发出那一刻算）

| `playOn` | sink |
|---|---|
| `auto` | 有**带对令牌的**原生端连着事件流，**或 20 秒内带 `client=native` 和令牌轮询过** → `native`；否则 `web` |
| `native` / `web` | 照字面 |
| `both` | `all` |

### 轮询兜底：`GET /api/notify/recent?after=<seq>`

返回 `{ "items": [...], "seq": <最新 seq> }`，items 是环形缓冲（最近 100 条）里 seq 比 after 大的。after 缺省按 0；不是非负整数 400；比当前 seq 还大（内核状态丢过）按 0 算。增补 `client=native|web`：原生端只轮询不连流时带上 `client=native`（并带令牌），它才算「在线」。客户端应跳过 `ts` 太旧的事件（网页播放器跳过 30 秒前的），并按 `(seq, ts)` 去重：seq 可能倒退（只读模式不落盘、`state.json` 丢了），倒退之后的新事件 ts 更新。

### 测试：`POST /api/notify/test`（要令牌）

`{ "kind": "attention"|"done" }` → 立即发一条标题「测试提示音」的事件（`test:true`），返回 `{ "ok": true, "event": {…} }`。测试事件**不受总开关、单类开关与冷却约束**（用户明确点的），但照常按 `playOn` 路由、按配置解析声音。

### 状态：`GET /api/notify/status`（增补，`GET /api/notify` 同）

连接数（`clients: { web, native, nativeUnverified }`：`native` 只数带对令牌的，`nativeUnverified` 是自称原生端、令牌不对的）、原生端是否在轮询、当前 sink、seq、最近一条事件、各类被挡下的计数、合成引擎可用性、密钥有没有与存在哪、缓存条数与大小。设置页用它显示「原生端在线 · 现在由原生端放」，有 `nativeUnverified` 时另起一句说明。

## 7. 触发时机与挂钩点

挂钩都很小，提示音坏了不影响调用方（挂钩口不抛错、不等结果）。

| 挂钩点 | 改动 | 发什么 |
|---|---|---|
| `src/harness/session-runtime.mjs`：`createHarnessRuntime()` 返回对象里的 `runTurn` | `runTurn: withTurnNotify(runTurn)` + 一行 import | 回合结束后调 `notifyTurnEnd()`，由服务分类 |
| `src/tools/ask.mjs`：`ask_user` 把问题登记好之后（未被宪章拦下的那条路） | 一行调用 + 一行 import | `attention`，标题「智能体在等你回答」，正文是问题 |
| `src/federation/session-router.mjs`：`deliverNative()` 里触发回合的那一行 | `runTurn(sid, null, {})` → `runTurn(sid, null, { origin: 'federation' })` | 不发；只是标明「这一回合是联邦投递触发的」，`runTurn` 本身不认这个字段 |
| `src/core-entry.mjs`：Harness 运行态建好之后 | 4 行：`installNotify({ config })` | 内核启动即挂上服务（路由第一次被访问时也会幂等地装一次） |
| `src/web/server.mjs`：路由链里静态脚本之后 | 一块 9 行：命中 `/api/notify/*`、`/notify-client.js`、`/notify-settings.js` 就整体交给 `src/notify/http.mjs` | — |
| `src/web/auth.mjs` | 一行判据 | 写操作要令牌 |

回合结束的分类（`classifyTurn`）：

| 回合结果 | 发 |
|---|---|
| 正常结束（`ok:true`、没有下面这些标志） | `done` |
| 到步数上限（`maxStepsReached`） | `attention`，`reason:max-steps` |
| 死循环守卫熔断（`loopGuardTriggered`） | `attention`，`reason:loop-guard` |
| 连续空转熔断（`huanqiBreak`） | `attention`，`reason:huanqi-break` |
| 出错（`ok:false` 且有 `error`） | `attention`，`reason:error`（不带错误原文：可能含敏感信息） |
| 超时被停下（中止原因 `turn_timeout:*`） | `attention`，`reason:timeout` |
| 被人中止 / 页面断开 / 父任务中止 / 关机 | 不发（那是人自己按的） |
| 「会话正忙」的拒绝、参数错误抛出 | 不发（那不是一个回合） |

「别吵」的规矩：

- **两类各管各的最短回合时长**（第二轮起；设置页两张卡片各有一格）：短回合里人多半还盯着屏幕；没配模型时每轮秒错，也不会每发一句就响一次。
  - 正常做完：回合用时 < `events.done.minTurnSec`（默认 5 秒）不发；
  - 停下待处理（步数上限、熔断、出错、超时停下）：回合用时 < `events.attention.minTurnSec`（默认 3 秒）不发，**不再**受 `events.done.minTurnSec` 约束；
  - `ask_user` 的提问不走这里，一律立即提示，不受任何最短时长约束。
- **联邦投递的回合做完默认不响**：别的智能体把消息投进来（`session-router.mjs` 的 `deliverNative()`）触发的回合带 `origin:'federation'`，`events.done.includeFederation` 为 `false`（默认）时做完不发「任务完成」——那不是人交代的活。这类回合里调 `ask_user`、或者停下待处理，照样提示。会话正在跑、投递被注入进当前回合（steer）的，那一回合本来就不是联邦投递触发的，照常按「任务完成」处理。
- **同一回合里已经响过「需要操作」**（例如中途 `ask_user`），回合结束就不再补一声。
- **子任务回合不发**：`spawnSubtask` 在运行态内部直接调的是没包装的 `runTurn`。
- 只挂在 Harness 回合上：QQ（Aurabot）、手机通道、`delegate` 工具这些直接调 `loop.turn()` 的后台回合不响。走 Harness 的有对话页的 `/api/turn` 与联邦投递。
  - 这是有意的取舍：QQ / 手机通道的人不在电脑前，桌面响了没人听、在场的人反被打扰；`delegate` 是父回合的一部分，父回合结束时会响。
  - 但这些回合里的 `ask_user` 照样响「需要你操作」：问题登记在本机的待回答页，要人到电脑前回答。
- 同类事件在 `cooldownSec` 内只发一次（被挡下的不占 seq）；`enabled:false` 时不发任何事件。

关于「工具授权 / 确认」：查过 Harness 与工具注册表，现在**没有**「等人批准再执行工具」的流程（`tools.guard` 只会直接否决，不会停下来问人），所以没有挂钩点；以后加了这种流程，在等待的那一刻调一次 `notifyAttention()` 即可。宪章拦下的 `ask_user` 问题不响（问题没送出去，模型会换个问法）。

## 8. 网页端

### 播放器 `src/web/notify-client.js`（零依赖经典脚本）

引入它的页面：`galaxy.html`（首页 / 星系对话）、`shell.html`（`/chat`）、`settings.html`、`ask.html`（待回答）。

- 订阅 `/api/notify/stream?client=web`；收到 `sink` 为 `web` / `all` 的事件，用 WebAudio 播放并按 `volume/100` 缩放；跳过 30 秒前的旧事件。
- **一个浏览器只连一条事件流**：浏览器对同一主机最多开 6 条 HTTP/1.1 连接（所有标签页合计），每个页面各挂一条长连接，开到第 6 个页面别的请求就全卡住。所以用 Web Locks 选一个「领头」页面连事件流，事件经 BroadcastChannel 转给同一浏览器里的其它页面；领头页关掉后排队的下一个页面接手。没有 Web Locks（例如用局域网地址打开、不是安全上下文）时改用 4 秒一次的短轮询。
- 自动播放限制：在用户第一次点击 / 按键时解锁 AudioContext。还没解锁就来了提示音 → 记下这一条，左下角弹一个小提示「点一下页面即可开启声音」（一分钟最多一次，8 秒自动消失，右下角留给页面自己的 toast），解锁后补放 15 秒内的那一条。
- 同一条事件只由一个页面出声：**每条事件一把 Web Lock**（名字带 seq 与 ts，`ifAvailable`），先拿到的页面出声并攥 60 秒，别的页面拿不到就不响。已解锁声音的页面当场认领；没解锁的等 1.1 秒以上再认领（可见的先于后台的）——后台页的定时器会被浏览器压到约 1 秒一次，等得不够久的话，能出声的后台页会输给出不了声的前台页。
  - 第一轮用的是「一把锁排队 + 锁里读写 localStorage」。localStorage 在页面之间不是强一致的（Chromium 各渲染进程各有一份缓存、别的页面的改动异步同步过来），两个都已解锁、当场认领的页面会都读到「还没人认领」。第二轮复核在无界面 Edge 里开 4–5 个都解锁的页面、每轮发 8–10 条事件实测：旧写法两轮里有一轮 10 条响了 13 次，新写法四轮都正好一条一次。
- 去重与认领都认 `(seq, ts)`：内核 seq 倒退之后（只读模式、`state.json` 丢失）ts 更新的新事件照样响，同一条重放不响。
- 浏览器阻止本站 Cookie 时，**localStorage 和 Web Locks 一起被拒**（无界面 Edge 实测：两者都 `SecurityError`，BroadcastChannel 照常能用），所以没有领头页，各页面各自 4 秒一次短轮询：
  - 认领后经 BroadcastChannel 广播「这一条我放了」，别的页面就不再响；每个页面的轮询相位随机错开，同时打开的几个页面（浏览器恢复会话）不会一直撞在同一毫秒。实测 3 个页面、6 条事件：修之前响 47 次（每个页面各响一遍、还把半分钟内的旧事件补放一遍），修之后 6 次。
  - 第一轮写的「只由领头页出声」在真浏览器里用不上：锁被拒，根本选不出领头页。
- 短轮询的页面第一次拿到数据只记下进度，不把打开页面之前（半分钟内）的旧事件补放一遍——和事件流不带 `after` 时一致。
- 领头页断线自己重连（带 `after=<最后的 seq>` 补发），连续失败先用 `/api/notify/recent` 轮询顶着。
- 只播放 `/api/notify/` 下的地址。对外暴露 `window.AgentSoulNotify`：`play(url, volume)`、`unlock()`、`onEvent(fn)`、`status()`（含 `role`：leader / follower / poll）。
- 2026-12-03 在无界面 Edge 里实测：三个页面只占一条事件流；只有点过页面的那个出声，其余页面不响也不弹提示；关掉领头页后另一个页面接手。复核时补了 `test/notify-client.test.mjs`，在 `node:vm` 里模拟多页面把这些行为固定下来（见 §10）。
- 已知边界：领头页被浏览器冻结（不是关掉）时，它攥着锁、事件转不出去。按 Chromium 冻结后台页的规则，持有 Web Lock 的页面不在冻结之列，所以预计不会发生；复核时没有在真浏览器里复现，别的浏览器也没核实。同一台机器用两个不同地址（`localhost` 与 `127.0.0.1`）各开页面，算两个「浏览器」，各响一次。

`ask.html`（待回答页）：

- 提交回答时带上同源注入的令牌（`X-Soul-Token`）：`/api/answer` 要令牌，原来不带，「提示音响了 → 去回答」断在最后一步。
- 页面开着的时候令牌换了（`data/token.txt` 被删、内核换了数据目录；内核重启本身不换令牌）：401 时重新 GET 一次本页（和打开页面时拿令牌是同一条路，不是新开的口），用新令牌再送一次，写好的回答不用重打。新令牌只放在页面的局部变量里，不给 `window.__SOUL_TOKEN` 赋值。
- 10 秒一次的自动刷新原来会整块重建卡片，「自己写…」框里写了一半的回答会被冲掉；现在框开着或正在送出时只更新计数。

`server.mjs` 的 `injectPage()` 判断「页面自己给令牌赋过值、不用再注入」的正则是 `/window\.__SOUL_TOKEN\s*=(?!=)/`：只认赋值，`==` / `===` 这类比较不算（第二轮改的；原来比较也被当成赋值，页面就拿不到令牌）。

### 设置页一节 `src/web/notify-settings.js`（ES 模块）

渲染进 `settings.html` 的 `#sec-notify`：总开关；音量滑块（松手时用新音量试听一声）；播放端；冷却时间；两类事件各自的开关、最短回合时长（「需要你操作」那张只管停下待处理）、内容（默认提示音 / 语音播报文字 / 常用语音）、试听、「发一条测试提示」；「任务完成」那张还有「别的智能体投来的消息（联邦投递）做完也提示」；数字框清空不当 0 存，退回原值；合成引擎切换（本机：语音下拉、语速；接口：地址、模型、音色、密钥只写不读）；常用语音库（列表、播放、固定 / 取消固定、改名、删除、新增）与缓存上限。改一项存一项、立刻生效，不进页面底部的 config.json 保存栏。

两个脚本放在 `src/web/` 顶层而不是 `shared/`：发版的 htmlpatch 只收 `src/web` 顶层的 html / css / js，放进 `shared/` 的话只打界面补丁的用户会拿到引用了却不存在的脚本。

## 9. 设计取舍

- **配置不进 `config.json`**：`config.json` 在安装根，发版 / 重建会被模板覆盖；dataDir 是用户数据，升级不动。提示音要热生效，不该和「改了要重启」的字段表混在一起；也避免和别的分支改同一张字段表。
- **密钥**：照内核现有存法——`<安装根>/runtime/SecretStore.exe`（DPAPI，CurrentUser）、provider 固定为 `notify-tts`、秘密只走 stdin。开发目录里没有编译好的 SecretStore.exe 时，退到 PowerShell 直接调 DPAPI：**同一个熵（`AgentSoul/SecretStore/v1/notify-tts`）、同一个文件**。2026-12-03 用 `build/SecretStore.cs` 临时编出的 exe 双向核对过：PowerShell 写的它能解，它写的 PowerShell 能解。非 Windows 拒绝保存（不退回明文），可改用环境变量 `AGENT_SOUL_TTS_KEY`。
- **PowerShell 调用**：固定脚本作 `-Command` 参数（脚本只用单引号，不含双引号与反斜杠，构造时校验），文字 / 语音名 / 路径 / 密钥打成 JSON 走 stdin，结果以 `OK:<base64>` / `ERR:<base64>` 单行回来（不受控制台 GBK 编码影响）。**不用 `-ExecutionPolicy Bypass -EncodedCommand`**：本机实测这一组合会被安全软件挂住（无输出、不退出，直到超时被杀），去掉任一项都在 0.2 秒内返回；这正是恶意脚本最常见的启动姿势，用户机器上的杀毒拦它天经地义。执行策略本来就不管 `-Command` 字符串。
- **WAV 统一规整成 16-bit PCM**：接口按流式返回的 WAV 头里长度常是 `0xFFFFFFFF` / 0；采样格式也不一。规整后播放端只需认一种。
- **事件里的语音播报**：合成最多等 15 秒，超时或失败回退默认提示音（带 `fallback`），合成本身不取消，做完进缓存，下一次直接命中；改配置与第一个客户端连上时预先合成。
- **seq 落盘**：内核重启后接着往上数，轮询的客户端不会被「seq 倒退」卡住；万一状态丢了，`after` 比当前大按 0 算。
- **原生端在线的判定**包含轮询：只轮询、不连事件流的原生端带上 `client=native`（和令牌），`auto` 也能正确路由。
- **事件流的鉴权**：读事件仍与 `/api/questions` 等只读接口同级、不要令牌（约定的口径；内容也同级）。跨站网页读不到内容（没有 CORS），DNS 重绑定被 Host 白名单挡下。
  - 但「谁算原生端在线」要带对令牌（复核时改的）。原来不认令牌，代价不止「本机任意进程能冒充」：跨站网页用一个 `fetch('http://127.0.0.1:7310/api/notify/stream?client=native', {mode:'no-cors'})`（读不到内容，但连接能一直挂着）或每 15 秒一个 `<img src=…/recent?client=native>`，就能让 `auto` 一直判「原生端在线」、网页端从此不响。
  - 带令牌的原生端不受影响（原生端所有请求都带 `X-Soul-Token`）；拿不到令牌的原生端照样能收事件，`native` / `both` 照常响，只有 `auto` 不算它，设置页会提示。
  - 仍然存在的：本机能读 `token.txt` 的进程可以冒充（它本来就能做更多事）；本机进程能占满 32 个连接让别人 503（本机拒绝服务，不处理）。

## 10. 测试

| 文件 | 覆盖 |
|---|---|
| `test/notify-wav-chime.test.mjs` | 提示音 RIFF 头与各段长度、16-bit PCM、峰值不削顶、首尾为 0、相邻样本无跳变、上扬 / 下行；流式头规整、24 位 / 浮点转换、坏文件报错 |
| `test/notify-cache.test.mjs` | 缓存键与 id、命中不再合成、并发只合成一次、失败不进缓存、按条数 / 大小的 LRU 淘汰、固定与被引用的不淘汰、刚合成的不淘汰、改名 / 固定 / 删除、重开读回、索引损坏的恢复、只读模式 |
| `test/notify-tts.test.mjs` | 接口地址拼接（/v1 不重复）、请求体与鉴权头、流式 WAV 规整、超时、HTTP 错误不带密钥、非 WAV、连不上（全部本地 mock，不连外网）；本机合成的命令构造与转义、信封解析、非 Windows、找不到 PowerShell、语音清单强制刷新的下限、异常输入（只有标点念不出声、结果太长）；真跑 SAPI（语音名带引号 / 分号 / 反斜杠、四句并发、只有标点、表情符号、孤立代理项、像 SSML 的尖括号；非 Windows 或 `AGENT_SOUL_TEST_NO_SAPI=1` 跳过）；超时后进程确实被杀；密钥存储（环境变量、SecretStore 只走 stdin、无 DPAPI 拒绝落明文、真跑 DPAPI 往返） |
| `test/notify-events.test.mjs` | SSE 推送与字段、心跳、断开清理、sink 路由（含轮询算在线）、没带对令牌的 `client=native` 不算在线、冷却、开关、轮询与 seq 落盘、断线补发、语音失败 / 超时 / 常用语音被删的回退及各自的日志说法、旧版配置补上第二轮新增的两项 |
| `test/notify-routes.test.mjs` | 走真的 `createServer`：鉴权判据、读不要令牌写要、`client=native` 的令牌判定（头与 `?token=`）、校验 400 且不写盘（含第二轮新增两项的默认值与校验）、密钥只写不读、Host 白名单、404 / 405、提示音与音频、`/tts`（含 `voice` 的三种写法）、`/voices`、常用语音库、测试事件、待回答页在假 DOM 里点「是」后带令牌送达真 `/api/answer`（含令牌换过后重取、自动刷新不冲掉正在写的回答）、`injectPage()` 只认赋值、两个网页脚本的语法与页面引入 |
| `test/notify-client.test.mjs` | 网页播放器在 `node:vm` 里模拟多个同源页面（Web Locks、BroadcastChannel、localStorage、带后台节流的虚拟定时器）：只连一条事件流、领头页关掉后接手并带 `after`、补发不重复响、seq 倒退、认领顺序、都没解锁时只一个页面提示且点一下补放、断线重连与轮询兜底、localStorage 不强一致（各页面各有缓存）时两个已解锁页面同时认领也只响一次、localStorage 被禁、Web Locks 与 localStorage 一起被拒时短轮询 + 广播认领、短轮询不补放打开前的旧事件、无 Web Locks 退回短轮询 |
| `test/notify-hooks.test.mjs` | 模拟回合结束（完成、太短、停下待处理的四种原因、被人中止、超时、忙、子任务）、两类各自的最短时长与边界、联邦投递（真走 `session-router` → `runTurn`：默认做完不响、打开才响、提问与停下待处理照样响）、模拟 `ask_user` 提问（含被宪章拦下）、同一回合已提醒过不再补完成音、挂钩口自身的健壮性 |

```powershell
node --test --test-reporter=tap test/notify-*.test.mjs
$env:AGENT_SOUL_TEST_NO_SAPI='1'; node --test test/notify-tts.test.mjs   # 跳过真跑 SAPI 的用例
```
