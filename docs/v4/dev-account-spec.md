# AgentSoul v4.0 · 开发者账号系统与一键提交 · 接口规格（草案 v0.1）

status: draft（服务端需等管理员备好凭据后才动工）
owner: lead（架构） / GPT-6.3 Astra（实现 + 审计）

## 1. 范围

- 官网 `agentsoul.ink` 与 AgentSoul 客户端（Native / Web）共用一套开发者账号。
- 已获批准的共创者可在官网或客户端登录，开启「开发者模式」，把自己的产物（PR 草稿、issue、插件、主题、代码包）带声明一键提交到 dev 仓库，以 PR 形式进入管理员审核队列。
- 不做：普通用户注册、第三方社交登录（GitHub 仅作绑定，不作唯一登录方式）、付费。

## 2. 角色

| 角色 | 获得方式 | 能力 |
|---|---|---|
| applicant | 官网提交共创申请（现有 `functions/api/cocreate.js`） | 无登录 |
| developer | 管理员批准 → 激活邮件 → 自设密码 | 登录、开发者模式、提交产物、查看自己的提交 |
| maintainer | 管理员手动提升 | 审核他人提交（v4.1） |
| admin | Cloudflare Secret `ADMIN_TOKEN` 持有者 | 批准 / 吊销 / 提升 |

## 3. 存储（Cloudflare D1：`agentsoul_accounts`）

```sql
CREATE TABLE users (
  id            TEXT PRIMARY KEY,          -- uuid
  email         TEXT NOT NULL UNIQUE,
  github_handle TEXT,
  display_name  TEXT NOT NULL,
  role          TEXT NOT NULL DEFAULT 'developer',
  pw_hash       TEXT,                      -- PBKDF2-SHA256, 600k iter, per-user salt; NULL = 未激活
  status        TEXT NOT NULL DEFAULT 'invited', -- invited | active | suspended
  created_at    INTEGER NOT NULL,
  activated_at  INTEGER
);
CREATE TABLE invites (
  token_hash  TEXT PRIMARY KEY,            -- SHA-256(token)，明文 token 只出现在邮件链接里
  user_id     TEXT NOT NULL,
  expires_at  INTEGER NOT NULL,            -- 24h
  used_at     INTEGER
);
CREATE TABLE sessions (
  id            TEXT PRIMARY KEY,
  user_id       TEXT NOT NULL,
  refresh_hash  TEXT NOT NULL,
  client        TEXT NOT NULL,             -- web | native | webui
  created_at    INTEGER NOT NULL,
  expires_at    INTEGER NOT NULL,          -- 30d，可滚动
  revoked_at    INTEGER
);
CREATE TABLE device_codes (
  device_code_hash TEXT PRIMARY KEY,
  user_code        TEXT NOT NULL UNIQUE,   -- 8 位，去掉易混字符
  user_id          TEXT,                   -- 浏览器确认后填入
  expires_at       INTEGER NOT NULL,       -- 10 min
  approved_at      INTEGER
);
CREATE TABLE submissions (
  id            TEXT PRIMARY KEY,
  user_id       TEXT NOT NULL,
  kind          TEXT NOT NULL,             -- plugin | theme | code | issue | pr-draft
  project       TEXT NOT NULL,             -- 用户声明的所属项目
  title         TEXT NOT NULL,
  declaration   TEXT NOT NULL,             -- 用户声明（原创性 / 许可证 / 说明）
  manifest_json TEXT NOT NULL,             -- 文件清单 + SHA256 + 大小
  status        TEXT NOT NULL,             -- received | scanning | rejected_scan | pr_opened | merged | closed
  pr_url        TEXT,
  created_at    INTEGER NOT NULL
);
CREATE TABLE audit_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  actor TEXT, action TEXT NOT NULL, target TEXT, ip_hash TEXT, at INTEGER NOT NULL
);
```

产物包体存 R2（`agentsoul-submissions`），D1 只存元数据。

## 4. 接口（Pages Functions，`/api/auth/*`、`/api/dev/*`）

