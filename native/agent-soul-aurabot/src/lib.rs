//! AgentSoul v2.5 Wave 5 Phase 1 —— 纯 Rust AuraBot 核心库 (`agent-soul-aurabot`)。
//!
//! 模块总览：
//! - [`ws_rfc6455`]：零外部 WS crate 依赖的 RFC 6455 客户端（支持 `ws://`/`wss://`、Bearer/Query 鉴权、Masking、分片重组、自动回 Pong、指数退避重连）；
//! - [`onebot`]：OneBot v11 双通道客户端、结构化 [`onebot::OneBotSegment`]、上游 `v1.3.2+` 断线补发队列与 `qq_connect` 探诊；
//! - [`config`]：100% 兼容 `config.json` 的配置归一化与编译期安全脱敏 [`config::PublicAurabotConfig`]；
//! - [`chat`]：鱼头衔双冷却过滤、群聊策略状态机、出站防泄露清洗与乒乓链斩断、对话中枢与 Core Outbox 闸门；
//! - [`media`]：画作图库、群生图分权冷却、大图防 `ECONNRESET` 发图管线与表情包索引；
//! - [`persona`]：多节人设读写、规则渲染与社交分身只读工具安全隔离；
//! - [`storage`]：`rusqlite` 聊天流水、档案、Token 用量账本与补发队列持久化；
//! - [`http_api`]：`axum::Router` `/aurabot/api/*` 脱敏控制面路由骨架。

pub mod chat;
pub mod config;
pub mod http_api;
pub mod media;
pub mod onebot;
pub mod persona;
pub mod runtime_log;
pub mod storage;
pub mod ws_rfc6455;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
