//! OneBot v11 入站事件解析器（纯函数，无副作用）。
//!
//! 将原始 OneBot v11 JSON 上报（`message`、`notice` 含 `poke`、`meta_event`）解析为强类型
//! [`InboundEvent`] 与 [`ParsedMessage`]，支持：
//! - `at_self` / `at_all` / `at_others` / `mentions` 精确区分；
//! - `reply_id` 引用回复提取；
//! - 严格的 [`is_sticker_segment`] 判定（`mface` 或 `image` 携带 `sub_type=1`/`emoji_id`）；
//! - QQ 系统小黄脸 `face` ID ↔ 名字双向映射（入站渲染为 `<face:名字>`）；
//! - JSON 分享卡片（B 站 / 链接 / 音乐卡片）标题与 URL 抽取。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chat::hub::ChatKind;
use crate::onebot::{now_millis, OneBotEvent, OneBotSegment};

/// QQ 常用系统小黄脸表情（ID ↔ 名字）静态对照表。
pub const COMMON_FACES: &[(&str, &str)] = &[
    ("0", "惊讶"),
    ("1", "撇嘴"),
    ("2", "色"),
    ("3", "发呆"),
    ("4", "得意"),
    ("6", "害羞"),
    ("7", "闭嘴"),
    ("8", "睡"),
    ("9", "大哭"),
    ("10", "尴尬"),
    ("11", "发怒"),
    ("12", "调皮"),
    ("13", "呲牙"),
    ("14", "微笑"),
    ("15", "难过"),
    ("16", "酷"),
    ("18", "抓狂"),
    ("19", "吐"),
    ("20", "偷笑"),
    ("21", "可爱"),
    ("22", "白眼"),
    ("23", "傲慢"),
    ("25", "困"),
    ("26", "惊恐"),
    ("27", "流汗"),
    ("28", "憨笑"),
    ("30", "奋斗"),
    ("32", "疑问"),
    ("33", "嘘"),
    ("34", "晕"),
    ("39", "再见"),
    ("63", "玫瑰"),
    ("66", "爱心"),
    ("67", "心碎"),
    ("76", "赞"),
    ("97", "擦汗"),
    ("98", "抠鼻"),
    ("99", "鼓掌"),
    ("101", "坏笑"),
    ("104", "哈欠"),
    ("105", "鄙视"),
    ("106", "委屈"),
    ("107", "快哭了"),
    ("108", "阴险"),
    ("111", "可怜"),
    ("118", "抱拳"),
    ("124", "OK"),
    ("174", "无奈"),
    ("178", "斜眼笑"),
    ("182", "笑哭"),
    ("201", "点赞"),
    ("212", "托腮"),
    ("264", "捂脸"),
    ("266", "哦哟"),
    ("267", "头秃"),
    ("269", "暗中观察"),
    ("270", "emm"),
    ("271", "吃瓜"),
    ("273", "我酸了"),
    ("277", "汪汪"),
    ("282", "敬礼"),
    ("285", "摸鱼"),
    ("289", "睁眼"),
    ("353", "拜托"),
    ("357", "裂开"),
];

pub fn face_name_by_id(id: &str) -> Option<&'static str> {
    let key = id.trim();
    COMMON_FACES
        .iter()
        .find_map(|&(fid, name)| (fid == key).then_some(name))
}

