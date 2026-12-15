# 手机通道（src/chat/）

> 手机当Agent的声带 + 手机上的轻量聊天页。开发者 2026-10-08 定的形态，2026-11-07 从老插件搬进这个软件。

## 它是什么

一个**独立监听**的 http 服务：绑 `0.0.0.0:8898`，递出 `src/web/phone.html`，读会话、发消息。

它不是主 server 的一条路由，理由是两条（老版立的，原样保留）：

1. **宿主 Web 只绑 127.0.0.1** —— 手机根本连不上。这不是配置疏忽，GUI 本来就只该本机看。
2. **宿主 Web 要鉴权，而那个 token 属于凭据** —— 不读、不复述、不交出。所以不能"借"它的门。

于是：**主 server 保持 127.0.0.1，手机通道单独绑 0.0.0.0。两个监听，两种暴露等级。**

## ★ 它会暴露什么（必须看完这段再用）

绑 0.0.0.0 = **同一个局域网里任何设备都能打开这一页**。2026-12-02 起**必须先配对**（见下文「认证：配对」）：
没配对的设备只看得到配对页，`/api/recent`、`/api/send` 一律 401。配对之后，这台设备能做的是：

| 能做 | 不能做（刻意不做，不是"还没做"） |
|---|---|
| 读当前会话最近的消息 | 文件读写 / 上传 / 下载 |
| 发一条消息（会叫醒 agent 循环，agent 有自己的工具） | 命令执行 |
| | 语音合成与音频 |
| | 改配置 / 列会话目录 |
| | 写指定会话以外的任何会话 |

老版有的 `/api/upload`、`/api/file`、`/api/audio`、`/api/tts`、`/api/probe` **全部不搬**。
它们会回 **410 Gone**（不是 404）—— 「刻意关掉」和「没这个路由」必须能分开。

### 怎么关

三种都行，重启后生效：

```json
// config.json
{ "chat": { "enabled": false } }
```

```
set AGENT_SOUL_CHAT=off
set AGENT_SOUL_CHAT_PORT=8899      # 只换端口
```

### 认证：配对，而不是口令（2026-12-02）

不加固定口令的理由仍然成立 —— 口令要落进 config.json，转发一次配置截图就没了。所以这里用**配对**：

1. 电脑上打开 AgentSoul → **设置 → 手机配对**（`/pairing`，7310，本机 + 主 token 保护），点「生成配对码」：
   6 位数字，**10 分钟**有效、**只能用一次**，新码生成时旧码立即作废；
2. 手机打开局域网地址 → 输入配对码 → 换到一个随机 24 字节的**设备凭证**（HttpOnly + SameSite=Strict 的 Cookie）；
3. 凭证只以 sha256 存在 `<dataDir>/chat-devices.json`（先写盘、成功了才生效）—— config.json 里没有任何秘密；
4. 防猜：同一来源 IP 对同一个码最多试 5 次（之后连对的码也不认），所有来源合计猜错 30 次码作废；
   失败一律回同一句 `PAIRING_FAILED`，不透露「有没有码」「还剩几次」；
5. 电脑端可以撤销**单台**或**全部**设备（`POST /api/chat/revoke[?id=<设备 id>]`）。

独立起（`node src/chat/mobile.mjs`）时没有电脑端页面，配对码直接打印在本机控制台。

`chat.auth` 只有两个值：`"pairing"`（默认）和 `"off"`。**`"off"` 只允许绑回环地址**（127.0.0.1 / ::1），
绑 0.0.0.0 又设 `"off"` 会拒绝启动（`AUTH_OFF_ON_LAN`）。写错的值一律按 `"pairing"`。

