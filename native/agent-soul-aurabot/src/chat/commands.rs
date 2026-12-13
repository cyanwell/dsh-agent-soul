//! QQ 斜杠命令解析与执行器（支持 `/` 与全角 `／`、中文别名、主人离线直通）。
//!
//! 支持核心命令：
//! - `/help`（帮助 / 命令 / h）
//! - `/status`（状态）
//! - `/reset` / `/new`（重开 / 新对话）
//! - `/persona`（人设 / 人格 / 切换人设）
//! - `/mood`（心情）
//! - `/mute` / `/silent`（闭嘴 / 安静 / 静音 / shutup）
//! - `/unmute` / `/active`（说话 / 醒醒 / 解除静音）
//! - `/draw`（画 / 画图 / 生图）
//! - `/gif`（动图 / 画动图）
//! - `/ping`（在吗 / 测活）
//! - 以及管理兼容命令：`/on`（开机）、`/off`（关机）、`/quiet`（少说）、`/chatty`（多说）、`/normal`（正常）、`/remember`（记住）。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::chat::access::is_owner;
use crate::chat::group_policy::GroupPolicyOverride;
use crate::chat::hub::ChatKind;
use crate::chat::inbound::ParsedMessage;
use crate::config::AurabotConfig;
use crate::onebot::now_millis;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandKind {
    Help,
    Status,
    Reset,
    Persona,
    Mood,
    Mute,
    Unmute,
    Draw,
    Gif,
    Ping,
    On,
    Off,
    Quiet,
    Chatty,
    Normal,
    Remember,
}

impl CommandKind {
    pub fn canonical_name(&self) -> &'static str {
        match self {
            Self::Help => "help",
            Self::Status => "status",
            Self::Reset => "reset",
            Self::Persona => "persona",
            Self::Mood => "mood",
            Self::Mute => "mute",
            Self::Unmute => "unmute",
            Self::Draw => "draw",
            Self::Gif => "gif",
            Self::Ping => "ping",
            Self::On => "on",
            Self::Off => "off",
            Self::Quiet => "quiet",
            Self::Chatty => "chatty",
            Self::Normal => "normal",
            Self::Remember => "remember",
        }
    }

    pub fn is_owner_only(&self) -> bool {
        !matches!(self, Self::Help | Self::Ping | Self::Mood)
    }

    /// 判定该命令是否会产生宿主持久化状态/配置/记忆副作用（P0-03 社交隔离防提权红线）：
    /// 凡修改全局配置、切换人格、写入 `memories.json` 或写入 `mutes.json` 的命令，
    /// 仅允许已验证的 **主人私聊 (`CommandIdentityDomain::OwnerPrivate`)** 执行，群聊一律禁止。
    pub fn mutates_host_state(&self, arg: &str) -> bool {
        match self {
            Self::On
            | Self::Off
            | Self::Quiet
            | Self::Chatty
            | Self::Normal
            | Self::Remember
            | Self::Mute
            | Self::Unmute => true,
            Self::Persona => !arg.trim().is_empty(),
            Self::Help
            | Self::Status
            | Self::Reset
            | Self::Mood
            | Self::Draw
            | Self::Gif
            | Self::Ping => false,
        }
    }
}

/// 由协议可信字段（`msg.kind` + `is_owner`）派生的不可覆盖斜杠命令身份域。
/// 群聊（哪怕发送者是主人本人）一律归入 `SocialIsolated`，严禁越权改配置或写本地记忆。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandIdentityDomain {
    OwnerPrivate,
    SocialIsolated,
}

