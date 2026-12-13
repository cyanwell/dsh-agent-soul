# RFC-03：Developer Hub 与插件社区生态

- 状态：设计草案，待维护者与安全负责人评审
- 目标版本：AgentSoul v4.1
- 日期：2026-12-14
- 范围：Cloudflare Pages Functions + D1、Rust 桌面端、现有 Core 本地 API、GitHub `dev` 分支
- 本 RFC 只描述设计，不代表任何云资源、凭据或生产功能已经部署

## 摘要

本 RFC 将开发者账户、桌面调试工作台、开发者交流区和插件社区统一到一套端云协议中。Cloudflare Pages Functions 承担认证、授权、D1 元数据、限流和 GitHub 代理。D1 保存身份、会话、讨论、提交状态和审计元数据。GitHub 继续作为提交、PR 和已发布插件的权威内容源。R2 可选承担较大的待审归档包，避免把二进制塞入 D1。

桌面端复用当前本地开发者账户代理和 DPAPI SecretStore 接口，并增加独立的高级调试工作台。云端开发者身份只授予账户声明中的能力，不能取代本机 `SOUL_READONLY`、回环访问、写入清单或插件能力检查。交流区采用带游标的短轮询，避免依赖 Pages Functions 长连接。插件投稿必须经过自动扫描和人工 PR 审核，只有已合并至受信发布索引的不可变版本才能显示为“可安装”。

## 1. 当前基础与边界

### 1.1 AgentSoul 仓库现状

- `docs/v4/dev-account-spec.md` 已草拟 `users`、`invites`、`sessions`、`device_codes`、`submissions`、`audit_log` 等 D1 表，列出邀请激活、设备码登录、提交代理、R2 预签名上传和 GitHub App 开 PR 的目标流程。该文档标记为草案，不能视作已经上线的后端。
- `src/web/dev-account-http.mjs` 已有 Core 侧 `/api/dev-account/*` 路由、RFC 8628 设备码流程、设备码仅留在 Core 内存、DPAPI/Vault SecretStore 注入接口、回环访问和写接口 fail-closed 规则。默认 SecretStore 是进程内存实现，生产 DPAPI 适配仍由桌面/Core 装配。
- `settings_panel.rs` 现有设置页包含模型、主题、工作区等分类。`github_feedback_ui.rs` 已有 `gh` 安装/认证状态、Issue/PR 提交流程与隐私提示，可复用其中的 gh 状态检查和可视化组件思路。
- 指定的 `native/agent-soul-desktop/src/plugins_hub.rs` 当前不存在。现有主题中心与 Core 插件宿主是可复用的相邻能力，插件社区页需要在后续实现阶段接入现有 UI 架构。
- `src/web/theme-store-http.mjs` 与主题审核模块提供了可复用范式，包括源主机白名单、重复 JSON key 拒绝、Manifest 校验、内容哈希、资源格式检查、下载大小限制、隐私扫描、事务式安装与失败回滚。插件代码执行风险高于主题资源，不能直接复用主题的“下载后加载”信任级别。
- `src/kernel/plugin-host.mjs` 已有用户插件目录、Manifest/路径校验、能力声明、热重载、卸载、快照和回滚机制。插件安装仍需在 Core 侧经过兼容性、权限和来源审查。

### 1.2 官网现状

`D:\AI\agentsoul-website\functions\api` 当前包含 `cocreate.js`、`guestbook.js`、`stats.js`、`release.js`、`latest-release.js`、`try-chat.js`。现有申请、留言和访问统计通过 `GUESTBOOK_KV` 或相关 KV binding 保存状态。读取 `wrangler.toml` 时仅查看 binding 与非敏感配置名，没有读取或输出任何 secret 值。当前配置与函数中未发现已绑定的 D1 数据库或现有账户认证 API。

因此，本 RFC 将 D1 与开发者 API 视为新增资源和新增 Pages Functions。已有申请/留言记录迁移应单独制定脚本和回滚方案。本 RFC 不建议把旧 KV 数据静默转换为开发者身份，也不应把公开留言历史自动导入开发者交流区。

### 1.3 约束

1. 生产 API 使用 HTTPS，JSON 响应统一 `Cache-Control: no-store`、`X-Content-Type-Options: nosniff` 和严格 CORS/Origin 策略。
2. 桌面 UI 不持有 GitHub App 私钥、GitHub PAT 或 Pages 管理凭据。GitHub 写权限只存在于 Cloudflare Worker/Pages Secret 中的最小权限 App 安装凭据。
3. D1 只存结构化元数据与必要文本，不存插件二进制、压缩包或桌面诊断原始日志。
4. 桌面开发者登录不自动开启调试写能力。开发者账号、桌面本机授权、每个受控动作确认是三层独立门槛。
5. 所有对社区的发布/管理动作必须能追溯到用户、时间、对象和状态变化。客户端不可自报管理员角色。

## 2. 总体架构

