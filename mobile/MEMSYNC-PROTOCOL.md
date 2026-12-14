# 记忆同步协议 `agent-soul-memsync/v1`（手机端 ⇄ 电脑端）

**定稿**：2026-12-10。设计依据见 `_audit/mobile-core/research-memory-sync.md`，已由主会话确认。

两边都按本文实现：电脑端在 v4main PR 分支 `feat/v26-memory-sync` 上，手机端在 `feat/mobile-core` 上。手机端的 FFI 契约见 `mobile/UI-CONTRACT.md` §1.15。

## 0. 原则

- **两边各是一个灵魂。**
  - 只交换账本《墨》里**本机写的** `fact` / `gain` / `loss` / `shelved` 四类条目。
  - 不同步的有：SELF、人格、宪章、设置、密钥、配对文件、ECHO / 会话原文、`lead` / `promise` / `persona` / `container` 类条目，以及**任何导入行**（防回声）。
- **受众白名单**：只交换 `audience ∈ {self, owner, public}` **且** `scene ∈ {direct, system}` 的行。
  - 电脑端没有 visibility 记录的行，按 `self` / `direct` 处理。
- **不冒充本地写的**：收到的行一律作为**导入行**落库，用的是导入批次结构，`actor_session` 为空。导入行不参与 lead / promise 判定。
- **默认关闭。**
  - 手机端模式：`off` / `pull` / `push` / `both`。
  - 电脑端 `memorySync.accept`：`off` / `pull` / `push` / `both`，默认 `off`。用户用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（`/pairing`，即 `src/web/pairing.html`），在「记忆同步」里打开；也可以写在 `config.json` 里。原生桌面版的设置里没有这个开关（12-10 补）。
  - 两端都允许才会执行。`pull` 指手机从电脑拉，也就是电脑导出；`push` 指手机推给电脑，也就是电脑导入。
- **手机永远是发起方。**
- **鉴权**：复用手机通道的配对设备凭证（`X-Chat-Token`），和 `/api/recent`、`/api/send` 是同一套。

## 1. 实例 ID

- 两边各有一个稳定的 `instanceId`：32 位小写十六进制（随机 128 位），第一次用到时生成，之后不再改。
  - 手机端存在 `<数据根>/config/instance.json`。
  - 电脑端存在 `<dataDir>/instance-id.json`。
  - 文件内容：`{"instanceId": "…", "createdAt": "<ISO>"}`。
- **不进方舟，不进导出包。** 否则还原到另一台机器上，就会冒充原来的实例。
- **首行指纹 `firstRowHash`**：`sha256(row1.t + "\n" + row1.type + "\n" + row1.text)` 的十六进制。
  - `row1` 是本机账本 row 最小的那一行，不管它是不是本机写的。
  - 账本是空的就是空串。
  - 用途：对端的账本被替换时（重装、还原），能看出来。
- **纪元指纹**（12-10 补）：`firstRowHash` 的前 12 位十六进制，写进导入批次的 `source_path`（第 4 节第 6 条）。
  - 起因：对端从备份还原账本时，实例 ID 不进方舟，所以不变，但首行指纹会变。如果去重只看 `(实例 ID, 行号)`，重新对齐后，行号相同、内容不同的行会被当成「已同步」，永远进不来。
  - 对端账本一换，指纹自然跟着变，不需要另外维护计数器。

## 2. 一页的格式

```json
{
  "format": "agent-soul-memsync/v1",
  "origin": { "instanceId": "0123…", "kind": "desktop", "label": "我的电脑", "firstRowHash": "ab12…" },
  "after": 120,
  "next": 168,
  "hasMore": true,
  "rows": [
    { "row": 121, "t": "2026-12-10T10:00:00+08:00", "type": "fact", "text": "……",
      "ref": null, "feel": null, "by": "1a2b3c4d",
      "audience": "self", "scene": "direct", "hash": "<64 位十六进制>" }
  ],
  "skipped": [ { "row": 130, "reason": "SECRET" } ],
  "filtered": 17
}
```