pub fn face_id_by_name(name: &str) -> Option<&'static str> {
    let key = name.trim().trim_start_matches('/');
    COMMON_FACES
        .iter()
        .find_map(|&(fid, fname)| fname.eq_ignore_ascii_case(key).then_some(fid))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InboundMediaSegment {
    pub seg_type: String,
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_type: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedMessage {
    pub kind: ChatKind,
    pub chat_id: String,
    pub user_id: String,
    pub group_id: String,
    pub nickname: String,
    pub card: String,
    pub sender_title: String,
    pub role: String,
    pub message_id: Option<i64>,
    pub text: String,
    pub mentions: Vec<String>,
    pub at_self: bool,
    pub at_all: bool,
    pub at_others: Vec<String>,
    pub reply_id: Option<String>,
    pub images: Vec<InboundMediaSegment>,
    pub stickers: Vec<InboundMediaSegment>,
    pub records: Vec<InboundMediaSegment>,
    pub forwards: Vec<String>,
    pub timestamp_ms: u64,
    pub raw_segments: Vec<OneBotSegment>,
}

impl ParsedMessage {
    /// 展示名（优先群名片，其次昵称，再次 QQ 号）。
    pub fn display_name(&self) -> &str {
        if !self.card.trim().is_empty() {
            self.card.trim()
        } else if !self.nickname.trim().is_empty() {
            self.nickname.trim()
        } else {
            self.user_id.trim()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PokeEvent {
    pub kind: ChatKind,
    pub chat_id: String,
    pub group_id: Option<String>,
    pub user_id: String,
    pub target_id: String,
    pub is_target_self: bool,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "eventKind", rename_all = "camelCase")]
pub enum InboundEvent {
    Message(ParsedMessage),
    Poke(PokeEvent),
    Meta {
        meta_event_type: String,
        sub_type: Option<String>,
        interval: Option<u64>,
    },
    Notice {
        notice_type: String,
        sub_type: Option<String>,
        group_id: Option<String>,
        user_id: Option<String>,
        raw: Value,
    },
    Unknown(Value),
}

/// 严格判定一个原始 JSON 消息段是否为「表情包」（而非普通图片）。
pub fn is_sticker_segment(seg: &Value) -> bool {
    let Some(seg_type) = seg.get("type").and_then(Value::as_str) else {
        return false;
    };
    let Some(data) = seg.get("data").and_then(Value::as_object) else {
        return false;
    };
    if seg_type == "mface" {
        return true;
    }
    if seg_type != "image" {
        return false;
    }
    let sub = data
        .get("sub_type")
        .or_else(|| data.get("subType"))
        .map(value_to_string)
        .unwrap_or_default();
    if sub == "1" {
        return true;
    }
    let emoji_id = data
        .get("emoji_id")
        .or_else(|| data.get("emojiId"))
        .map(value_to_string)
        .unwrap_or_default();
    !emoji_id.trim().is_empty()
}

/// 严格判定结构化 `OneBotSegment` 是否为表情包。
pub fn is_sticker_onebot_segment(seg: &OneBotSegment) -> bool {
    match seg {
        OneBotSegment::Image { sub_type, .. } => *sub_type == Some(1),
        OneBotSegment::Raw { seg_type, data } => {
            if seg_type == "mface" {
                return true;
            }
            if seg_type == "image" {
                return is_sticker_segment(&serde_json::json!({ "type": seg_type, "data": data }));
            }
            false
        }
        _ => false,
    }
}

/// 解析 QQ JSON 分享卡片（B 站 / 链接 / 音乐等），抽不出则返回 `[卡片消息]`。
pub fn parse_json_share_card(raw: &Value) -> String {
    let parsed: Option<Value> = match raw {
        Value::String(s) => serde_json::from_str(s).ok(),
        Value::Object(_) => Some(raw.clone()),
        _ => None,
    };
    let Some(j) = parsed else {
        return "[卡片消息]".to_string();
    };
    let meta = j.get("meta").and_then(Value::as_object);
    let inner = meta.and_then(|m| {
        m.get("detail_1")
            .or_else(|| m.get("news"))
            .or_else(|| m.get("music"))
            .or_else(|| m.values().next())
    });

    let title = inner
        .and_then(|m| m.get("desc").or_else(|| m.get("title")))
        .or_else(|| j.get("prompt"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let url = inner
        .and_then(|m| {
            m.get("qqdocurl")
                .or_else(|| m.get("jumpUrl"))
                .or_else(|| m.get("url"))
        })
        .and_then(Value::as_str)
        .map(|u| u.split('?').next().unwrap_or(u).trim())
        .unwrap_or("");
    let from = inner
        .and_then(|m| {
            if m.get("title").and_then(Value::as_str).is_some()
                && m.get("desc").and_then(Value::as_str).is_some()
            {
                m.get("title").and_then(Value::as_str)
            } else {
                m.get("tag").and_then(Value::as_str)
            }
        })
        .map(str::trim)
        .unwrap_or("");

    if title.is_empty() && url.is_empty() {
        return "[卡片消息]".to_string();
    }
    let from_part = if from.is_empty() {
        String::new()
    } else {
        format!("（{from}）")
    };
    let url_part = if url.is_empty() {
        String::new()
    } else {
        format!(" {url}")
    };
    format!("[分享卡片{from_part}：{title}{url_part}]")
}

/// 将任意 OneBot v11 JSON 事件解析为强类型 [`InboundEvent`]。
pub fn parse_onebot_event(raw: &Value, self_id: &str) -> InboundEvent {
    let post_type = raw
        .get("post_type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();

    let effective_self = if !self_id.trim().is_empty() {
        self_id.trim().to_string()
    } else {
        raw.get("self_id").map(value_to_string).unwrap_or_default()
    };

    match post_type {
        "meta_event" => InboundEvent::Meta {
            meta_event_type: raw
                .get("meta_event_type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            sub_type: raw
                .get("sub_type")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            interval: raw.get("interval").and_then(Value::as_u64),
        },
        "notice" => {
            let notice_type = raw
                .get("notice_type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let sub_type = raw
                .get("sub_type")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            if notice_type == "notify" && sub_type.as_deref() == Some("poke") {
                let group_id = raw
                    .get("group_id")
                    .map(value_to_string)
                    .filter(|s| !s.is_empty() && s != "0");
                let user_id = raw.get("user_id").map(value_to_string).unwrap_or_default();
                let target_id = raw
                    .get("target_id")
                    .map(value_to_string)
                    .unwrap_or_default();
                let (kind, chat_id) = match &group_id {
                    Some(gid) => (ChatKind::Group, format!("group:{gid}")),
                    None => (ChatKind::Private, format!("private:{user_id}")),
                };
                let is_target_self = !effective_self.is_empty() && target_id == effective_self;
                return InboundEvent::Poke(PokeEvent {
                    kind,
                    chat_id,
                    group_id,
                    user_id,
                    target_id,
                    is_target_self,
                    timestamp_ms: extract_ts_ms(raw),
                });
            }
            InboundEvent::Notice {
                notice_type,
                sub_type,
                group_id: raw
                    .get("group_id")
                    .map(value_to_string)
                    .filter(|s| !s.is_empty() && s != "0"),
                user_id: raw
                    .get("user_id")
                    .map(value_to_string)
                    .filter(|s| !s.is_empty() && s != "0"),
                raw: raw.clone(),
            }
        }
        "message" | "message_sent" => match parse_message_event(raw, &effective_self) {
            Some(msg) => InboundEvent::Message(msg),
            None => InboundEvent::Unknown(raw.clone()),
        },
        _ => InboundEvent::Unknown(raw.clone()),
    }
}

/// 将 OneBot v11 `message` JSON 事件解析为 [`ParsedMessage`]。
pub fn parse_message_event(raw: &Value, self_id: &str) -> Option<ParsedMessage> {
    let post_type = raw
        .get("post_type")
        .and_then(Value::as_str)
        .unwrap_or("message");
    if post_type != "message" && post_type != "message_sent" {
        return None;
    }

    let effective_self = if !self_id.trim().is_empty() {
        self_id.trim().to_string()
    } else {
        raw.get("self_id").map(value_to_string).unwrap_or_default()
    };

    let msg_type = raw
        .get("message_type")
        .and_then(Value::as_str)
        .unwrap_or("private");
    let kind = if msg_type == "group" {
        ChatKind::Group
    } else {
        ChatKind::Private
    };

    let sender = raw.get("sender").and_then(Value::as_object);
    let user_id = raw
        .get("user_id")
        .or_else(|| sender.and_then(|s| s.get("user_id")))
        .map(value_to_string)
        .unwrap_or_default();
    let group_id = if kind == ChatKind::Group {
        raw.get("group_id").map(value_to_string).unwrap_or_default()
    } else {
        String::new()
    };
    let chat_id = if kind == ChatKind::Group {
        format!("group:{group_id}")
    } else {
        format!("private:{user_id}")
    };

    let nickname = sender
        .and_then(|s| s.get("nickname"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let card = sender
        .and_then(|s| s.get("card"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let sender_title = sender
        .and_then(|s| s.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let role = sender
        .and_then(|s| s.get("role"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let message_id = raw.get("message_id").and_then(Value::as_i64);

    let seg_values = extract_raw_segments(raw);
    let mut raw_segments = Vec::with_capacity(seg_values.len());
    let mut texts: Vec<String> = Vec::new();
    let mut mentions: Vec<String> = Vec::new();
    let mut at_self = false;
    let mut at_all = false;
    let mut at_others: Vec<String> = Vec::new();
    let mut reply_id: Option<String> = None;
    let mut images: Vec<InboundMediaSegment> = Vec::new();
    let mut stickers: Vec<InboundMediaSegment> = Vec::new();
    let mut records: Vec<InboundMediaSegment> = Vec::new();
    let mut forwards: Vec<String> = Vec::new();

    for seg in &seg_values {
        if let Ok(parsed_seg) = serde_json::from_value::<OneBotSegment>(seg.clone()) {
            raw_segments.push(parsed_seg);
        }
        let seg_type = seg.get("type").and_then(Value::as_str).unwrap_or("");
        let data = seg.get("data").and_then(Value::as_object);

        match seg_type {
            "text" => {
                if let Some(t) = data.and_then(|d| d.get("text")).and_then(Value::as_str) {
                    texts.push(t.to_string());
                }
            }
            "at" => {
                let qq = data
                    .and_then(|d| d.get("qq"))
                    .map(value_to_string)
                    .unwrap_or_default();
                let qq_t = qq.trim();
                if qq_t.eq_ignore_ascii_case("all") {
                    at_all = true;
                } else if !qq_t.is_empty() {
                    if !mentions.iter().any(|m| m == qq_t) {
                        mentions.push(qq_t.to_string());
                    }
                    if !effective_self.is_empty() && qq_t == effective_self {
                        at_self = true;
                    } else {
                        if !at_others.iter().any(|m| m == qq_t) {
                            at_others.push(qq_t.to_string());
                        }
                        let label = data
                            .and_then(|d| d.get("name"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(qq_t);
                        texts.push(format!("@{label} "));
                    }
                }
            }
            "reply" => {
                let id = data
                    .and_then(|d| d.get("id"))
                    .map(value_to_string)
                    .unwrap_or_default();
                if !id.trim().is_empty() {
                    reply_id = Some(id.trim().to_string());
                }
            }
            "face" => {
                let id = data
                    .and_then(|d| d.get("id"))
                    .map(value_to_string)
                    .unwrap_or_default();
                if let Some(name) = face_name_by_id(&id) {
                    texts.push(format!("<face:{name}>"));
                } else if let Some(face_text) = data
                    .and_then(|d| d.get("raw"))
                    .and_then(|r| r.get("faceText"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let clean = face_text.trim_start_matches('/');
                    texts.push(format!("<face:{clean}>"));
                } else {
                    texts.push("[表情]".to_string());
                }
            }
            "image" | "mface" => {
                let media = InboundMediaSegment {
                    seg_type: seg_type.to_string(),
                    file: data
                        .and_then(|d| d.get("file"))
                        .map(value_to_string)
                        .unwrap_or_default(),
                    url: data
                        .and_then(|d| d.get("url"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    summary: data
                        .and_then(|d| d.get("summary"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    sub_type: data
                        .and_then(|d| d.get("sub_type").or_else(|| d.get("subType")))
                        .and_then(|v| {
                            v.as_i64()
                                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
                        }),
                    emoji_id: data
                        .and_then(|d| d.get("emoji_id").or_else(|| d.get("emojiId")))
                        .map(value_to_string)
                        .filter(|s| !s.is_empty()),
                };
                if is_sticker_segment(seg) {
                    let placeholder = media
                        .summary
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("[表情包]")
                        .to_string();
                    stickers.push(media);
                    texts.push(placeholder);
                } else {
                    images.push(media);
                    texts.push("[图片]".to_string());
                }
            }
            "record" => {
                let media = InboundMediaSegment {
                    seg_type: "record".to_string(),
                    file: data
                        .and_then(|d| d.get("file"))
                        .map(value_to_string)
                        .unwrap_or_default(),
                    url: data
                        .and_then(|d| d.get("url"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    summary: None,
                    sub_type: None,
                    emoji_id: None,
                };
                records.push(media);
            }
            "video" => texts.push("[视频]".to_string()),
            "file" => {
                let name = data
                    .and_then(|d| d.get("name").or_else(|| d.get("file")))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                texts.push(format!("[文件 {name}]"));
            }
            "json" => {
                if let Some(card_data) = data.and_then(|d| d.get("data")) {
                    texts.push(parse_json_share_card(card_data));
                } else {
                    texts.push("[卡片消息]".to_string());
                }
            }
            "xml" => texts.push("[卡片消息]".to_string()),
            "poke" => texts.push("[戳一戳]".to_string()),
            "forward" => {
                let fid = data
                    .and_then(|d| {
                        d.get("id")
                            .or_else(|| d.get("res_id"))
                            .or_else(|| d.get("forward_id"))
                    })
                    .map(value_to_string)
                    .unwrap_or_default();
                if !fid.is_empty() {
                    forwards.push(fid);
                }
                texts.push("[合并转发]".to_string());
            }
            _ => {}
        }
    }

    let joined = texts.join("");
    let text = clean_multiline_spaces(&joined);

    Some(ParsedMessage {
        kind,
        chat_id,
        user_id,
        group_id,
        nickname,
        card,
        sender_title,
        role,
        message_id,
        text,
        mentions,
        at_self,
        at_all,
        at_others,
        reply_id,
        images,
        stickers,
        records,
        forwards,
        timestamp_ms: extract_ts_ms(raw),
        raw_segments,
    })
}

/// 从 `onebot.get_msg(reply_id)` 返回的 `data` 中抽取被引用消息的简短文本摘要与图片段。
/// 复用了与入站消息一致的数组段 / CQ 码解析逻辑，提取到的图片 `summary` 会标注「引用参考图」。
pub fn extract_reply_message_content(raw_msg_data: &Value) -> (String, Vec<InboundMediaSegment>) {
    let seg_values = extract_raw_segments(raw_msg_data);
    let mut texts: Vec<String> = Vec::new();
    let mut images: Vec<InboundMediaSegment> = Vec::new();

    for seg in &seg_values {
        let seg_type = seg.get("type").and_then(Value::as_str).unwrap_or("");
        let data = seg.get("data").and_then(Value::as_object);
        match seg_type {
            "text" => {
                if let Some(t) = data.and_then(|d| d.get("text")).and_then(Value::as_str) {
                    if !t.is_empty() {
                        texts.push(t.to_string());
                    }
                }
            }
            "face" => {
                let id = data
                    .and_then(|d| d.get("id"))
                    .map(value_to_string)
                    .unwrap_or_default();
                if let Some(name) = face_name_by_id(&id) {
                    texts.push(format!("<face:{name}>"));
                } else {
                    texts.push("[表情]".to_string());
                }
            }
            "image" | "mface" => {
                let orig_summary = data
                    .and_then(|d| d.get("summary"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let labeled_summary = match orig_summary {
                    Some(s) if s.contains("引用参考图") => s.to_string(),
                    Some(s) => format!("引用参考图: {s}"),
                    None => "引用参考图".to_string(),
                };
                let media = InboundMediaSegment {
                    seg_type: seg_type.to_string(),
                    file: data
                        .and_then(|d| d.get("file"))
                        .map(value_to_string)
                        .unwrap_or_default(),
                    url: data
                        .and_then(|d| d.get("url"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    summary: Some(labeled_summary),
                    sub_type: data
                        .and_then(|d| d.get("sub_type").or_else(|| d.get("subType")))
                        .and_then(|v| {
                            v.as_i64()
                                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
                        }),
                    emoji_id: data
                        .and_then(|d| d.get("emoji_id").or_else(|| d.get("emojiId")))
                        .map(value_to_string)
                        .filter(|s| !s.is_empty()),
                };
                if !media.file.trim().is_empty()
                    || media
                        .url
                        .as_deref()
                        .map(|u| !u.trim().is_empty())
                        .unwrap_or(false)
                {
                    images.push(media);
                }
                if is_sticker_segment(seg) {
                    texts.push(orig_summary.unwrap_or("[表情包]").to_string());
                } else {
                    texts.push("[图片]".to_string());
                }
            }
            "video" => texts.push("[视频]".to_string()),
            "file" => {
                let name = data
                    .and_then(|d| d.get("name").or_else(|| d.get("file")))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                texts.push(format!("[文件 {name}]"));
            }
            "json" => {
                if let Some(card_data) = data.and_then(|d| d.get("data")) {
                    texts.push(parse_json_share_card(card_data));
                } else {
                    texts.push("[卡片消息]".to_string());
                }
            }
            "forward" => texts.push("[合并转发]".to_string()),
            _ => {}
        }
    }

    let cleaned = clean_multiline_spaces(&texts.join(""));
    let summary = if cleaned.chars().count() > 120 {
        let truncated: String = cleaned.chars().take(120).collect();
        format!("{truncated}…")
    } else {
        cleaned
    };

    (summary, images)
}

/// 将原始 JSON 转为 `OneBotEvent`（便于传递给 `TitleFilter::should_ignore`）。
pub fn to_onebot_event(raw: &Value) -> Option<OneBotEvent> {
    serde_json::from_value::<OneBotEvent>(raw.clone()).ok()
}

fn extract_raw_segments(raw: &Value) -> Vec<Value> {
    match raw.get("message") {
        Some(Value::Array(arr)) => arr.iter().filter(|v| v.is_object()).cloned().collect(),
        Some(Value::String(s)) => parse_cq_string_to_segments(s),
        _ => raw
            .get("raw_message")
            .and_then(Value::as_str)
            .map(parse_cq_string_to_segments)
            .unwrap_or_default(),
    }
}

/// 反转义 OneBot CQ 码参数值与文本中的实体转义。
fn unescape_cq_text(raw: &str) -> String {
    raw.replace("&#91;", "[")
        .replace("&#93;", "]")
        .replace("&#44;", ",")
        .replace("&amp;", "&")
}

/// 轻量将 String 格式的 OneBot CQ 码消息（如 `[CQ:reply,id=123][CQ:image,file=a.jpg,url=https://...]看看这张`）
/// 解析为标准消息段列表，避免直接 `strip_cq_codes` 丢失图片与引用信息。
pub fn parse_cq_string_to_segments(s: &str) -> Vec<Value> {
    let mut segments: Vec<Value> = Vec::new();
    let mut rest = s;

    while let Some(start) = rest.find("[CQ:") {
        let before = &rest[..start];
        if !before.is_empty() {
            let text = unescape_cq_text(before);
            if !text.is_empty() {
                segments.push(serde_json::json!({ "type": "text", "data": { "text": text } }));
            }
        }
        let after_prefix = &rest[start + 4..];
        let Some(end_rel) = after_prefix.find(']') else {
            // 未闭合的 `[CQ:`，按普通文本保底丢弃尾部畸形片段
            rest = "";
            break;
        };
        let body = &after_prefix[..end_rel];
        rest = &after_prefix[end_rel + 1..];

        let mut parts = body.split(',');
        let Some(cq_type_raw) = parts.next() else {
            continue;
        };
        let cq_type = cq_type_raw.trim().to_ascii_lowercase();
        if !matches!(
            cq_type.as_str(),
            "image" | "mface" | "reply" | "at" | "face" | "record" | "video" | "forward" | "poke"
        ) {
            continue;
        }

        let mut data_map = serde_json::Map::new();
        for kv in parts {
            if let Some((k, v)) = kv.split_once('=') {
                let key = k.trim();
                if !key.is_empty() {
                    data_map.insert(key.to_string(), Value::String(unescape_cq_text(v)));
                }
            }
        }
        segments.push(serde_json::json!({
            "type": cq_type,
            "data": Value::Object(data_map),
        }));
    }

    if !rest.is_empty() {
        let text = unescape_cq_text(rest);
        if !text.is_empty() {
            segments.push(serde_json::json!({ "type": "text", "data": { "text": text } }));
        }
    }

    segments
}

fn clean_multiline_spaces(s: &str) -> String {
    s.split('\n')
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn extract_ts_ms(raw: &Value) -> u64 {
    if let Some(t) = raw.get("time").and_then(Value::as_u64) {
        if t > 10_000_000_000 {
            t
        } else {
            t.saturating_mul(1000)
        }
    } else {
        now_millis()
    }
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cq_string_image_and_reply_segments() {
        let raw = serde_json::json!({
            "post_type": "message",
            "message_type": "private",
            "user_id": 10001,
            "self_id": 99999,
            "message_id": 555,
            "sender": { "nickname": "测试用户" },
            "message": "[CQ:reply,id=43210]帮我看下这张[CQ:image,file=abc.png,url=https://multimedia.nt.qq.com.cn/download?appid=1407&amp;fileid=xyz,summary=测试图][CQ:unknown,foo=bar]"
        });

        let parsed = parse_message_event(&raw, "99999").expect("should parse cq string message");
        assert_eq!(parsed.reply_id.as_deref(), Some("43210"));
        assert_eq!(parsed.images.len(), 1);
        assert_eq!(parsed.images[0].file, "abc.png");
        assert_eq!(
            parsed.images[0].url.as_deref(),
            Some("https://multimedia.nt.qq.com.cn/download?appid=1407&fileid=xyz")
        );
        assert_eq!(parsed.images[0].summary.as_deref(), Some("测试图"));
        assert_eq!(parsed.text, "帮我看下这张[图片]");
    }

    #[test]
    fn test_extract_reply_message_content_array_and_cq_string() {
        let array_msg = serde_json::json!({
            "message": [
                { "type": "text", "data": { "text": "这是一张参考图" } },
                { "type": "image", "data": { "file": "ref1.jpg", "url": "https://gchat.qpic.cn/gchatpic_new/1/ref1.jpg" } }
            ]
        });
        let (summary, imgs) = extract_reply_message_content(&array_msg);
        assert_eq!(summary, "这是一张参考图[图片]");
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].file, "ref1.jpg");
        assert_eq!(imgs[0].summary.as_deref(), Some("引用参考图"));

        let cq_msg = serde_json::json!({
            "message": "老图[CQ:image,file=ref2.png,url=https://multimedia.nt.qq.com.cn/dl?a=1&amp;b=2]"
        });
        let (summary2, imgs2) = extract_reply_message_content(&cq_msg);
        assert_eq!(summary2, "老图[图片]");
        assert_eq!(imgs2.len(), 1);
        assert_eq!(
            imgs2[0].url.as_deref(),
            Some("https://multimedia.nt.qq.com.cn/dl?a=1&b=2")
        );
    }
}