```text
┌──────────────────────────────┐       HTTPS        ┌──────────────────────────────┐
│ Rust Desktop                 │ ─────────────────▶ │ Cloudflare Pages Functions   │
│ Dev Workbench / Hub / Plugins│                    │ Auth / API / Webhook / Poll  │
└────────────┬─────────────────┘                    └──────────────┬───────────────┘
             │ loopback + X-Soul-Token                               │ D1 binding
             ▼                                                       ▼
┌──────────────────────────────┐                         ┌──────────────────────────────┐
│ Local Core                   │                         │ D1: accounts, hub, catalog   │
│ SecretStore, probes, plugins │                         └──────────────────────────────┘
│ SOUL_READONLY / write-manifest│                                       │
└──────────────────────────────┘                                       │ GitHub App API
                                                                        ▼
                                                           ┌──────────────────────────────┐
                                                           │ cyanwell/dsh-agent-soul      │
                                                           │ dev PRs / merged registry    │
                                                           └──────────────────────────────┘
```

### 2.1 权威数据划分

| 数据 | 权威来源 | D1 用途 |
|---|---|---|
| 用户角色、账号状态、会话吊销 | D1 | 权威记录 |
| Hub 帖子和回复 | D1 | 权威记录，保存净化后的纯文本与结构化关联 |
| commit/PR 动态 | GitHub `dev` 与 PR API | 缓存投影、游标、Webhook 去重 |
| 插件源码、Manifest、资产 | GitHub 已合并提交或 R2 暂存对象 | D1 仅存摘要、状态、哈希、来源和审核报告 |
| 可安装版本 | 已审核发布索引中的不可变 commit/ref | D1 搜索投影，安装时由 Core 复核摘要 |
| 本机探针和诊断原始数据 | 本机 Core | 默认不上传。显式导出后由用户本地查看和选择 |

### 2.2 事件刷新策略

Pages Functions 不承诺持久 WebSocket，也不应依靠请求无限挂起。客户端使用 `GET /api/hub/changes?after=<cursor>` 和 `GET /api/marketplace/changes?after=<cursor>`，前台每 15–30 秒轮询，页面隐藏时降低到 60 秒或暂停。返回 `nextCursor`、`retryAfterMs` 和 `serverTime`。支持 `ETag`/`If-None-Match` 减少重复响应。

GitHub Webhook 负责低延迟写入。为兜底，可由 GitHub Actions 定时工作流或 Cloudflare 管理员启用的 Cron Trigger Worker 请求受签名保护的同步入口。Pages 本身是否支持项目所需的 Cron 生命周期必须在部署时核实，不能在设计中假定 Pages Function 会自行定时运行。客户端按需同步只允许拉取固定仓库、固定分支和受限时间窗，并受账号/IP 频率限制。

## 3. 身份、登录和桌面权限

### 3.1 身份与角色

- `applicant`：提交共创申请，无登录能力。
- `developer`：已批准的共创者，可登录、发帖、回复、投稿和查看开发者动态。
- `maintainer`：经管理员授予，可处理举报、归档内容、管理插件审核队列。不能修改账户安全配置。
- `admin`：仅由人工管理员在受控管理入口授予，可邀请/停用账号、授予角色和配置社区审核状态。

角色仅由服务端查库得到。JWT/访问凭证可携带短期 `sub`、`sid`、`scope_version`、`exp`，但每个写请求仍检查会话吊销和必要的角色状态。管理写操作额外使用 CSRF/Origin 保护和操作审计。

### 3.2 邮箱激活与自主设密

邮箱邀请链接只包含至少 256-bit 随机一次性 token。数据库只保存 `SHA-256(token)`、用户 ID、过期时间、消费时间和用途。激活 token 只授予短时“完成注册”资格，不作为登录会话。

如要求服务器从不收到用户密码明文，密码注册和验证采用成熟实现的 OPAQUE（RFC 9807）PAKE 流程，不能自行设计密码哈希挑战协议。客户端只发送 OPAQUE 消息，D1 保存 OPAQUE 注册记录和密钥版本。密码重置必须由单次重置链接重新走注册记录替换流程，并撤销所有会话。上线前需评审 Cloudflare Workers WebCrypto/运行环境与选定 OPAQUE 实现的兼容性、侧信道和更新策略。若无法通过评审，则将密码设定改为 WebAuthn Passkey，不得退化为把明文密码 POST 给服务端后声称“已加密”。

现有 v4 草案中的 `pw_hash PBKDF2-SHA256` 与上述“服务端不接收明文密码”要求不同。需要在实现前决策是否采用 OPAQUE 或 Passkey，并修订旧草案，避免出现两套互相矛盾的登录语义。

### 3.3 Device Code / Token 登录

桌面优先使用 RFC 8628 Device Authorization Grant。`POST /api/auth/device/start` 返回 `device_code`（仅 Core 内存保存）、短用户码、验证 URI、过期秒数与轮询间隔。UI 只显示用户码和打开验证页按钮。Core 按服务端最小间隔轮询，遵守 `slow_down`，成功后单次消费授权码并立即丢弃 `device_code`。拒绝、取消、超时和登出均销毁本地内存态。

授权成功后返回短期 access token 与轮换 refresh token。Core 用 Windows DPAPI（CurrentUser 范围，应用固定 entropy 仅用于域隔离而非密钥）保护 refresh token，再写入现有 SecretStore。访问令牌优先仅留内存。非 Windows 平台使用对应系统凭据库。不得写入普通配置文件、日志、崩溃报告或前端持久存储。每个设备的 refresh token 单独哈希存储和吊销，可在账户安全页列出设备名称、创建时间、最近使用和撤销动作。