pub fn derive_command_identity_domain(
    cfg: &AurabotConfig,
    msg: &ParsedMessage,
) -> CommandIdentityDomain {
    if msg.kind == ChatKind::Private && is_owner(cfg, &msg.user_id) {
        CommandIdentityDomain::OwnerPrivate
    } else {
        CommandIdentityDomain::SocialIsolated
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedCommand {
    pub kind: CommandKind,
    pub raw_name: String,
    pub arg: String,
}

const EXACT_ALIASES: &[(&str, CommandKind)] = &[
    ("help", CommandKind::Help),
    ("h", CommandKind::Help),
    ("帮助", CommandKind::Help),
    ("命令", CommandKind::Help),
    ("status", CommandKind::Status),
    ("状态", CommandKind::Status),
    ("reset", CommandKind::Reset),
    ("new", CommandKind::Reset),
    ("重开", CommandKind::Reset),
    ("新对话", CommandKind::Reset),
    ("persona", CommandKind::Persona),
    ("人设", CommandKind::Persona),
    ("人格", CommandKind::Persona),
    ("切换人设", CommandKind::Persona),
    ("mood", CommandKind::Mood),
    ("心情", CommandKind::Mood),
    ("mute", CommandKind::Mute),
    ("silent", CommandKind::Mute),
    ("shutup", CommandKind::Mute),
    ("闭嘴", CommandKind::Mute),
    ("安静", CommandKind::Mute),
    ("静音", CommandKind::Mute),
    ("unmute", CommandKind::Unmute),
    ("active", CommandKind::Unmute),
    ("说话", CommandKind::Unmute),
    ("醒醒", CommandKind::Unmute),
    ("解除静音", CommandKind::Unmute),
    ("draw", CommandKind::Draw),
    ("画图", CommandKind::Draw),
    ("生图", CommandKind::Draw),
    ("画", CommandKind::Draw),
    ("gif", CommandKind::Gif),
    ("画动图", CommandKind::Gif),
    ("动图", CommandKind::Gif),
    ("ping", CommandKind::Ping),
    ("在吗", CommandKind::Ping),
    ("测活", CommandKind::Ping),
    ("on", CommandKind::On),
    ("开机", CommandKind::On),
    ("off", CommandKind::Off),
    ("关机", CommandKind::Off),
    ("quiet", CommandKind::Quiet),
    ("少说", CommandKind::Quiet),
    ("话少", CommandKind::Quiet),
    ("chatty", CommandKind::Chatty),
    ("多说", CommandKind::Chatty),
    ("话多", CommandKind::Chatty),
    ("normal", CommandKind::Normal),
    ("正常", CommandKind::Normal),
    ("remember", CommandKind::Remember),
    ("记一下", CommandKind::Remember),
    ("记住", CommandKind::Remember),
];

/// 解析一条消息文本中的斜杠命令（支持 `/` 和全角 `／`、中英文别名、中文无空格紧跟参数）。
pub fn parse_command(text: &str) -> Option<ParsedCommand> {
    let trimmed = text.trim();
    let rest = trimmed
        .strip_prefix('/')
        .or_else(|| trimmed.strip_prefix('／'))?
        .trim_start();
    if rest.is_empty() {
        return None;
    }

    // 切分命令词与后续参数（空白或换行分隔）
    let mut split_idx = rest.len();
    for (i, ch) in rest.char_indices() {
        if ch.is_whitespace() {
            split_idx = i;
            break;
        }
    }
    let word = &rest[..split_idx];
    let tail_arg = rest[split_idx..].trim();
    let word_lower = word.to_ascii_lowercase();

    // 1. 精确匹配中英文名与别名
    if let Some(&(_, kind)) = EXACT_ALIASES.iter().find(|&&(k, _)| k == word_lower) {
        return Some(ParsedCommand {
            kind,
            raw_name: word.to_string(),
            arg: tail_arg.to_string(),
        });
    }

    // 2. 中文命令前缀紧跟参数（如「/记住我不吃香菜」「/画一只蓝色蝴蝶」「/静音30」）
    let mut best: Option<(&str, CommandKind)> = None;
    for &(alias, kind) in EXACT_ALIASES {
        let is_cjk = alias
            .chars()
            .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
        if is_cjk && word.starts_with(alias) {
            if best.map(|(b, _)| alias.len() > b.len()).unwrap_or(true) {
                best = Some((alias, kind));
            }
        }
    }
    if let Some((alias, kind)) = best {
        let inline_arg = word[alias.len()..].trim();
        let combined = match (inline_arg.is_empty(), tail_arg.is_empty()) {
            (true, true) => String::new(),
            (false, true) => inline_arg.to_string(),
            (true, false) => tail_arg.to_string(),
            (false, false) => format!("{inline_arg} {tail_arg}"),
        };
        return Some(ParsedCommand {
            kind,
            raw_name: alias.to_string(),
            arg: combined,
        });
    }

    None
}

/// 生成帮助文本。
pub fn help_text() -> String {
    [
        "主人命令（支持 `/` 或 `／` 以及中文别名）：",
        "/help（/帮助）  查看命令列表",
        "/status（/状态）  查看运行状态与当前静音/群策略",
        "/ping（/在吗）  快速测活",
        "/reset /new（/重开）  重置当前聊天会话",
        "/persona（/人设 [id]）  查看或切换当前人设",
        "/mood（/心情）  查看当前心情状态",
        "/mute [分钟]（/静音 /闭嘴）  当前聊天静音（不填则一直到 /unmute）",
        "/unmute（/说话 /解除静音）  解除静音",
        "/draw <提示词>（/画图）  生成图片",
        "/gif <提示词>（/动图）  生成 GIF 动图",
        "/quiet /chatty /normal（/少说 /多说 /正常）  调整当前群插话频率",
        "/on /off（/开机 /关机）  开关机器人总开关（关机时仍接受主人命令）",
        "/remember <内容>（/记住）  记住一条关于主人的信息",
    ]
    .join("\n")
}

/// 每个聊天的静音状态表（兼容旧 `mutes.json` 格式：`{ "<chatId>": 0 | expire_ms }`）。
pub struct MuteStore {
    file: Option<PathBuf>,
    map: Mutex<HashMap<String, u64>>,
}

impl MuteStore {
    pub fn in_memory() -> Self {
        Self {
            file: None,
            map: Mutex::new(HashMap::new()),
        }
    }

    pub fn open(path: impl Into<PathBuf>) -> Self {
        let p = path.into();
        let loaded = fs::read_to_string(&p)
            .ok()
            .and_then(|s| {
                serde_json::from_str::<HashMap<String, u64>>(s.trim_start_matches('\u{FEFF}')).ok()
            })
            .unwrap_or_default();
        Self {
            file: Some(p),
            map: Mutex::new(loaded),
        }
    }

    fn persist_locked(&self, map: &HashMap<String, u64>) {
        let Some(ref path) = self.file else { return };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(body) = serde_json::to_string_pretty(map) {
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, body).is_ok() {
                let _ = fs::rename(&tmp, path);
            }
        }
    }

    pub fn is_muted(&self, chat_id: &str, now_ms: u64) -> bool {
        let mut guard = self.map.lock();
        let Some(&until) = guard.get(chat_id) else {
            return false;
        };
        if until == 0 || until > now_ms {
            return true;
        }
        guard.remove(chat_id);
        self.persist_locked(&guard);
        false
    }

    pub fn set_mute(&self, chat_id: &str, minutes: u64, now_ms: u64) {
        let mut guard = self.map.lock();
        let val = if minutes > 0 {
            now_ms.saturating_add(minutes.min(7 * 24 * 60) * 60_000)
        } else {
            0
        };
        guard.insert(chat_id.to_string(), val);
        self.persist_locked(&guard);
    }

    pub fn clear_mute(&self, chat_id: &str) {
        let mut guard = self.map.lock();
        if guard.remove(chat_id).is_some() {
            self.persist_locked(&guard);
        }
    }

    pub fn until(&self, chat_id: &str) -> Option<u64> {
        self.map.lock().get(chat_id).copied()
    }

    pub fn path(&self) -> Option<&Path> {
        self.file.as_deref()
    }
}

/// 命令执行产生的副作用指令，供宿主（Wave 2 `aurabot_host.rs`）落地执行。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CommandAction {
    None,
    ResetSession {
        chat_id: String,
    },
    SwitchPersona {
        persona_id: String,
    },
    DrawImage {
        prompt: String,
        as_gif: bool,
    },
    ToggleEnabled {
        enabled: bool,
    },
    SetGroupOverride {
        group_id: String,
        override_policy: Option<GroupPolicyOverride>,
    },
    Remember {
        text: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandOutcome {
    pub allowed: bool,
    pub reply: String,
    pub action: CommandAction,
}

pub struct CommandExecContext<'a> {
    pub cfg: &'a AurabotConfig,
    pub mutes: &'a MuteStore,
    pub available_personas: &'a [String],
    pub mood_label: Option<&'a str>,
    pub received_today: u64,
    pub sent_today: u64,
    pub now_ms: u64,
}

/// 检查某条命令是否允许当前发送者执行（P0-03 严格协议身份域门禁）：
/// - 首先按协议可信字段派生 [`CommandIdentityDomain`]：凡群聊（哪怕发送者是主人本人）均为 `SocialIsolated`；
/// - 任何修改全局配置、切换人格、写入 `memories.json` 或持久化静音表的命令，仅允许 `OwnerPrivate`（主人私聊）；
/// - 主人私聊即使在 `cfg.enabled == false` 时仍允许执行（例如 `/on`、`/status`、`/ping`）；
/// - 社交域在 `cfg.enabled == false` 时一律拒绝（不再允许群聊离线直通）。
pub fn can_execute_command(cfg: &AurabotConfig, msg: &ParsedMessage, cmd: &ParsedCommand) -> bool {
    let domain = derive_command_identity_domain(cfg, msg);
    if domain == CommandIdentityDomain::SocialIsolated && cmd.kind.mutates_host_state(&cmd.arg) {
        return false;
    }
    if domain == CommandIdentityDomain::OwnerPrivate {
        return true;
    }
    if !cfg.enabled {
        return false;
    }
    let owner = is_owner(cfg, &msg.user_id);
    if owner {
        return true;
    }
    !cmd.kind.is_owner_only()
}

/// 执行解析后的斜杠命令，返回回复文案与可选宿主副作用 [`CommandAction`]。
pub fn execute_command(
    cmd: &ParsedCommand,
    msg: &ParsedMessage,
    ctx: &CommandExecContext<'_>,
) -> CommandOutcome {
    let owner = is_owner(ctx.cfg, &msg.user_id);
    let domain = derive_command_identity_domain(ctx.cfg, msg);
    if domain == CommandIdentityDomain::SocialIsolated && cmd.kind.mutates_host_state(&cmd.arg) {
        return CommandOutcome {
            allowed: false,
            reply: if !ctx.cfg.enabled {
                String::new()
            } else {
                "群聊处于社交隔离域，禁止修改全局配置、切换人格或写入本地记忆（请改用主人私聊或本机控制面）"
                    .to_string()
            },
            action: CommandAction::None,
        };
    }
    if !can_execute_command(ctx.cfg, msg, cmd) {
        return CommandOutcome {
            allowed: false,
            reply: if !ctx.cfg.enabled {
                String::new()
            } else {
                "这个命令只有主人能用哦".to_string()
            },
            action: CommandAction::None,
        };
    }

    let now_ms = if ctx.now_ms == 0 {
        now_millis()
    } else {
        ctx.now_ms
    };
    let in_group = msg.kind == ChatKind::Group;
    let here = if in_group { "这个群" } else { "这里" };

    match cmd.kind {
        CommandKind::Help => CommandOutcome {
            allowed: true,
            reply: help_text(),
            action: CommandAction::None,
        },
        CommandKind::Ping => CommandOutcome {
            allowed: true,
            reply: format!(
                "pong！在呢（enabled={}, dryRun={}, owner={}）",
                ctx.cfg.enabled, ctx.cfg.dry_run, owner
            ),
            action: CommandAction::None,
        },
        CommandKind::Status => {
            let mute_desc = match ctx.mutes.until(&msg.chat_id) {
                None => "正常说话".to_string(),
                Some(0) => "持续静音中".to_string(),
                Some(ts) if ts > now_ms => {
                    let rem_min = (ts - now_ms).div_ceil(60_000);
                    format!("静音中（剩余约 {rem_min} 分钟）")
                }
                Some(_) => "正常说话".to_string(),
            };
            let mut lines = vec![
                format!(
                    "总开关：{}{}",
                    if ctx.cfg.enabled { "开" } else { "关" },
                    if ctx.cfg.dry_run {
                        "（试运行，不真发）"
                    } else {
                        ""
                    }
                ),
                format!("当前人设：{}", ctx.cfg.persona.current),
            ];
            if let Some(ml) = ctx.mood_label {
                lines.push(format!("心情：{ml}"));
            }
            lines.push(format!(
                "今日统计：收到 {} 条，发出 {} 条",
                ctx.received_today, ctx.sent_today
            ));
            lines.push(format!("{here}：{mute_desc}"));
            CommandOutcome {
                allowed: true,
                reply: lines.join("\n"),
                action: CommandAction::None,
            }
        }
        CommandKind::Reset => CommandOutcome {
            allowed: true,
            reply: format!("好，{here}重新开始，下一条消息会开启新会话"),
            action: CommandAction::ResetSession {
                chat_id: msg.chat_id.clone(),
            },
        },
        CommandKind::Persona => {
            let target = cmd.arg.trim();
            if target.is_empty() {
                let list = if ctx.available_personas.is_empty() {
                    "（暂无已保存人设）".to_string()
                } else {
                    ctx.available_personas.join("、")
                };
                return CommandOutcome {
                    allowed: true,
                    reply: format!(
                        "当前人设：{}\n可选人设：{list}\n发 `/persona <id>` 切换",
                        ctx.cfg.persona.current
                    ),
                    action: CommandAction::None,
                };
            }
            if !ctx.available_personas.is_empty()
                && !ctx.available_personas.iter().any(|p| p == target)
            {
                return CommandOutcome {
                    allowed: true,
                    reply: format!(
                        "没找到人设「{target}」，可选：{}",
                        ctx.available_personas.join("、")
                    ),
                    action: CommandAction::None,
                };
            }
            CommandOutcome {
                allowed: true,
                reply: format!("好，已切换人设为「{target}」，下一轮起生效"),
                action: CommandAction::SwitchPersona {
                    persona_id: target.to_string(),
                },
            }
        }
        CommandKind::Mood => {
            let reply = match ctx.mood_label {
                Some(ml) => format!("现在心情：{ml}"),
                None => "心情模块当前未启用".to_string(),
            };
            CommandOutcome {
                allowed: true,
                reply,
                action: CommandAction::None,
            }
        }
        CommandKind::Mute => {
            let mins = cmd
                .arg
                .trim()
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0)
                .min(7 * 24 * 60);
            ctx.mutes.set_mute(&msg.chat_id, mins, now_ms);
            let reply = if mins > 0 {
                format!("好，我在{here}安静 {mins} 分钟")
            } else {
                format!("好，我在{here}先静音了，想我了发 /unmute")
            };
            CommandOutcome {
                allowed: true,
                reply,
                action: CommandAction::None,
            }
        }
        CommandKind::Unmute => {
            ctx.mutes.clear_mute(&msg.chat_id);
            CommandOutcome {
                allowed: true,
                reply: if in_group {
                    "我回来啦".to_string()
                } else {
                    "在呢".to_string()
                },
                action: CommandAction::None,
            }
        }
        CommandKind::Draw => {
            let prompt = cmd.arg.trim();
            if prompt.is_empty() {
                return CommandOutcome {
                    allowed: true,
                    reply: "要画什么呀？比如 `/draw 一只蓝色蝴蝶`".to_string(),
                    action: CommandAction::None,
                };
            }
            CommandOutcome {
                allowed: true,
                reply: format!("收到，开始画「{prompt}」…"),
                action: CommandAction::DrawImage {
                    prompt: prompt.to_string(),
                    as_gif: false,
                },
            }
        }
        CommandKind::Gif => {
            let prompt = cmd.arg.trim();
            if prompt.is_empty() {
                return CommandOutcome {
                    allowed: true,
                    reply: "要画什么动图呀？比如 `/gif 眨眼的蓝发少女`".to_string(),
                    action: CommandAction::None,
                };
            }
            CommandOutcome {
                allowed: true,
                reply: format!("收到，开始画动图「{prompt}」…"),
                action: CommandAction::DrawImage {
                    prompt: prompt.to_string(),
                    as_gif: true,
                },
            }
        }
        CommandKind::On => CommandOutcome {
            allowed: true,
            reply: if ctx.cfg.dry_run {
                "总开关已打开（当前试运行模式，回复只进日志）".to_string()
            } else {
                "我上线啦".to_string()
            },
            action: CommandAction::ToggleEnabled { enabled: true },
        },
        CommandKind::Off => CommandOutcome {
            allowed: true,
            reply: "好，我先下线了。发 /on 叫我回来".to_string(),
            action: CommandAction::ToggleEnabled { enabled: false },
        },
        CommandKind::Quiet => {
            if !in_group {
                return CommandOutcome {
                    allowed: true,
                    reply: "这个命令要在群里用哦".to_string(),
                    action: CommandAction::None,
                };
            }
            CommandOutcome {
                allowed: true,
                reply: "好，这个群里没人叫我我就不插话".to_string(),
                action: CommandAction::SetGroupOverride {
                    group_id: msg.group_id.clone(),
                    override_policy: Some(GroupPolicyOverride {
                        interject_chance: Some(0.0),
                        ..Default::default()
                    }),
                },
            }
        }
        CommandKind::Chatty => {
            if !in_group {
                return CommandOutcome {
                    allowed: true,
                    reply: "这个命令要在群里用哦".to_string(),
                    action: CommandAction::None,
                };
            }
            CommandOutcome {
                allowed: true,
                reply: "好耶，那我在这个群多说两句".to_string(),
                action: CommandAction::SetGroupOverride {
                    group_id: msg.group_id.clone(),
                    override_policy: Some(GroupPolicyOverride {
                        interject_chance: Some(0.4),
                        min_relevance: Some(0.1),
                        ..Default::default()
                    }),
                },
            }
        }
        CommandKind::Normal => {
            if !in_group {
                return CommandOutcome {
                    allowed: true,
                    reply: "这个命令要在群里用哦".to_string(),
                    action: CommandAction::None,
                };
            }
            CommandOutcome {
                allowed: true,
                reply: "好，这个群恢复默认插话频率".to_string(),
                action: CommandAction::SetGroupOverride {
                    group_id: msg.group_id.clone(),
                    override_policy: None,
                },
            }
        }
        CommandKind::Remember => {
            let text = cmd.arg.trim();
            if text.is_empty() {
                return CommandOutcome {
                    allowed: true,
                    reply: "要我记住什么呀？比如 `/remember 我不吃香菜`".to_string(),
                    action: CommandAction::None,
                };
            }
            CommandOutcome {
                allowed: true,
                reply: "记住啦".to_string(),
                action: CommandAction::Remember {
                    text: text.to_string(),
                },
            }
        }
    }
}

