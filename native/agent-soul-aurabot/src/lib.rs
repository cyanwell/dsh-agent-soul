//! AgentSoul v2.5 Wave 5 —— 纯 Rust AuraBot 核心库 (`agent-soul-aurabot`)。
//!
//! 模块总览：
//! - [`ws_rfc6455`]：零外部 WS crate 依赖的 RFC 6455 客户端（支持 `ws://`/`wss://`、Bearer/Query 鉴权、Masking、分片重组、自动回 Pong、指数退避重连）；
//! - [`onebot`]：OneBot v11 双通道客户端、结构化 [`onebot::OneBotSegment`]、上游 `v1.3.2+` 断线补发队列与 `qq_connect` 探诊；
//! - [`config`]：100% 兼容 `config.json` 的配置预规范化、归一化与编译期安全脱敏 [`config::PublicAurabotConfig`]；
//! - [`chat`]：入站解析 (`inbound`)、权限判定 (`access`)、斜杠命令 (`commands`)、鱼头衔双冷却过滤 (`title_filter`)、
//!   群聊策略状态机与部分覆盖 (`group_policy`)、模型回复拆分 (`reply_parser`)、出站防泄露与乒乓链斩断 (`outbound_guard`)、对话中枢 (`hub`)；
//! - [`voice`]：口语文本净化、BreezeBlue 三语自动音色与本地 HTTP TTS 回退、SenseVoice HTTP ASR；
//! - [`snowluma`]：纯 Rust SnowLuma 目录检测、WebUI 探活、后台无窗启停与 QQ 进程安全注入；
//! - [`companion`]：磁盘兼容 `StickerLibrary` / `UnifiedEmotionStore` / `DiaryStore` / `MemoryFileStore` 与多 provider 生图客户端；
//! - [`media`]：画作图库、群生图分权冷却、大图防 `ECONNRESET` 发图管线与表情包索引；
//! - [`persona`]：多节人设读写、规则渲染与社交分身只读工具安全隔离；
//! - [`presence_bridge`]：灵犀（Presence）编译期零密钥公开配置 DTO、单租约守卫与 Core Outbox 命令封装；
//! - [`storage`]：`rusqlite` 聊天流水、档案、分时间窗 Token 用量账本与补发队列持久化；
//! - [`http_api`]：`axum::Router` `/aurabot/api/*` 脱敏控制面与全功能管理路由。

pub mod chat;
pub mod companion;
pub mod config;
pub mod http_api;
pub mod media;
pub mod onebot;
pub mod persona;
pub mod presence_bridge;
pub mod runtime_log;
pub mod snowluma;
pub mod storage;
pub mod voice;
pub mod ws_rfc6455;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