不提供把个人 GitHub token 粘贴到桌面端的通用登录方式。若“Token 登录”指管理员发放的 AgentSoul 设备令牌，则令牌应一次显示、具有设备范围与短过期，桌面只保存 refresh credential。GitHub 身份由 GitHub App 或浏览器 OAuth 授权绑定，不和 AgentSoul 登录凭据混用。

### 3.4 桌面端安全态

建议新增 Rust 页面模块 `developer_workbench.rs`，并在 `settings_panel.rs` 增加“开发者账户与高级调试”入口。数据流由 `ApiHub` 发起到 Core loopback API，页面本身不直接读取配置文件、调用任意 shell 或拼接管理 URL。新增状态包括 `signed_out`、`device_pending`、`signed_in`、`offline_read_only`、`revoked`，各状态显示最近同步和权限来源。

权限分为三层：

1. 云账户权限：允许访问 Hub、投稿和同步。
2. 本机调试模式：用户在本机设置中主动启用，并由 Core 记录短时本地授权状态。登录本身不自动启用。
3. 单个受控动作：危险操作前显示影响范围、所需能力、数据边界和确认按钮。所有确认记录在本机审计日志。

## 4. Rust 桌面端高级调试工作台

### 4.1 能力面板

工作台分为“概况、探针、诊断包、gh 接入、开发者 Hub”子页。页面提供以下只读探针，并明确显示采样窗口、采样来源和更新时间：

- HTTP：本机 Core 请求计数、状态码分布、延迟分位数、被限流数。默认不收集 URL 查询内容、请求体、Authorization、Cookie 或模型提示词。
- IPC：队列长度、命令类型计数、失败码和延迟。参数值统一脱敏。
- EventBus：事件类型、订阅者数量、丢弃/合并数量和最近错误摘要。正文默认隐藏。
- 租约与 Presence：持有者匿名 ID、租约剩余时间、续租和冲突状态。令牌、远端 IP 与完整工作区路径不进入云端。
- 换气与 Prefix Cache：prefixLocked/hotWorking/warmPointer 水位、命中/失效计数、回收原因和预算。提示词片段不导出。
- ECHO：用户主动选择会话后展示查询计划、命中指针、来源 namespace、候选数与耗时。默认关闭内容预览，追踪动作不扩大 ECHO 的访问权限。
- 插件运行态：插件 ID、版本、已声明能力、启停态、最后错误和快照 ID。不导出插件私有配置。

### 4.2 受控操作

首次默认只读。可受控操作限于已有 Core 明确暴露并通过 `write-manifest` 声明的诊断级操作，例如触发单次健康快照、刷新受限统计缓存、重载明确选中的插件、恢复明确列出的安全快照。动作参数使用枚举和 schema 校验，不接受任意路径、任意 shell 或任意 HTTP 代理。变更运行状态的操作显示当前值、目标值、回滚路径，并要求本机确认。`SOUL_READONLY=1` 或 Core 只读状态下，界面和 API 均拒绝所有写动作。

### 4.3 脱敏全栈诊断包

导出为本地 ZIP，默认不上传。内容包括版本、OS/架构、能力开关、时间范围、计数器、经脱敏的事件摘要、Core 错误码、插件审计结果和可选的探针时间线。导出步骤为“生成临时预览 → 展示文件清单与脱敏命中 → 用户确认 → 写入用户选择路径”。默认排除数据库、会话全文、模型输入/输出、用户目录绝对路径、Git remotes 凭据、`.env`、证书、DPAPI 密文、账户 token 和任意未知二进制。

脱敏至少覆盖 Bearer/JWT、GitHub PAT、常见云 API Key、邮箱、IP、用户目录、Authorization/Cookie、私钥标记、URL 凭证和项目可配置的本机规则。扫描失败则停止导出，不能“尽力导出”。用户可在本地预览并手工移除字段。若之后选择附在 Issue 中，沿用 `github_feedback_ui.rs` 的附件大小上限、二次预览、再次扫描和提交确认。诊断包不自动附加 Issue。

## 5. `gh` CLI 两分钟接入向导

复用 GitHub 反馈 UI 当前的 `gh_installed`、`gh_authenticated`、版本和账户状态。新增向导仅运行明确白名单命令，使用 `Command::new("gh")` 参数数组，不通过 shell 字符串执行。先运行：

```text
gh --version
gh auth status --hostname github.com
git -C <workspace> remote -v
git -C <workspace> branch --show-current
gh repo view cyanwell/dsh-agent-soul --json nameWithOwner,defaultBranchRef,url
```

不读取和显示凭据文件。`gh auth status` 输出通过本地解析器清理 token 字段后，只展示认证状态、账号和 scopes 摘要。用户未登录时显示 `gh auth login --hostname github.com --web --git-protocol https` 引导，由 `gh` 自己处理浏览器授权。未经用户确认，不运行包管理器安装。未安装时按 OS 展示官方安装渠道或用户已有包管理器命令，命令须由用户确认执行。

向导检查 Fork（如无则在浏览器打开 GitHub Fork 页面，由用户创建）、`origin` 是否指向自己的 Fork、`upstream` 是否指向 `cyanwell/dsh-agent-soul`、目标 `dev` 分支是否存在、Git 协议是否为 HTTPS/SSH，并给出只读预览的修复计划。远端修复使用明确参数运行 `git remote add/set-url`，运行前显示变更且要求确认。不得自动改变全局 git 配置、签名密钥、默认分支或现有 origin。最后展示：更新 Fork、切换 `dev`、创建分支、提交、推送和 `gh pr create --base dev` 的步骤，并提供“打开 Issue 页面”和“打开 PR 页面”的浏览器入口。