- `rows` 按 `row` 升序。
  - `row` 是发送方的 `row_id`，也就是原始门牌 `墨:<row>`。
  - `t` 原样转发。
  - `ref` 是发送方处理过的引用，见第 3 节。
  - `by` 是发送方的写入者短 id，可以为空。
- `hash` = `sha256(canonical)`。
  - `canonical` 是键按字母序排、不带空格的 JSON，只含 `{audience, feel, ref, scene, t, text, type}`。
  - `feel` 和 `ref` 为空时写 `null`。
- `skipped`：**只**列出因密钥命中（`SECRET`）或单行过大（`TOO_LARGE`）而没有发出的行，让接收方和用户知道少了哪几行。
  - `TOO_LARGE`（12-10 补）：这一页还一行都没放、这一行自己序列化后就超过 48 KB 时列进来并跳过，否则分页永远卡在这一行。
  - 按类型、受众、导入行过滤掉的只计入 `filtered` 计数，不逐条列出。
- `next` = 这一页**扫描到的最后一行**的 row，被过滤掉的行也算。没扫到任何行时，`next` 等于 `after`。
- `hasMore`：发送方账本里还有 row 大于 `next` 的行。
- 分页上限：
  - 一页最多扫描 `limit` 行，`limit` 取 1..=500，默认 200；
  - 序列化后的整页不超过 **48 KB**（电脑端手机通道的请求体上限是 64 KB）。快超时就提前结束这一页，`next` 取已放进 `rows` 的最后一行之前扫描到的位置。

## 3. 导出端（发送方）怎么处理每一行

1. 跳过导入行：电脑端是 `import_batch_id IS NOT NULL`，手机端是 `!is_local()`。
2. 类型不在 `fact` / `gain` / `loss` / `shelved` 里的，跳过。
   - 首装种子（「账本初始化完成…」那条 fact）也跳过，计入 `filtered`（12-10 补）。它是本机的安装记录，推到对端只是噪音。
     - 手机端：`actor_session == SYSTEM_SEED_SESSION_ID`。手机端只有首装种子用这个写入者。
     - 电脑端：写入者是 `SYSTEM_SEED_SESSION_ID`，**且**正文以 `《墨》账本 SQLite（mo_ledger）初始化完成` 开头。电脑端不能只看写入者：这个 ID 同时是 `defaultSessionId`，MCP 工具和 hmm 调度器没有会话时也用它写正常记忆。
     - 首行指纹照样按种子行算：种子不出站，但对端账本换没换照样看得出来。
3. 受众或场景不在白名单里的，跳过。
4. 写前脱敏：`text` 和 `feel` 过一遍 `redactBeforePersist` / `redact_before_persist`。
5. 密钥扫描：电脑端用 `scanArkContentForCredentials`；手机端用 `export.rs` 的规则，并比对密钥柜里的明文。命中的行进 `skipped`（`SECRET`），不发出。
6. `ref` 处理：
   - `墨:<k>` 原样保留，由接收方改写；
   - 其他前缀（`file:`、`log:`、`v4log:`、`session:` 等）一律改成 `null`。
7. 计算 `hash`。

## 4. 接收方（导入端）怎么处理一页

1. 校验：
   - `format` 必须等于 `agent-soul-memsync/v1`，否则报 `MEMSYNC_BAD_PAGE`；
   - `origin.instanceId` 必须是 32 位十六进制；
   - `origin.firstRowHash` 必须是空串或 64 位小写十六进制；`rows` 非空时不能是空串（有行就一定有首行）。不符合报 `MEMSYNC_BAD_PAGE`；
   - `origin.instanceId` 不能等于自己的实例 ID，否则报 `MEMSYNC_SELF_LOOP`。
2. 纪元：接收方为每个来源记下第一次见到的**非空** `firstRowHash`。之后对不上，报 `MEMSYNC_ORIGIN_CHANGED`，不写入任何东西，等用户确认。
   - 空串不算纪元（12-10 补）：对端账本为空时指纹是空串，等它写下第一条，指纹必然会变，这不是换了账本。记下的值为空或缺失时，见到非空就补记，不报错。
   - 反过来，记下的值非空、这次是空串，仍然算变了（对端账本被清空）。