**残余风险，要知道**：手机通道是**明文 HTTP**。在不可信的 Wi-Fi（公司 / 宿舍 / 咖啡店）上，
设备凭证可能被同网段的人嗅探后重放。只在自己信得过的局域网里用；不放心就随时撤销。
真要跨网络用，是绑回 127.0.0.1，前面放反向代理 / 隧道做 TLS（代理的域名写进 `chat.allowedHosts`）。
经代理时，所有请求的来源地址都是代理自己：「同一来源最多试 5 次」会变成所有人共用这 5 次。

**另一个残余风险**：局域网里的人可以换几个源地址、各猜 5 次，把当前配对码凑满 30 次作废 ——
猜不中，但能让你配不上。配对页会显示「上一个配对码因为猜错次数过多已作废」，重新生成即可。

另外两道：

- **CSRF 的 Origin 校验**：别的网页可以让你的浏览器往这里 POST（form 提交不需要同源，只是读不到响应）。
  `/api/send` 能叫醒 agent，是「动」不是「读」，所以 Origin 存在且不是允许的地址 → 403
  （允许的地址与下面的 Host 白名单同一套：本机地址，加上 `chat.allowedHosts` 里的名字）。
- **Host 头白名单**（`src/web/host-guard.mjs`，防 DNS 重绑定）：只认回环名字、本机网卡地址与主机名，
  其余一律 421。反向代理 / 隧道的名字写进 `chat.allowedHosts`：写名字即可（不校验端口），写成 `name:port` 则只认那个端口。