成功标准是检查结果全部通过且能获取仓库与 PR 模板，不以“发出 PR”作为向导的自动副作用。真实提交和推送始终由开发者发起。

## 6. Dev Hub：动态与交流室

### 6.1 GitHub 动态同步

监视仓库 `cyanwell/dsh-agent-soul` 的 `dev` 分支 Push、Pull Request 的 opened/synchronize/reopened/closed/merged 事件。Webhook 先验证 `X-Hub-Signature-256`，再以 `(delivery_id)` 做幂等去重。只取白名单字段：commit SHA、父 SHA、作者 GitHub login、提交时间、提交标题、PR 编号/标题/状态/URL、base/head 分支和经过截断的公开描述。拒绝把 commit message 当成 HTML。列表以提交 SHA 和 PR number 唯一约束，保存 `source_updated_at` 与同步游标。

定时兜底由 GitHub Actions schedule（调用带短时 HMAC 的同步 API）或管理员配置的 Cron Worker 实现。同步 API 固定 owner/repo/ref、限制每次页数和时间范围，并使用 `If-None-Match`/ETag。Hub 首页按需检查同步年龄，过旧时可向服务端排队一次同步，但不让浏览器直接持有 GitHub token。GitHub API 限额或故障时展示缓存时间与陈旧提示。

### 6.2 D1 建议 Schema

以下是逻辑表结构示意，具体迁移时补充外键、CHECK、索引与时间单位约定。所有时间统一 Unix epoch 毫秒，所有内容经过服务端长度和格式校验。

```sql
PRAGMA foreign_keys = ON;

CREATE TABLE users (
  id TEXT PRIMARY KEY,
  email_norm TEXT NOT NULL UNIQUE,
  github_login TEXT UNIQUE,
  display_name TEXT NOT NULL,
  role TEXT NOT NULL CHECK (role IN ('developer','maintainer','admin')),
  status TEXT NOT NULL CHECK (status IN ('invited','active','suspended','revoked')),
  opaque_record BLOB,
  scope_version INTEGER NOT NULL DEFAULT 1,
  created_at INTEGER NOT NULL,
  activated_at INTEGER,
  last_login_at INTEGER
);

CREATE TABLE email_tokens (
  token_hash TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  purpose TEXT NOT NULL CHECK (purpose IN ('activate','reset')),
  expires_at INTEGER NOT NULL,
  consumed_at INTEGER,
  created_at INTEGER NOT NULL
);

CREATE TABLE sessions (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  device_id TEXT NOT NULL,
  refresh_hash TEXT NOT NULL,
  refresh_family TEXT NOT NULL,
  client TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  rotated_at INTEGER,
  revoked_at INTEGER,
  last_seen_at INTEGER
);
CREATE INDEX sessions_user_active ON sessions(user_id, revoked_at, expires_at);

CREATE TABLE device_codes (
  device_code_hash TEXT PRIMARY KEY,
  user_code_hash TEXT NOT NULL UNIQUE,
  user_id TEXT REFERENCES users(id),
  client_id TEXT NOT NULL,
  scopes_json TEXT NOT NULL,
  expires_at INTEGER NOT NULL,
  interval_sec INTEGER NOT NULL,
  approved_at INTEGER,
  denied_at INTEGER,
  consumed_at INTEGER
);

CREATE TABLE hub_posts (
  id TEXT PRIMARY KEY,
  author_id TEXT NOT NULL REFERENCES users(id),
  body_text TEXT NOT NULL,
  topic TEXT NOT NULL,
  pinned_at INTEGER,
  archived_at INTEGER,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  revision INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX hub_posts_feed ON hub_posts(archived_at, pinned_at, created_at DESC);
CREATE TABLE hub_replies (
  id TEXT PRIMARY KEY,
  post_id TEXT NOT NULL REFERENCES hub_posts(id),
  author_id TEXT NOT NULL REFERENCES users(id),
  body_text TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  archived_at INTEGER
);
CREATE INDEX hub_replies_post ON hub_replies(post_id, created_at);
CREATE TABLE hub_links (
  post_id TEXT NOT NULL REFERENCES hub_posts(id),
  kind TEXT NOT NULL CHECK (kind IN ('commit','pull_request','issue')),
  repo TEXT NOT NULL,
  number_or_sha TEXT NOT NULL,
  url TEXT NOT NULL,
  PRIMARY KEY(post_id, kind, number_or_sha)
);

CREATE TABLE github_deliveries (
  delivery_id TEXT PRIMARY KEY,
  event_type TEXT NOT NULL,
  received_at INTEGER NOT NULL,
  processed_at INTEGER,
  result TEXT NOT NULL
);
CREATE TABLE repo_events (
  id TEXT PRIMARY KEY,
  event_key TEXT NOT NULL UNIQUE,
  kind TEXT NOT NULL CHECK (kind IN ('commit','pull_request')),
  sha TEXT,
  pr_number INTEGER,
  title TEXT NOT NULL,
  author_login TEXT,
  url TEXT NOT NULL,
  base_ref TEXT,
  head_ref TEXT,
  state TEXT,
  source_updated_at INTEGER NOT NULL,
  synced_at INTEGER NOT NULL
);
CREATE INDEX repo_events_feed ON repo_events(source_updated_at DESC);

CREATE TABLE plugin_submissions (
  id TEXT PRIMARY KEY,
  author_id TEXT NOT NULL REFERENCES users(id),
  plugin_id TEXT NOT NULL,
  version TEXT NOT NULL,
  manifest_json TEXT NOT NULL,
  source_ref TEXT NOT NULL,
  archive_key TEXT,
  archive_sha256 TEXT NOT NULL,
  scan_status TEXT NOT NULL,
  review_status TEXT NOT NULL,
  pr_url TEXT,
  report_json TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  UNIQUE(plugin_id, version)
);
CREATE TABLE plugin_releases (
  plugin_id TEXT NOT NULL,
  version TEXT NOT NULL,
  git_commit TEXT NOT NULL,
  manifest_sha256 TEXT NOT NULL,
  artifact_sha256 TEXT NOT NULL,
  audit_profile TEXT NOT NULL,
  audit_report_id TEXT NOT NULL,
  published_at INTEGER NOT NULL,
  revoked_at INTEGER,
  PRIMARY KEY(plugin_id, version)
);

CREATE TABLE rate_buckets (
  bucket_key TEXT PRIMARY KEY,
  count INTEGER NOT NULL,
  reset_at INTEGER NOT NULL
);
CREATE TABLE audit_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  actor_id TEXT,
  action TEXT NOT NULL,
  target_type TEXT,
  target_id TEXT,
  ip_hash TEXT,
  details_json TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
```

