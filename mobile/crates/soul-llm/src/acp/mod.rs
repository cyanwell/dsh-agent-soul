//! ACP（Agent Client Protocol，agentclientprotocol.com）客户端：第 0 期骨架。
//!
//! 用途：手机端以后经 ACP 驱动电脑上的 soul（「远程灵魂」模式，见 `android-port/parity/ACP与Agents-Anywhere解析.md`
//! §6、§7、§10）。这一期只有内核骨架和测试夹具，**不导出 FFI、不接界面**：
//! - [`rpc`]：JSON-RPC 2.0 信封，按行编解码；
//! - [`types`] / [`content`]：v1 子集的手写 serde 类型（握手、会话新建 / 列表 / 载入、回合、取消、
//!   `session/update` 的消息 / 思考 / 工具 / 计划 / 用量、审批、提问），`_meta` 一律保留；
//! - [`client`]：一条连接上的对等端（请求 id、超时、`$/cancel_request`、审批和提问的答复句柄、回合取消；
//!   会话的新建 / 列表 / 载入 / 恢复 / 关闭，模式和配置项，按握手声明的能力拦掉对方不支持的方法）；
//! - [`config`]：配置项（模型、思考档位……）和模式；设值绝不发列表外的值，按会话记最新一份；
//! - [`fold`]：把流式更新归并成时间线，形状照 v2（消息按 id、工具调用按 id upsert）；
//! - [`transport`]：流式会话的传输抽象 [`transport::AcpLink`]（和 `link::DesktopLink` 并列），内存、stdio、录像、回放；
//! - [`ws`]：WebSocket 传输（RFD 的 WS 部分）：局域网 `ws://`、隧道 `wss://`（证书钉可选），鉴权头钩子，cookie，心跳；
//! - [`remote`]：远程灵魂的连接管理：握手、断线退避重连、重连后 `session/resume` 接回会话（不回放）；
//!   Streamable HTTP 以后作为 [`transport::AcpLink`] 的另一个实现接进来，这一层不用改；
//! - [`ext`]：自家扩展的命名草案（`dev.agentsoul` 前缀）。
//!
//! 为什么手写、不用官方 crate：官方 Rust SDK（`agent-client-protocol`）和 schema crate 都强制打开 serde_json 的
//! `preserve_order`。Cargo 的特性合并会让整个内核的 `serde_json::Map` 从按键排序变成按插入顺序，
//! 落盘的 JSON、黄金数据、哈希都可能跟着变。所以这里只按规范手写需要的子集。
//!
//! 对拍：`tests/acp_schema.rs` 用官方 `schema/v1/schema.json` 校验我们发出和收到的每一帧（schema 放在仓库外的
//! `_ref/`，测试默认忽略，见该文件说明）。端到端：`tools/acp-fake-agent.mjs`（只在测试里用的假 agent）。

pub mod client;
pub mod config;
pub mod content;
mod de;
pub mod ext;
pub mod fold;
pub mod remote;
pub mod rpc;
pub mod transport;
pub mod types;
pub mod ws;

pub use client::{AcpConnection, AcpError, AcpEvent, ClientOptions, ElicitationRequest, ExtRequest, PermissionRequest, SessionConfigState};
pub use config::{ConfigCategory, ConfigKind, ConfigOption, ConfigValue, SelectOptions, SessionModeState};
pub use content::{ContentBlock, ContentChunk, Plan, SessionUpdate, ToolCall, ToolCallStatus, ToolCallUpdate, ToolKind, UsageUpdate};
pub use de::Meta;
pub use fold::{Applied, Role, TimelineItem, Transcript};
pub use rpc::{Message, RequestId, RpcError};
pub use remote::{Backoff, Reattach, RemoteClient, RemoteEvent, RemoteOptions};
pub use transport::{AcpLink, AcpStream, MemoryLink, RecordedFrame, Recording, ReplayLink, StdioLink, TransportError};
pub use types::PROTOCOL_VERSION;
pub use ws::{TokenHeader, WsAuth, WsLink, WsOptions, WsPolicy, WsTarget};
