//! 群聊策略、头衔过滤、入站解析、权限控制、斜杠命令、回复拆分、出站清洗与对话中枢子模块。

pub mod access;
pub mod commands;
pub mod group_policy;
pub mod hub;
pub mod inbound;
pub mod outbound_guard;
pub mod reply_parser;
pub mod title_filter;