D1 不提供跨区域强一致事务保证，应用须依赖唯一约束、幂等键和状态条件更新处理并发。`rate_buckets` 的简单 read-modify-write 在高并发下可能竞争。认证和发帖限流宜使用 Cloudflare Rate Limiting/WAF 或短 TTL KV 做边缘门控，D1 记录审计计数。IP 只以带服务端密钥的 HMAC 摘要进入短期限流键，并按保留期限清理。

### 6.3 Pages Functions API

统一错误响应 `{ok:false,error:{code,message,requestId}}`，成功 JSON 响应包含 `requestId`。请求体大小、Content-Type、Origin、认证 scope、用户状态、CSRF、限流和字段 schema 按路由执行。浏览器身份使用 Secure/HttpOnly/SameSite cookie 或短时 bearer；Native 使用 Core 代理的 bearer。敏感响应禁缓存。

| 方法 | 路由 | 权限与说明 |
|---|---|---|
| POST | `/api/auth/invitations/activate/start` | 管理员或审核批准流程创建邀请并发送激活邮件 |
| POST | `/api/auth/opaque/register` | 一次性激活资格校验并保存 PAKE 注册记录 |
| POST | `/api/auth/opaque/login` | PAKE 登录，成功后创建设备会话 |
| POST | `/api/auth/device/start` | 创建 RFC 8628 设备授权请求 |
| POST | `/api/auth/device/approve` | 已登录浏览器确认用户码，必须显示设备请求信息 |
| POST | `/api/auth/device/poll` | 设备轮询，慢轮询限制、单次消费 |
| POST | `/api/auth/refresh` | refresh token rotation，检测重放后撤销整条 token family |
| POST | `/api/auth/logout` | 撤销当前 session |
| GET | `/api/auth/me` | 返回最小个人资料、角色和能力版本 |
| GET | `/api/auth/sessions` | 当前用户的设备会话列表 |
| DELETE | `/api/auth/sessions/:id` | 撤销本人的指定设备 |
| GET | `/api/hub/posts?topic=&cursor=` | 游标分页读取帖子 |
| POST | `/api/hub/posts` | 发帖，topic/长度/链接白名单校验和敏感串扫描 |
| GET | `/api/hub/posts/:id` | 帖子及分页回复 |
| POST | `/api/hub/posts/:id/replies` | 回复，检查帖子未归档 |
| POST | `/api/hub/posts/:id/report` | 举报，避免客户端自行归档他人内容 |
| POST | `/api/admin/hub/posts/:id/pin` | maintainer/admin，审计置顶状态变化 |
| POST | `/api/admin/hub/posts/:id/archive` | maintainer/admin，软归档并记录理由 |
| GET | `/api/hub/changes?after=` | 增量动态变更，支持 ETag |
| GET | `/api/repo/events?cursor=&kind=` | 只读 GitHub 提交/PR 动态 |
| POST | `/api/webhooks/github` | 验证签名、delivery 去重、只接收 allowlist 事件 |
| POST | `/api/internal/repo/sync` | 定时/管理员触发，HMAC 或服务身份保护，固定仓库范围 |
| GET | `/api/marketplace/plugins?cursor=&q=&tag=` | 只返回已发布且未撤销的插件版本 |
| GET | `/api/marketplace/plugins/:id/:version` | 返回审核摘要、权限、兼容矩阵和内容哈希 |
| POST | `/api/marketplace/submissions` | 已登录开发者创建插件投稿记录 |
| POST | `/api/marketplace/submissions/:id/finalize` | 校验上传完成、SHA256、Manifest 与扫描状态 |
| GET | `/api/marketplace/submissions/:id` | 投稿人/维护者查看状态 |
| POST | `/api/admin/marketplace/:id/review` | maintainer 记录审查决定和理由 |
| GET | `/api/admin/audit?cursor=` | admin/审计员读取脱敏审计记录 |