3. 整页幂等：批次的 `source_sha256` = `sha256(这一页的原始请求体字节)`，库里已经有这一批就直接返回 `ok`，`imported = 0`，`replayed = true`。
4. 逐行处理，被跳过的行 `reason` 用：
   - `TYPE`、`AUDIENCE`：接收方再按白名单校验一遍，不信任对端；
   - `HASH_MISMATCH`：重算 `hash` 对不上；
   - `EMPTY`（12-10 补）：`text` 去掉空白后是空的；
   - `SECRET`：接收方再做一遍写前脱敏和密钥扫描，脱敏改动了任何一个字也算（原文要写进 `legacy_raw`，不能落盘）；
   - `DUP`：`(带纪元的 source_path, row)` 已经导入过；
   - `DUP_CONTENT`：本机已经有一条**任意同步来源**（`sync:*`，不分实例、不分纪元）导入的行，`type` 和 `text` 都与这一行完全相同。要跨来源、跨纪元比较，是因为对端重装后实例 ID 会变、从备份还原后纪元会变；用户确认重新对齐（手机端 `memorySyncResetPeer`、电脑端「重置纪元」）之后会从头再走一遍，这时就靠这一条防止重复。
5. `ref` 改写：`墨:<k>` 如果对应 `(带纪元的 source_path, k)` 已经导入本机，就改写成本机的 `墨:<本机 row>`，否则改成 `null`。只在同一纪元内查，不会指到旧纪元的行上。原值保留在 `legacy_raw` 里。
6. 落库：一页对应一个导入批次。
   - `source_path = "sync:<origin.instanceId>#<origin.firstRowHash 前 12 位>"`（12-10 改，带纪元）；
   - 解析 `source_path` 取实例 ID 时，取 `#` 之前的部分；
   - `importer = "memsync/1"`；
   - 每行 `legacy_line = row`，`legacy_raw = canonical JSON`（再加上 `by` 和 `hash`）；
     - 电脑端另加 `originLabel`（12-10 补）。没注册状态文件解析器的进程（MCP 子进程、Worker、另起进程读库）召回时，也能据此标出「来自 <手机名>」；
   - audience / scene 原样保存：电脑端写进 visibility 旁表，手机端写在行里。
   - 一页一个事务。
   - 页里某一行结构不对（`row` 不是正整数，`t` / `type` / `text` / `hash` 不是字符串）时，整页报 `MEMSYNC_BAD_PAGE`，不逐行给原因：这是发送方实现的问题，不是内容问题。
7. 返回：`{ "ok": true, "imported": n, "skipped": [{row, reason}], "lastRow": <这一页最大的 row>, "replayed": false }`。
   - 电脑端 `received.lastRow` 取「已导入的最大 row」和「推送页声明的 `next`」中较大的那个，这样发送方尾部被过滤的行不会被反复推送。
   - 游标按纪元：`received` 只算当前记下的纪元。电脑端「重置纪元」（`POST /api/chat/memsync/reset-epoch?instance=<id>`）同时把这个来源的进度清零，`received` 变成 `{lastRow: 0, rows: 0, firstRowHash: null}`，手机下次从 0 推。
8. 接收方记下来源的显示名 `origin.label` 和最后见到的时间，用来在界面和召回里显示「来自 <label>」。

## 5. 电脑端新增路由（手机通道 `src/chat/mobile.mjs`，8898）

