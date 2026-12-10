//! 入站访问控制与会话权限档位判定（纯函数）。
//!
//! 职责：
//! - 判定私聊/群聊消息是否允许接入（主人直通、私聊白名单、群白名单）；
//! - 判定四档权限模型 [`PermissionLevel`]：
//!   - `Full`：主人私聊全权模式（可调用本机工具与完整会话能力）；
//!   - `GroupFull`：主人在白名单群内的身份档位（免群生图冷却、允许群管命令，但仍严禁暴露本机 shell/写盘工具）；
//!   - `Social`：普通群友 / 非主人私聊白名单社交模式（仅暴露只读 ECHO 召回 + QQ 社交工具）；
//!   - `Chat`：纯聊天模式（零工具）。

use serde::{Deserialize, Serialize};

use crate::chat::hub::ChatKind;
use crate::chat::inbound::ParsedMessage;
use crate::config::AurabotConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PermissionLevel {
    Full,
    GroupFull,
    Social,
    Chat,
}

impl PermissionLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::GroupFull => "groupFull",
            Self::Social => "social",
            Self::Chat => "chat",
        }
    }

    /// 根据权限档位映射到默认 agent preset（支持从 `cfg.extra["presets"]` 覆盖）。
    pub fn preset_for(&self, cfg: &AurabotConfig) -> String {
        let presets = cfg.extra.get("presets").and_then(|v| v.as_object());
        let custom_private = presets
            .and_then(|p| p.get("private"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let custom_social = presets
            .and_then(|p| p.get("social"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());

        match self {
            Self::Full => custom_private.unwrap_or("yanqing-qq").to_string(),
            Self::GroupFull | Self::Social => {
                custom_social.unwrap_or("yanqing-qq-social").to_string()
            }
            Self::Chat => "chat".to_string(),
        }
    }

    /// 是否允许暴露本机全权工具（仅 `Full` 为 `true`，`GroupFull` 严格为 `false`）。
    pub fn allows_local_tools(&self) -> bool {
        matches!(self, Self::Full)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccessDecision {
    pub allowed: bool,
    pub reason: String,
    pub level: PermissionLevel,
    pub is_owner: bool,
}

/// 检查给定 QQ 号是否为主人。
pub fn is_owner(cfg: &AurabotConfig, user_id: &str) -> bool {
    let owner = cfg.owner_qq.trim();
    let uid = user_id.trim();
    !owner.is_empty() && !uid.is_empty() && uid == owner
}

/// 判定一条解析后的消息是否允许处理，以及赋予何种 [`PermissionLevel`]。
pub fn check_allowed(cfg: &AurabotConfig, msg: &ParsedMessage) -> AccessDecision {
    let owner = is_owner(cfg, &msg.user_id);

    match msg.kind {
        ChatKind::Private => {
            if owner {
                let level = match cfg.owner_level.trim().to_ascii_lowercase().as_str() {
                    "chat" => PermissionLevel::Chat,
                    "social" => PermissionLevel::Social,
                    _ => PermissionLevel::Full,
                };
                return AccessDecision {
                    allowed: true,
                    reason: "主人".to_string(),
                    level,
                    is_owner: true,
                };
            }
            let in_whitelist = cfg
                .allow
                .private
                .iter()
                .any(|u| u.trim() == msg.user_id.trim());
            if in_whitelist {
                AccessDecision {
                    allowed: true,
                    reason: "私聊白名单".to_string(),
                    level: PermissionLevel::Social,
                    is_owner: false,
                }
            } else {
                AccessDecision {
                    allowed: false,
                    reason: "不在私聊白名单".to_string(),
                    level: PermissionLevel::Chat,
                    is_owner: false,
                }
            }
        }
        ChatKind::Group => {
            let gid = msg.group_id.trim();
            let in_groups = !gid.is_empty()
                && (cfg.allow.groups.iter().any(|g| g.trim() == gid)
                    || cfg.allowed_groups.iter().any(|g| g.trim() == gid));
            if in_groups {
                let level = if owner {
                    match cfg.owner_level.trim().to_ascii_lowercase().as_str() {
                        "chat" => PermissionLevel::Chat,
                        "social" => PermissionLevel::Social,
                        _ => PermissionLevel::GroupFull,
                    }
                } else {
                    PermissionLevel::Social
                };
                AccessDecision {
                    allowed: true,
                    reason: if owner {
                        "群白名单（主人）".to_string()
                    } else {
                        "群白名单".to_string()
                    },
                    level,
                    is_owner: owner,
                }
            } else {
                AccessDecision {
                    allowed: false,
                    reason: "不在群白名单".to_string(),
                    level: PermissionLevel::Chat,
                    is_owner: owner,
                }
            }
        }
        ChatKind::System => AccessDecision {
            allowed: false,
            reason: "系统通道不直接入站".to_string(),
            level: PermissionLevel::Chat,
            is_owner: owner,
        },
    }
}