Hub 内容渲染使用纯文本或受限 Markdown AST。服务端存原始纯文本字段，客户端使用成熟 sanitizer 输出 HTML。拒绝原始 HTML、`javascript:`、不受限 data URL、内联事件和任意图片远程引用。链接仅允许 `https://github.com/cyanwell/dsh-agent-soul/...` 或显式允许的官网路径，展示时重新生成 commit/PR/Issue 卡片，不信任用户提供的卡片 HTML。

敏感信息扫描支持 API key、Bearer token、私钥头、环境变量赋值和本机绝对路径特征。帖子匹配后返回安全错误和建议，不默认静默改写以免损坏讨论。误报可由作者编辑后重试。单用户发帖建议每分钟 5 条、每天 60 条，回复每分钟 10 条，文本长度例如 8 KiB，具体阈值通过管理配置调整。新账号和异常重复内容应使用更低阈值与举报队列。

## 7. Plugin Marketplace

### 7.1 投稿与审查状态机

```text
draft → uploaded → scanning → scan_failed | scan_passed
scan_passed → pr_opened → maintainer_review → merged → published
                                      ↘ rejected
published → revoked（安全撤回，保留审计记录）
```

投稿流：官网或桌面选择本地插件目录/压缩包 → 本地 Manifest/隐私/许可预检 → 服务端创建 submission → 上传至 R2 暂存（D1 仅保存对象 key 和哈希）→ 服务端重新计算 SHA-256 并扫描 → 通过后 GitHub App 在 `dev` 创建隔离分支和 PR → GitHub Actions 跑 CI/security jobs → 维护者审核与合并 → 发布工作流从合并 commit 生成不可变发布索引和签名审计摘要 → D1 投影 `plugin_releases`。PR 合并本身不等于自动授予生产安装许可，发布步骤应有受保护环境和审查门。

投稿者声明版权、许可证、来源、依赖和第三方资产。扫描拒绝含密钥、可疑压缩路径、符号链接逃逸、危险安装脚本、未经声明的网络访问或超出额度的包。安全扫描结果不构成代码“绝对安全”保证。

### 7.2 v4.1 插件契约对齐

对齐 Core 的 `plugin-host` 与 v4.1 插件契约/能力协商设计，至少验证：

- Manifest schema/version、插件 ID 与目录名一致、语义化版本、兼容的 Core/API 契约范围。
- `entry` 为相对路径，解析后必须留在插件根目录；拒绝绝对路径、`..`、重复 JSON key、symlink 和大小写混淆路径。
- 声明 capabilities 必须在平台允许列表内；每项能力说明用途与是否联网/持久化/读写文件。安装界面逐项展示，提权变更要求再次确认。
- Manifest 声明能力和运行时注册能力一致。未知必需能力、契约不兼容、签名不匹配、扫描结果缺失或撤回版本均 fail-closed。
- 依赖锁定且可重复构建。审核报告绑定 `plugin_id + version + git commit + manifest sha256 + artifact sha256 + contract version`。

进程内 JavaScript 插件拥有宿主进程权限，Manifest 声明本身不是沙箱。高风险社区插件应逐步迁移至 WASM/受限宿主，并通过 capability broker 提供最小文件、网络和工具能力。在安全隔离完成前，桌面首次安装社区插件应显示“在当前 Core 权限下运行”的明确风险说明，并默认保持停用，等待用户单独启用。

### 7.3 安装、更新与回滚

桌面插件中心可查看名称、作者、版本、兼容性、源仓 commit、许可证、能力清单、审计徽章、扫描时间和哈希。安装时从固定 Marketplace API 获取元数据，资产仅来自允许的 GitHub Release/R2 主机，禁止用户可控任意 URL。下载后在本机复算 SHA-256、验证审计摘要签名、再次校验 Manifest 和 Core 契约，再通过临时目录写入、原子改名完成安装。

安装、启用、热加载、禁用、卸载、更新均先创建本机插件状态快照。失败时自动回滚到前一可用版本，且不自动恢复已撤回或哈希失配版本。桌面提供“查看权限”“检查更新”“更新”“卸载”“回滚”和“报告风险”。离线时可使用本机缓存的已验证版本，但必须显示缓存版本和最后校验时间。已撤回版本下次联网后禁止新安装，并提示已安装用户禁用/升级。

### 7.4 Marketplace 审核徽章

徽章是可验证审核记录，不是安全承诺：`Manifest 合约通过`、`哈希已验证`、`自动扫描通过`、`维护者已审`、`兼容 v4.1.x`、`已撤回`。每个徽章返回 `audit_report_id`、生成时间、检查工具版本和目标 commit。客户端缓存徽章时限制有效期，安装动作在线刷新撤回状态；离线安装由用户确认过期状态。

## 8. 管理员一次性准备清单

以下事项由具有相应后台权限的人类管理员完成。本 RFC 不创建资源、不设置 secret、不安装 GitHub App、不发送邀请邮件，也不代替管理员操作 Cloudflare 或 GitHub。

### Cloudflare