| 方法 | 路径 | 说明 |
|---|---|---|
| POST | `/api/admin/cocreate/approve` | 现有审批接口扩展：批准后建 `users(status=invited)` + 发激活邮件 |
| POST | `/api/auth/activate` | `{token, password}` → 校验 invite，写 `pw_hash`，置 active |
| POST | `/api/auth/login` | `{email, password}` → 发 access token（JWT，15 min）+ refresh（HttpOnly Cookie，Web） |
| POST | `/api/auth/refresh` | 滚动刷新 |
| POST | `/api/auth/logout` | 吊销会话 |
| POST | `/api/auth/password/reset-request` | 发重置邮件（同 invite 机制） |
| POST | `/api/auth/device/start` | 客户端申请 `{device_code, user_code, verification_uri}` |
| POST | `/api/auth/device/approve` | 已登录浏览器输入 user_code 确认 |
| POST | `/api/auth/device/poll` | 客户端轮询换取 token（RFC 8628 语义） |
| GET  | `/api/dev/me` | 当前用户信息 |
| POST | `/api/dev/submissions` | 新建提交（元数据），返回 R2 预签名上传地址 |
| POST | `/api/dev/submissions/:id/finalize` | 上传完成 → 服务端扫描 → 开 PR |
| GET  | `/api/dev/submissions` | 我的提交列表与状态 |

## 5. 提交流水线

1. 客户端打包产物（单包 ≤ 20 MB），本地先跑一次 `privacy-guard` 预检并展示结果。
2. 上传到 R2，`finalize` 时服务端复核：SHA256 一致、文件类型白名单、大小上限、密钥/本机路径/QQ 号等敏感模式扫描。
3. 扫描通过 → 以 **GitHub App** 身份在 dev 仓库：
   - 从默认分支切 `contrib/<github_handle|user_id>/<YYYYMMDD>-<project-slug>`；
   - 写入产物到 `contrib/<kind>/<project-slug>/`，附 `CONTRIBUTION.json`（提交者、时间、项目、声明、文件清单与 SHA256）；
   - Commit 作者署名为开发者（`Co-authored-by` 绑定其 GitHub 邮箱，若已绑定）；
   - 开 PR，标签 `contrib` + `kind:*`，正文附声明。
4. 状态回写 D1，客户端开发者面板可见。

客户端永远不持有仓库写权限；GitHub App 私钥只存在 Cloudflare Secret。

## 6. 客户端集成

- Native / Web 「设置 → 开发者模式」：未登录时显示设备码登录；登录后显示提交面板（选择产物 → 填项目与声明 → 预检 → 提交）与历史。
- 令牌存储：Native 用现有 DPAPI SecretStore；WebUI 走 Core 代存，不进 localStorage。
- Core 新增 `/api/dev-account/*` 代理，统一处理刷新与上传。

## 7. 安全要求

- 密码：PBKDF2-SHA256 ≥ 600k 迭代（Workers WebCrypto 原生支持），常量时间比较；登录按 IP + 账号双限流。
- 邮件里只有一次性链接，不含密码；链接 24h 失效、一次性。
- JWT 用 HS256，密钥 `JWT_SECRET` 存 Secret；access 15 min。
- 所有写接口校验 Origin，Cookie `SameSite=Strict; Secure; HttpOnly`。
- 审计日志记录登录、激活、提交、审批、吊销。

## 8. 需要管理员本人完成的准备（红线：凭据不由 AI 代办）

1. 创建 Cloudflare D1 数据库 `agentsoul_accounts` 与 R2 桶 `agentsoul-submissions`，把绑定 ID 告诉我（ID 不是密钥）。
2. 在 Email Service 里接入发件域名（例如 `noreply@agentsoul.ink`）并完成 SPF / DKIM。
3. 创建 GitHub App（仓库权限：Contents RW、Pull requests RW，仅安装到 dev 仓库），把 App ID 告诉我，私钥直接 `wrangler pages secret put GITHUB_APP_PRIVATE_KEY`。
4. `wrangler pages secret put JWT_SECRET`、`ADMIN_TOKEN`（`COCREATE_ADMIN_TOKEN` 可复用）。

## 9. 交付分步

| 步 | 内容 | 验收 |
|---|---|---|
| A | D1 schema + 激活 / 登录 / 刷新 / 重置，本地 `wrangler pages dev` 跑通 | 单测覆盖过期、重放、错误密码限流 |
| B | 设备码登录 + 客户端「开发者模式」入口 | Native 与 Web 实测登录 |
| C | 提交流水线（R2 + 扫描 + GitHub App 开 PR） | 测试仓库端到端开出 PR，敏感样本被拦 |
| D | 官网「我的提交」页 + 管理员审批扩展 | 截图 + 审计日志 |