三条路由都要求配对凭证，没配对返回 401 `PAIRING_REQUIRED`。错误体统一为 `{ok:false, error, hint}`。

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/memory/status?instance=<手机实例 ID>` | 返回 `{ok, format, instanceId, label, accept, firstRowHash, received}`。`received` 是电脑端已经从这个手机实例收到的进度 `{lastRow, rows, firstRowHash}`，没收到过就是 `null`。**推送的游标以这里为准**，手机本地丢了也能续上 |
| GET | `/api/memory/export?after=<row>&limit=<n>` | 返回一页（第 2 节）。`accept` 不含 pull 时返回 403 `MEMSYNC_DISABLED` |
| POST | `/api/memory/import` | 请求体是一页。`accept` 不含 push 时返回 403 `MEMSYNC_DISABLED`；超过 64 KB 返回 413 `BODY_TOO_LARGE`；其余错误见第 4 节，`MEMSYNC_SELF_LOOP` / `MEMSYNC_ORIGIN_CHANGED` 返回 409，`MEMSYNC_BAD_PAGE` 返回 400 |

电脑端实现时补充的错误码（12-10），手机端原样透传：

| 错误码 | 状态 | 含义 | 手机端怎么处理 |
|---|---|---|---|
| `MEMSYNC_READONLY` | 403 | 电脑端账本只读（只读部署或 `ledger.readonly`），不收推送 | 停止推送，提示用户 |
| `MEMSYNC_NO_INSTANCE` | 503 | 电脑端生成不了实例 ID（只读部署且没有 `instance-id.json`） | 停止，提示用户 |
| `MEMSYNC_UNAVAILABLE` | 503 | 电脑端账本服务没接进手机通道 | 停止，提示用户 |
| `MEMSYNC_BUSY` | 503 | 账本正被别的写入占着 | 可以稍后重试 |

- **实例绑定**：第一次收到某台配对设备推来的页时，把 `origin.instanceId` 和这台设备的 id 绑在一起，存在 `chat-devices.json` 同目录下的 `memsync-state.json` 里。之后同一台设备换了别的实例 ID，就拒绝：403 `MEMSYNC_INSTANCE_MISMATCH`。
- **只读部署**（`AGENT_SOUL_READONLY`）：import 被写面清单拒绝，status 和 export 照常可用。
- **CSRF**：和 `/api/send` 一样，带了别的来源的 `Origin` 就返回 403。
- **路由表**：`/api/status` 的 `routes` 里也要列出这三条。

## 6. 手机端的游标与流程

- **拉**：游标存在本机 `config/memsync.json`，键是电脑的 `instanceId`，值是 `{pullAfter, firstRowHash, label}`。
  - 每拉一页，先落库，再推进游标。
  - 电脑的 `instanceId` 或 `firstRowHash` 变了，就停下来报 `MEMSYNC_ORIGIN_CHANGED`。`firstRowHash` 的比较规则同第 4 节第 2 条：空串不算纪元。
  - 游标按纪元：`pullAfter` 只属于当前记下的纪元。`memorySyncResetPeer()` 把它连同纪元一起清掉，从 0 重新扫，重复的行由 `DUP_CONTENT` 挡住。用户在界面上确认后，调 `memorySyncResetPeer()`：清掉记下的电脑实例 ID、首行指纹和拉取游标，下次从头拉，重复的行由 `DUP_CONTENT` 跳过。
  - 推送时电脑端报 `MEMSYNC_ORIGIN_CHANGED`，说明电脑认为这台手机的账本换了：手机端没法替电脑确认，界面提示用户用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（`/pairing`），在「记忆同步」里点「重置这台手机的同步纪元」。
    - 手机端对界面改报 `MEMSYNC_DESKTOP_EPOCH`（12-10 补），和拉取时自己发现的 `MEMSYNC_ORIGIN_CHANGED` 区分开：两者的处理方式相反，前者在电脑上重置纪元，后者在手机上 `memorySyncResetPeer()`。实际上很少发生：手机重装后实例 ID 会变，配对也要重做，电脑会把它当成一个新来源。
- **推**：先调 `/api/memory/status?instance=<本机>`，拿到 `received.lastRow` 作为 `after`。然后按 `export_sync_page(after)` 逐页 POST，直到 `hasMore = false`。
- **预览（dry-run）**：
  - 拉：只取第一页，不落库，返回条数、样例和跳过原因；
  - 推：只生成第一页，不发送。
- **召回时的来源标签**：
  - 导入行进 ECHO 检索时，`soul_echo_search` 的结果要带 `origin`，内容是「来自 <对端 label>」，还要带原始门牌 `墨@<对端 label>:<row>`；
  - 账本页 `LedgerEntryView.origin` 同样标出来；
  - 电脑端召回导入行时也要带上来源：`origin`（「来自 <label>」）、`originRef`（`墨@<label>:<row>`）、`originInstance`（对端实例 ID）。