## 路由

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/` | 已配对：手机页（每次请求重新读盘 ⇒ 改页面不用重启）；未配对：配对页 |
| POST | `/api/pair` | body `{ "code": "123456", "label": "..." }` → 设备凭证（Set-Cookie）；失败一律 403 `PAIRING_FAILED` |
| GET | `/api/recent` | 要配对。`?limit=20` / `?after=<seq>` 增量 / `?before=<seq>` 往上翻 / `?session=<id>` / `?raw=1` 全类型 |
| POST | `/api/send` | 要配对。body `{ "text": "..." }` → 存 USER 帧 + 叫醒 agent 循环 |
| GET | `/api/status` | 未配对只回服务名与「需要配对」；已配对回绑定地址、入口、能做什么/不做什么、怎么关、统计 |
| GET | `/api/memory/status` | 要配对。记忆同步状态，见下文「记忆同步」 |
| GET | `/api/memory/export` | 要配对 + accept 含 pull。导出一页 |
| POST | `/api/memory/import` | 要配对 + accept 含 push。导入一页 |

脚本调用：把设备凭证放在 `X-Chat-Token` 头里（不带 Origin）。

电脑端（7310，主 token）另有管理口：`GET /api/chat/status`、`POST /api/chat/pair-code`、
`POST /api/chat/revoke[?id=<设备 id>]`，以及记忆同步的 `GET|POST /api/chat/memsync`、
`POST /api/chat/memsync/reset-epoch?instance=<手机实例 ID>`（`src/chat/admin-http.mjs`）。

## 记忆同步（2.6，agent-soul-memsync/v1）

协议定稿在手机端仓库 `mobile/MEMSYNC-PROTOCOL.md`。电脑端实现：`src/chat/memsync.mjs`（导出 / 导入 / 状态文件）、
`src/chat/memsync-http.mjs`（三条路由的业务层）、`src/util/instance-id.mjs`（本机实例 ID）。

**默认关。** 两端都允许才会执行；手机永远是发起方。

| 电脑端 accept | 含义 |
|---|---|
| `off`（默认） | 三条路由里只有 status 能用；export / import 回 403 `MEMSYNC_DISABLED` |
| `pull` | 手机可以从电脑**拉**（电脑导出） |
| `push` | 手机可以**推**给电脑（电脑导入） |
| `both` | 两个方向都允许 |

### 怎么打开

- **推荐**：用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（`/pairing`），「记忆同步」一栏勾选并选模式，点保存。桌面版「设置 → 手机配对」只管配对码，没有这个开关。
  写进 `<dataDir>/memsync-state.json` 的 `accept`，**立即生效、不用重启**。
- 或者在 `config.json` 里写初始默认值（页面上保存过一次之后，以页面的值为准）：

```json
{ "chat": { "memorySync": { "accept": "pull", "label": "书房电脑" } } }
```

★ 为什么页面不写回 config.json：config.json 的写入口在 `server.mjs`（`POST /api/config`），这一版不改它。
所以开关放在 `memsync-state.json`（和 `chat-devices.json` 同目录），config.json 只当初始默认。写错的值一律按 `off`。

### 三条路由

三条都要配对凭证（未配对 401 `PAIRING_REQUIRED`）。错误体统一 `{ ok:false, error, hint }`。

| 方法 | 路径 | 返回 |
|---|---|---|
| GET | `/api/memory/status?instance=<手机实例 ID>` | `{ok, format, instanceId, label, accept, firstRowHash, received}`；`received` = `{lastRow, rows, firstRowHash}` 或 `null`。**推送游标以这里为准** |
| GET | `/api/memory/export?after=<row>&limit=<n>` | 一页（协议第 2 节）。`limit` 1..500，默认 200；整页 ≤ 48KB |
| POST | `/api/memory/import` | 请求体是一页，≤ 64KB（超了 413）。返回 `{ok, imported, skipped:[{row,reason}], lastRow, replayed}` |

错误码：`MEMSYNC_DISABLED` 403、`MEMSYNC_INSTANCE_MISMATCH` 403、`MEMSYNC_READONLY` 403（账本只读）、
`MEMSYNC_BAD_PAGE` 400、`MEMSYNC_SELF_LOOP` 409、`MEMSYNC_ORIGIN_CHANGED` 409、`MEMSYNC_NO_INSTANCE` 503、`MEMSYNC_UNAVAILABLE` 503。

- **实例绑定**：某台配对设备第一次推来的 `origin.instanceId` 记在 `memsync-state.json` 的 `bindings` 里；
  之后同一台设备换别的实例 ID 一律 403。手机重装（实例 ID 变了）→ 在配对页撤销这台设备，重新配对。
- **纪元**：每个来源第一次见到的**非空** `firstRowHash` 记在 `origins.<id>.firstRowHash`（空账本的空串不算纪元，
  否则手机写下第一条后指纹必然变，会被误判成换了账本；记下的非空、之后变成空串仍算变了）；之后对不上回 409
  `MEMSYNC_ORIGIN_CHANGED`，什么都不写。确认是有意替换（重装 / 还原）后，在配对页「记忆同步」一栏点
  **「重置这台手机的同步纪元」**（`POST /api/chat/memsync/reset-epoch?instance=<id>`）：清掉纪元记录和这个来源的推送进度
  （`lastRow` 归 0，手机下次从头推，重复内容由 `DUP_CONTENT` 挡住），实例绑定不动。
  没有页面时的手工办法：停掉 AgentSoul，在 `memsync-state.json` 里删掉 `origins.<手机实例 ID>.firstRowHash`、把 `lastRow` 改成 0，再启动。
- **只读部署**（`AGENT_SOUL_READONLY`）：`POST /api/memory/import` 登记在写面清单里，被拒；status / export 照常。
  只读部署不生成 `instance-id.json`：已经有这个文件就照常导出，没有就 export 回 503 `MEMSYNC_NO_INSTANCE`。
- **CSRF**：和 `/api/send` 一样，import 带了别的来源的 `Origin` 就 403。

### 同步什么 / 不同步什么

- **只交换**账本《墨》里**本机写的** `fact` / `gain` / `loss` / `shelved`，且受众 ∈ `self/owner/public`、场景 ∈ `direct/system`
  （没有 visibility 记录的行按 `self/direct`）。
- **不同步**：SELF、人格、宪章、设置、密钥、配对文件、会话原文 / ECHO、`lead` / `promise` / `persona` / `container` 条目，
  首装种子那条「《墨》账本 SQLite（mo_ledger）初始化完成…」fact（本机安装记录，推到对端只是噪音；
  只认「写入者是 `SYSTEM_SEED_SESSION_ID` **且**正文是种子开头」，因为这个写入者也是没有会话时的默认写入者），
  以及**任何导入行**（防回声：A 推给 B 的行，B 永远不会再导出）。
- 导出前每行过写前脱敏（`redactBeforePersist`），再跑 `scanArkContentForCredentials`；命中的行不发，列进 `skipped`（`SECRET`）。
  `ref` 只保留 `墨:<k>`，其余前缀置空。
- 收到的行一律作为**导入行**落库：一页 = 一个导入批次（`source_path = sync:<手机实例 ID>#<手机首行指纹前 12 位>`，`importer = memsync/1`），
  带纪元是因为手机从备份还原时实例 ID 不变、首行指纹会变：`(来源, row)` 去重和 `墨:<k>` 改写都只在同一纪元内查，跨纪元的真重复交给 `DUP_CONTENT`。
  `actor_session` 为空，`legacy_line` = 手机的 row，`legacy_raw` = canonical JSON + `by` + `hash`；受众 / 场景写进 visibility 旁表。
  接收端再按白名单校验、重算 hash、再脱敏 + 扫描（脱敏会改动任何字也算 `SECRET`；正文为空记 `EMPTY`），按 `(带纪元的来源, row)` 去重（`DUP`），
  按 `type + text` 与**任意** `sync:*` 来源去重（`DUP_CONTENT`），`墨:<k>` 改写成本机门牌或置空。整页按原始字节 sha256 幂等。