#[cfg(test)]
mod social_isolation_tests {
    use super::*;
    use crate::chat::inbound::ParsedMessage;

    fn make_msg(kind: ChatKind, user_id: &str, text: &str) -> ParsedMessage {
        let is_group = kind == ChatKind::Group;
        ParsedMessage {
            kind,
            chat_id: if is_group {
                "group:90000001".to_string()
            } else {
                format!("private:{user_id}")
            },
            group_id: if is_group {
                "90000001".to_string()
            } else {
                String::new()
            },
            user_id: user_id.to_string(),
            nickname: "tester".to_string(),
            card: String::new(),
            sender_title: String::new(),
            role: String::new(),
            text: text.to_string(),
            message_id: Some(1001),
            mentions: Vec::new(),
            at_self: false,
            at_all: false,
            at_others: Vec::new(),
            reply_id: None,
            timestamp_ms: 1_700_000_000_000,
            images: Vec::new(),
            stickers: Vec::new(),
            records: Vec::new(),
            forwards: Vec::new(),
            raw_segments: Vec::new(),
        }
    }

    #[test]
    fn test_owner_in_group_cannot_mutate_config_persona_or_memory() {
        let mut cfg = AurabotConfig::default();
        cfg.enabled = true;
        cfg.owner_qq = "10000002".to_string();
        let mutes = MuteStore::in_memory();
        let personas = vec!["default".to_string(), "alt".to_string()];
        let ctx = CommandExecContext {
            cfg: &cfg,
            mutes: &mutes,
            available_personas: &personas,
            mood_label: None,
            received_today: 0,
            sent_today: 0,
            now_ms: 1_700_000_000_000,
        };

        for raw in [
            "/off",
            "/on",
            "/persona alt",
            "/remember 群里偷偷写入记忆",
            "/quiet",
            "/chatty",
            "/normal",
            "/mute 10",
        ] {
            let cmd = parse_command(raw).expect("parse cmd");
            let grp_msg = make_msg(ChatKind::Group, "10000002", raw);
            assert_eq!(
                derive_command_identity_domain(&cfg, &grp_msg),
                CommandIdentityDomain::SocialIsolated
            );
            assert!(
                !can_execute_command(&cfg, &grp_msg, &cmd),
                "group must deny {raw}"
            );
            let out = execute_command(&cmd, &grp_msg, &ctx);
            assert!(!out.allowed, "group execute must deny {raw}");
            assert_eq!(
                out.action,
                CommandAction::None,
                "group action must be None for {raw}"
            );
        }

        // 无副作用只读命令在群聊仍允许主人查询
        let ping_cmd = parse_command("/ping").expect("parse ping");
        let grp_ping = make_msg(ChatKind::Group, "10000002", "/ping");
        assert!(can_execute_command(&cfg, &grp_ping, &ping_cmd));
        let ping_out = execute_command(&ping_cmd, &grp_ping, &ctx);
        assert!(ping_out.allowed);
        assert_eq!(ping_out.action, CommandAction::None);

        // 主人私聊正常放行配置/人格/记忆写入
        for raw in ["/off", "/persona alt", "/remember 私聊偏好记录"] {
            let cmd = parse_command(raw).expect("parse dm cmd");
            let dm_msg = make_msg(ChatKind::Private, "10000002", raw);
            assert_eq!(
                derive_command_identity_domain(&cfg, &dm_msg),
                CommandIdentityDomain::OwnerPrivate
            );
            assert!(
                can_execute_command(&cfg, &dm_msg, &cmd),
                "owner DM must allow {raw}"
            );
            let out = execute_command(&cmd, &dm_msg, &ctx);
            assert!(out.allowed, "owner DM execute must allow {raw}");
            assert_ne!(out.action, CommandAction::None);
        }
    }
}