1. 在正确的 Pages 项目创建 D1 数据库（例如 `agentsoul_accounts`），准备迁移环境和生产环境 binding `DB`，保存数据库 ID 供部署配置使用。
2. 选择是否创建 R2 bucket（建议 `agentsoul-submissions`）用于临时投稿包和扫描隔离对象。制定生命周期规则、最大对象大小、私有访问和删除期限。
3. 配置 Pages 环境变量/Secrets：`JWT_SIGNING_KEY` 或签名密钥集合、`OPAQUE_SERVER_SETUP`（只有选 OPAQUE 时）、`EMAIL_PROVIDER_API_KEY`、`EMAIL_FROM`（若非 secret 则为普通变量）、`GITHUB_APP_ID`、`GITHUB_APP_PRIVATE_KEY`、`GITHUB_APP_INSTALLATION_ID`、`GITHUB_WEBHOOK_SECRET`、`INTERNAL_SYNC_HMAC_KEY`、`IP_HASH_KEY`、管理员初始引导凭据。密钥通过 Cloudflare Secret UI/Wrangler secret 输入，不进入仓库、RFC、日志或桌面端。
4. 选择邮件服务商并验证发件域名 SPF、DKIM、DMARC，设置退信、速率和邀请模板。Resend 是可选服务商，不是架构硬依赖。
5. 配置自定义域名、HTTPS、CORS allowlist、Cloudflare Rate Limiting/WAF、Bot 管理策略、日志保留和告警。
6. 决定周期同步由 GitHub Actions 触发 Pages 内部 API，或单独配置 Cron Trigger Worker。若由 Worker 触发，确认其 D1 binding 和 Secret 与 Pages 环境分离管理，使用独立最小权限密钥。
7. 建立 D1 备份/恢复演练与迁移顺序。上线前在 staging 建库并运行 schema migrations，生产只执行已评审迁移。

### GitHub

1. 建立仅安装于 `cyanwell/dsh-agent-soul` 的 GitHub App。起始权限按需申请 `Contents: Read`、`Pull requests: Read and write`、`Issues: Read`、`Metadata: Read`、`Checks: Read`。Webhook 事件只订阅 Push、Pull request、必要的 Checks/Workflow 事件。
2. 如果服务器要替投稿 PR 创建分支，需要 Contents 写权限。若不批准该权限，降级为服务端生成补丁/分支说明，由投稿者通过 `gh` 推送，不能让桌面持有 App 私钥。
3. 在 GitHub App 设置中配置 Webhook URL 和随机 Webhook Secret。私钥只由管理员下载并放入 Cloudflare Secret。
4. 在仓库 `dev` 分支设置 Rulesets/Branch protection：禁止直接推送、要求 CI、要求至少维护者审查、保护 release workflow 和插件 registry。
5. 如用 GitHub Actions 计划同步，设置最小权限 `GITHUB_TOKEN` workflow permissions，必要的内部 HMAC 通过 Actions Secret 保存。`schedule` 在默认分支工作流定义中启用。
6. 配置 Dependabot/代码扫描或选定等效工具，审查许可策略和漏洞告警接收人。

### 管理员治理

- 指定账户审批人、维护者、紧急撤回负责人和安全事件联系人。
- 确认开发者数据保留期限、删除/导出请求流程、隐私声明和用户守则。
- 确认插件支持的能力 allowlist、默认危险能力拒绝策略、徽章定义和紧急撤回条件。
- 用单独的测试邮箱、测试 GitHub App 安装和 staging 域完成演练后，再开放生产邀请。

## 9. 本地 Mock 与联调验收方案

### 9.1 零云开发模式

使用 `wrangler pages dev` 绑定本地 D1 SQLite 数据库，通过本地迁移文件建表。提供纯本地 mock 邮件 outbox（把链接输出到本地开发控制台，不连接真实 SMTP）、可配置的 fake GitHub API、签名 Webhook 回放器和固定的测试用户/角色种子。测试 GitHub webhook secret 仅使用本地 `.dev.vars`，该文件 gitignore 且永不复制到生产。R2 可用本地模拟 bucket 或临时目录适配器；所有内容均为合成数据。

本机 Core 集成以现有 loopback API 和注入式 SecretStore 接口运行。开发机 DPAPI 验收只在 Windows 本机执行，用临时测试凭据并在退出时吊销/清理。单元/集成测试可注入 MemorySecretStore。GitHub CLI 可通过 fake executable 测试检测和命令参数，不需要真实 GitHub 登录。

### 9.2 功能验收矩阵

| 范围 | 验收场景 | 通过条件 |
|---|---|---|
| 登录 | 邀请过期、重复消费、错误 OPAQUE 流、用户停用 | 不创建 session，错误响应不泄露用户是否存在 |
| 设备码 | 用户拒绝、超时、`slow_down`、重复 poll、重放 | 遵守间隔，设备码一次性消费，内存态清理 |
| Token | refresh rotation、旧 token 重放、单设备吊销 | 旧 token 不再可用，必要时撤销同 family |
| DPAPI | 写入/读取/重启/登出/其他 Windows 用户解密 | 密文可恢复；登出后删除；其他用户不可解密；日志无明文 |
| 调试面板 | 未登录、readonly、云端离线、本机授权过期 | 仅允许符合当前门槛的只读项，写操作 fail-closed |
| 诊断包 | 注入 API key、邮箱、绝对路径、私钥测试样本 | 预览显示命中且导出不含测试秘密；脱敏器异常则中止 |
| gh 向导 | 未安装、未认证、错误 Fork、origin 冲突、已有 upstream | 只展示建议命令；未确认前无副作用；不打印 token |
| Hub | Markdown 注入、恶意 URL、敏感 token、越长内容、速率超限 | 存储/输出无活动 HTML，危险内容被拒绝，限流生效 |
| Webhook | 错签名、重复 delivery、乱序事件、超大载荷 | 拒绝无效签名，幂等更新，不重复动态 |
| 同步 | GitHub 429/超时/无新 commit/游标断档 | 回退缓存并显示更新时间，下一轮可恢复 |
| 插件 | 路径穿越、重复 JSON key、哈希不符、未知 capability、提权 reload | 上传/安装拒绝，记录可追踪错误，不执行插件入口 |
| 插件回滚 | 热加载异常、更新中断、版本撤回、离线缓存 | 自动恢复已验证本地快照，撤回版本不被新安装 |
| 审计 | pin/archive/review/revoke/logout | 记录 actor、target、action、时间和去标识来源 |