- 导入行不参与 lead / promise 判定（库层触发器与 `currentLead` 都只认本机行）。
- **召回带来源**：`ledger-service` 的 `list / all / getByRowId / findByRef / traceRef` 对 `sync:*` 导入行附上
  `origin`（「来自 <手机名>」）、`originRef`（`墨@<手机名>:<row>`）、`originInstance`。手机名先取 `memsync-state.json` 记下的
  最新 `origin.label`（本进程注册了解析器时），再取导入时写进 `legacy_raw` 的 `originLabel`（MCP 子进程、Worker、另起进程读库也能标），
  都没有才用 `sync:<实例 ID 前 8 位>`。
- **实例 ID**：`<dataDir>/instance-id.json`，首次用到时生成（原子写）。**不进方舟**：方舟只打包 mo_ledger / 宪章索引 /
  图桥边 / 脱敏配置四样载荷，从不拷 dataDir 下的文件（`src/organs/soul-ark.mjs` 的 `exportSoulArk`）。

### 与协议的偏离

- 一行自己就超过 48KB（页里一行都放不下）时，列进 `skipped`，原因 `TOO_LARGE`；否则这一页永远推进不了。协议只定义了 `SECRET`。
- 页里某一行结构坏了（`row` 不是正整数、`t/type/text/hash` 不是字符串）按整页 `MEMSYNC_BAD_PAGE`，不逐行给原因。
- `received.lastRow` 取「库里该来源最大的 `legacy_line`」与「推送页声明的 `next`」中较大的那个，这样手机端尾部被过滤的行不会被反复推送。

### 残余风险

- **明文 HTTP**：8898 是局域网明文，同步内容和设备凭证都可能被同网段的人嗅探。只在信任的网络里打开；不用时关成 `off`。
- **账本只追加**：同步进来的行撤不掉（撤销配对只是停止同步，已导入的不删）。
- 手机账本被替换但实例 ID 没变、而新旧账本的首行恰好完全相同（时间、类型、正文一字不差）时，纪元区分不出来，
  新账本里行号重叠的行会被当成 `DUP` 跳过。
- `GET /api/memory/status` / `export` 在非只读部署下第一次调用会生成 `instance-id.json`（GET 带一次落盘）。

### /api/send 的返回要读清楚

```json
{ "ok": true, "stored": true, "turned": true, "turn": "started", "seq": 42, "session": "s_..." }
```

- `stored: true` —— 这条消息**真的写进会话文件了**
- `turned: true` —— 真的叫醒了 agent 循环；`turn` 可能是 `started`（跑了）或 `queued`（上一轮还在跑，排队）
- `turned: false` —— **只存了，没有人会回答**。没注入 loop 时就是这样，hint 里会写明

## 并发

同一个会话**同时只跑一个 turn**（`makeTurnQueue`）。多出来的消息排队（上限 8 条）；队列满了**拒收并明说「这条没存」**。

## 性能上的一个真决定：只读文件尾巴

`/api/recent` **不调用** `store.load()` / `store.recent()` —— 只读最后 `chat.tailBytes`（默认 512KB）：
- 从中间开始读时**知道头部被截了**（返回 `truncatedHead: true`）
- 第一行可能是半截的 —— 丢掉它，不静默假装完整

## 主进程里怎么起的

core 在启动时调用 `startMobileChat()`（`src/core-entry.mjs`，监听起来之后）。
源码里的默认值是 `chat.enabled = true`，但安装包附带的 `config.json` 可根据需要设为 `false` 并在设置页中启用。

## 单独起

```
node src/chat/mobile.mjs                 # 默认 0.0.0.0:8898
node src/chat/mobile.mjs --port 8899
AGENT_SOUL_CHAT=off node src/chat/mobile.mjs    # 不起
```

★ 主进程如果在跑、两边又写同一个会话，会出现帧序交错。**要么接进主进程，要么单独起，别两个都写同一会话。**

## 配置项

| 键 | 默认 | 说明 |
|---|---|---|
| `chat.enabled` | `true` | 开 / 关整个通道 |
| `chat.host` | `0.0.0.0` | ★ 这个默认值就是整个模块的目的 |
| `chat.auth` | `"pairing"` | `"off"` 只允许绑回环地址；环境变量 `AGENT_SOUL_CHAT_AUTH` |
| `chat.allowedHosts` | `[]` | 额外允许的 Host 名（反向代理 / 隧道；不校验端口，写 `name:port` 则只认那个端口）；本机地址不用写 |
| `chat.port` | `8898` | 老插件用的也是这个，两个同时对会 EADDRINUSE |
| `chat.session` | `null` | 留空 = 用最近说过话的那个会话 |
| `chat.recentLimit` | `40` | 一次回多少条 |
| `chat.maxTextChars` | `8000` | 单条进页面的上限（超出标 truncated） |
| `chat.maxBodyBytes` | `65536` | 请求体上限，超了 413 |
| `chat.tailBytes` | `524288` | 只读 frames.jsonl 的尾部这么多字节 |
| `chat.memorySync.accept` | `"off"` | 记忆同步：`off` / `pull` / `push` / `both`。只是初始默认；配对页保存后以 `<dataDir>/memsync-state.json` 为准 |
| `chat.memorySync.label` | `"电脑 <主机名>"` | 记忆同步页里给手机看的电脑显示名 |

`/api/memory/import` 的请求体上限固定 64KB，不受 `chat.maxBodyBytes` 影响。

## ★ Windows 上的一个真坑：两个进程能绑同一个端口号

**Windows 允许 `0.0.0.0:P` 和 `127.0.0.1:P` 同时 bind，而更具体的那个先接走本机连接。**
所以 `startMobileChat()` 在绑完之后会**打自己一刀**（`verifyMyself`；绑通配地址时走 127.0.0.1，绑具体地址时就打那个地址），
应答里没有 `service: "agent-soul mobile chat"` 就返回 `warning` 说清楚。

## 自检

```
node tools/chat-selftest.mjs
```

56 条断言（2026-12-02），真的起服务、真的发请求、真的读磁盘。
配对模块的单元测试在 `test/chat-pairing.test.mjs`，Host 白名单在 `test/host-guard.test.mjs`。