### 9.3 联调阶段

1. **纯本地**：本地 D1、mock 邮件、fake GitHub、签名 Webhook 回放、mock R2、MemorySecretStore。覆盖失败路径和状态机。
2. **staging Cloudflare**：管理员创建独立 D1/R2、测试域名和测试 secrets。使用专用测试 GitHub App，仓库权限只给 sandbox fork。邮件只发到 allowlist。
3. **桌面端联调**：staging 登录、设备码、refresh、登出、DPAPI、Hub 游标、探针脱敏、Marketplace 下载和本机插件回滚。抓包确认不出现密码或 refresh token 的明文 wire 字段（PAKE 流量除外，只有协议消息）。
4. **GitHub 闭环**：测试插件提交生成 PR，CI 失败/通过、维护者拒绝/合并、发布索引、撤回和桌面徽章更新都可追溯。
5. **生产前检查**：审查 Wrangler binding 名称和环境隔离，不输出 secret；核实备份恢复、速率限制、Webhook 重放保护、告警和权限撤销。生产切换需由管理员执行。

此章节定义验收方案，不表示本次已运行测试、联通云端或修改任何生产配置。

## 10. 实施拆分与验收门

### 阶段 A：账户基础

- 管理员确定 OPAQUE 或 Passkey 方案与账户审批流程。
- D1 migration、邮件邀请、session rotation、设备码、session revoke 和审计日志。
- 本地 D1/邮件模拟模式可验收，安全负责人评审认证与密钥轮换。

### 阶段 B：桌面工作台与 gh 向导

- 新 Rust 页面接入既有 Core 代理、SecretStore 与设置分类。
- 先实现只读状态、gh 检查和脱敏诊断包。调试写操作按 action allowlist 单独迭代。
- 验收 readonly、DPAPI、令牌不落普通配置、预览脱敏与 `gh` 命令无 shell 注入。

### 阶段 C：Dev Hub

- 新增 D1 Hub schema、Pages API、Markdown sanitizer、限流和动态游标。
- 接 GitHub Webhook、手动同步和计划任务兜底。
- 验收 XSS、Webhook 重放、增量游标和服务不可用时的陈旧状态。

### 阶段 D：插件投稿与 Marketplace

- 明确 v4.1 插件 Manifest 契约与 capability allowlist。
- 投稿隔离上传、自动扫描、GitHub App PR、人工审查、发布索引和撤回机制。
- 最后接入桌面端安装/启停/热加载/更新/卸载/回滚，并完成供应链安全评审。

任何阶段不得因“账号是 developer”而自动打开本机任意写权限，也不得以自动扫描通过替代人工合并审查。

## 11. 风险与未决事项

1. **密码方案**：现有 v4 草案写 PBKDF2。若坚持服务器完全不接收明文密码，应采用经过评审的 OPAQUE 实现或 Passkey，并验证 Workers 运行时兼容性。
2. **Pages 定时任务**：需在实际 Cloudflare 项目确认 Pages Functions 的生命周期能力。推荐 GitHub Actions schedule 或独立 Cron Worker 作为定时同步来源。
3. **插件进程权限**：当前 in-process 插件不可视作沙箱。Marketplace 生产开放前要决定是否限制社区插件到 WASM/受限宿主，或接受用户明确启用高权限代码的风险。
4. **GitHub 写权限**：由 App 代投稿分支减少桌面凭据，但需要 Contents 写权限。若管理员不接受，应提供由用户 `gh` 推送的备选流程。
5. **D1 限流一致性**：D1 不应单独承担高并发精确计数。边缘限流与数据库审计分层实现。
6. **现存 KV 数据**：现有申请、留言、统计有历史 KV 数据，迁移、保留和隐私告知未在本 RFC 自动决定。生产账号上线前由管理员明确处理策略。

## 12. 参考文件

- `docs/v4/dev-account-spec.md`
- `src/web/dev-account-http.mjs`
- `native/agent-soul-desktop/src/settings_panel.rs`
- `native/agent-soul-desktop/src/github_feedback_ui.rs`
- `src/kernel/plugin-host.mjs`
- `src/kernel/plugins-http.mjs`
- `src/web/theme-store-http.mjs`
- `src/web/themes.mjs`
- `src/web/theme-audit.mjs`
- `docs/HPA-plugin-architecture-v1.2.md`
- `D:\AI\agentsoul-website\functions\api\cocreate.js`
- `D:\AI\agentsoul-website\functions\api\guestbook.js`
- `D:\AI\agentsoul-website\functions\api\stats.js`
- `D:\AI\agentsoul-website\wrangler.toml`（仅检查非敏感 binding/配置名）

