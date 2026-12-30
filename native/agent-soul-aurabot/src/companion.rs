//! 纯 Rust 陪伴与扩展能力存储层：
//! - [`StickerLibrary`]：磁盘 100% 兼容旧 `stickers/index.json`（保留全部未知字段，支持 `<sticker:tag>` 匹配与使用计数）；
//! - [`MoodStore`]：磁盘兼容 `mood.json`（标量 0..100 + 半衰期回归基线 60 + `context_line()`）；
//! - [`DiaryStore`]：磁盘兼容 `diary.json`（计划与历史）；
//! - [`MemoryFileStore`]：磁盘兼容 `memories.json`（轻量化召回与摘要）；
//! - [`ImageGenClient`]：OpenAI 兼容生图客户端（支持 `gpt-image-2.6-sunburst`、2K/4K 宽高比缩放、`output_format: "gif"`），
//!   无缝衔接 `PaintingStore` + `GroupDrawCooldownGuard` + `send_image_buffer`（`>1MB file:///` 防 ECONNRESET）。

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::chat::hub::ChatTarget;
use crate::config::{redact_secrets, AurabotConfig};
use crate::media::{
    detect_image_format, detect_strict_image_format, send_image_buffer, EncodedTurnImage,
    GroupDrawCooldownGuard, PaintingStore, MAX_SINGLE_IMAGE_BYTES,
};
use crate::onebot::{now_millis, OneBotSegment};

// ────────────────────────── 1. StickerLibrary ──────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StickerItem {
    #[serde(alias = "id")]
    pub md5: String,
    #[serde(alias = "filePath")]
    pub file: String,
    pub name: String,
    pub tags: Vec<String>,
    #[serde(alias = "useCount")]
    pub uses: u64,
    #[serde(alias = "addedAtMs")]
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used: Option<u64>,
    /// 保留 `stickers/index.json` 中其他历史扩展字段（如 `market`、`emojiId`）防止回写丢失。
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StickerIndexFile {
    pub items: Vec<StickerItem>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// 磁盘兼容的本地表情库（读写 `<dataDir>/stickers/index.json`）。
pub struct StickerLibrary {
    dir: PathBuf,
    data: StickerIndexFile,
}

impl StickerLibrary {
    pub fn load(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let index_path = dir.join("index.json");
        let data = fs::read_to_string(&index_path)
            .ok()
            .and_then(|raw| {
                serde_json::from_str::<StickerIndexFile>(raw.trim_start_matches('\u{FEFF}')).ok()
            })
            .unwrap_or_default();
        Self { dir, data }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    pub fn items(&self) -> &[StickerItem] {
        &self.data.items
    }

    pub fn len(&self) -> usize {
        self.data.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.items.is_empty()
    }

    pub fn save(&self) -> Result<(), std::io::Error> {
        fs::create_dir_all(&self.dir)?;
        let body = serde_json::to_string_pretty(&self.data)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let target = self.index_path();
        let tmp = target.with_extension("json.tmp");
        fs::write(&tmp, format!("{body}\n"))?;
        fs::rename(&tmp, &target)?;
        Ok(())
    }

    pub fn upsert(&mut self, mut item: StickerItem) {
        if item.at == 0 {
            item.at = now_millis();
        }
        if let Some(existing) = self
            .data
            .items
            .iter_mut()
            .find(|it| (!item.md5.is_empty() && it.md5 == item.md5) || it.file == item.file)
        {
            *existing = item;
        } else {
            self.data.items.push(item);
        }
    }

    /// 按 `<sticker:tag>` 或备注名做模糊打分匹配（与 `features/stickers.js` `matchSticker` 一致）。
    pub fn find_best(&self, query: &str) -> Option<&StickerItem> {
        let q = query.trim();
        if q.is_empty() || self.data.items.is_empty() {
            return None;
        }
        let q_lower = q.to_ascii_lowercase();
        let q_chars: Vec<char> = q_lower.chars().collect();
        let mut best: Option<(f64, &StickerItem)> = None;

        for it in &self.data.items {
            let mut score = 0.0_f64;
            let hay = std::iter::once(it.name.as_str())
                .chain(it.tags.iter().map(String::as_str))
                .chain(it.summary.as_deref());
            for h in hay {
                let ht = h.trim();
                if ht.is_empty() {
                    continue;
                }
                let hl = ht.to_ascii_lowercase();
                if hl == q_lower {
                    score = score.max(10.0);
                } else if hl.contains(&q_lower) || q_lower.contains(&hl) {
                    score = score.max(6.0);
                } else {
                    let common = q_chars.iter().filter(|&&c| hl.contains(c)).count();
                    if common >= 2 {
                        score = score.max((common as f64) / (q_chars.len().max(1) as f64) * 4.0);
                    }
                }
            }
            if score >= 1.5 {
                let replace = match best {
                    None => true,
                    Some((bs, bi)) => {
                        score > bs || ((score - bs).abs() < 1e-6 && it.uses > bi.uses)
                    }
                };
                if replace {
                    best = Some((score, it));
                }
            }
        }
        best.map(|(_, it)| it)
    }

    pub fn record_use(&mut self, md5_or_file: &str, now_ms: u64) -> bool {
        if let Some(it) = self
            .data
            .items
            .iter_mut()
            .find(|i| i.md5 == md5_or_file || i.file == md5_or_file)
        {
            it.uses = it.uses.saturating_add(1);
            it.last_used = Some(now_ms);
            return true;
        }
        false
    }

    pub fn resolve_file_path(&self, item: &StickerItem) -> PathBuf {
        let p = Path::new(&item.file);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.dir.join(p)
        }
    }
}

// ────────────────────────── 2. MoodStore ──────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MoodHistoryEntry {
    pub at: u64,
    pub from: i32,
    pub to: i32,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MoodState {
    pub value: f64,
    pub at: u64,
    pub reason: String,
    pub history: Vec<MoodHistoryEntry>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for MoodState {
    fn default() -> Self {
        Self {
            value: 65.0,
            at: now_millis(),
            reason: String::new(),
            history: Vec::new(),
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoodSnapshot {
    pub enabled: bool,
    pub value: i32,
    pub label: String,
    pub reason: String,
    pub at: u64,
    pub half_life_hours: f64,
    pub context_line: String,
    pub history: Vec<MoodHistoryEntry>,
}

pub fn mood_label(value: i32) -> &'static str {
    if value >= 85 {
        "超开心"
    } else if value >= 70 {
        "心情不错"
    } else if value >= 50 {
        "平平常常"
    } else if value >= 35 {
        "有点低落"
    } else {
        "不太开心"
    }
}

pub fn mood_style_hint(label: &str) -> &'static str {
    match label {
        "超开心" => {
            "话多一点、语气活泼，爱用语气词和感叹，更愿意发表情包、发语音，会主动接话、开玩笑"
        }
        "心情不错" => "语气轻快，爱开点小玩笑，回得积极一些",
        "有点低落" => "话少一点、句子短，回得有点懒，少发表情；有人关心你会慢慢好起来",
        "不太开心" => {
            "有点小脾气、带点委屈，回得简短，可能会怼一句（但别伤人）；被哄、被夸会消气"
        }
        _ => "",
    }
}

/// 指数半衰期回归基线 60.0。
pub fn decayed_mood(value: f64, at_ms: u64, half_life_hours: f64, now_ms: u64) -> f64 {
    let base = 60.0;
    let hl = if half_life_hours.is_finite() && half_life_hours > 0.05 {
        half_life_hours
    } else {
        3.0
    };
    let elapsed_hours = (now_ms.saturating_sub(at_ms) as f64) / 3_600_000.0;
    base + (value - base) * 0.5_f64.powf(elapsed_hours / hl)
}

pub struct MoodStore {
    path: PathBuf,
}

impl MoodStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn load(&self) -> MoodState {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|raw| {
                serde_json::from_str::<MoodState>(raw.trim_start_matches('\u{FEFF}')).ok()
            })
            .unwrap_or_default()
    }

    pub fn save(&self, state: &MoodState) -> Result<(), std::io::Error> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(state)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, format!("{body}\n"))?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn current_value(&self, half_life_hours: f64, now_ms: u64) -> i32 {
        let s = self.load();
        decayed_mood(s.value, s.at, half_life_hours, now_ms)
            .round()
            .clamp(5.0, 100.0) as i32
    }

    pub fn nudge(
        &self,
        delta: i32,
        reason: &str,
        half_life_hours: f64,
        now_ms: u64,
    ) -> Result<MoodState, std::io::Error> {
        let mut s = self.load();
        let before = decayed_mood(s.value, s.at, half_life_hours, now_ms).round() as i32;
        let next_val = (before + delta).clamp(5, 100);
        s.value = next_val as f64;
        s.at = now_ms;
        s.reason = reason.to_string();
        s.history.insert(
            0,
            MoodHistoryEntry {
                at: now_ms,
                from: before,
                to: next_val,
                reason: reason.to_string(),
            },
        );
        s.history.truncate(20);
        self.save(&s)?;
        Ok(s)
    }

    pub fn context_line(&self, cfg: &AurabotConfig, now_ms: u64) -> String {
        if !cfg.mood.enabled {
            return String::new();
        }
        let s = self.load();
        let val = decayed_mood(s.value, s.at, cfg.mood.half_life_hours, now_ms).round() as i32;
        let label = mood_label(val);
        let style = mood_style_hint(label);
        if style.is_empty() {
            return String::new();
        }
        let because = if s.reason.trim().is_empty() {
            String::new()
        } else {
            format!("，因为{}", s.reason.trim())
        };
        format!(
            "（你现在{label}{because}。这会自然地影响你说话：{style}。不用说出来自己心情如何。）"
        )
    }

    pub fn snapshot(&self, cfg: &AurabotConfig, now_ms: u64) -> MoodSnapshot {
        let s = self.load();
        let val = decayed_mood(s.value, s.at, cfg.mood.half_life_hours, now_ms).round() as i32;
        let label = mood_label(val).to_string();
        let context_line = self.context_line(cfg, now_ms);
        MoodSnapshot {
            enabled: cfg.mood.enabled,
            value: val,
            label,
            reason: s.reason,
            at: s.at,
            half_life_hours: cfg.mood.half_life_hours,
            context_line,
            history: s.history,
        }
    }
}

// ────────────────────────── 3. DiaryStore ──────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DiaryPlan {
    pub day: String,
    pub times: Vec<u32>,
    pub done: Vec<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DiaryEntry {
    pub at: u64,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tid: Option<String>,
    pub ok: bool,
    pub dry_run: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<u64>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DiaryState {
    pub plan: DiaryPlan,
    pub history: Vec<DiaryEntry>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

pub struct DiaryStore {
    path: PathBuf,
}

impl DiaryStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn load(&self) -> DiaryState {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|raw| {
                serde_json::from_str::<DiaryState>(raw.trim_start_matches('\u{FEFF}')).ok()
            })
            .unwrap_or_default()
    }

    pub fn save(&self, state: &DiaryState) -> Result<(), std::io::Error> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(state)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, format!("{body}\n"))?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

// ────────────────────────── 4. MemoryFileStore ──────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryFileEntry {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub about_name: String,
    #[serde(default)]
    pub chat_id: String,
    #[serde(default = "default_importance")]
    pub importance: f64,
    #[serde(default)]
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invalid_at: Option<u64>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

fn default_importance() -> f64 {
    0.5
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemorySummary {
    pub total: usize,
    pub active: usize,
    pub invalidated: usize,
}

pub struct MemoryFileStore {
    path: PathBuf,
}

impl MemoryFileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn load_items(&self) -> Vec<MemoryFileEntry> {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        let clean = raw.trim_start_matches('\u{FEFF}');
        let Ok(v) = serde_json::from_str::<Value>(clean) else {
            return Vec::new();
        };
        if let Some(arr) = v.as_array() {
            return arr
                .iter()
                .filter_map(|it| serde_json::from_value::<MemoryFileEntry>(it.clone()).ok())
                .collect();
        }
        if let Some(arr) = v.get("items").and_then(Value::as_array) {
            return arr
                .iter()
                .filter_map(|it| serde_json::from_value::<MemoryFileEntry>(it.clone()).ok())
                .collect();
        }
        Vec::new()
    }

    pub fn summary(&self) -> MemorySummary {
        let items = self.load_items();
        let total = items.len();
        let invalidated = items.iter().filter(|i| i.invalid_at.is_some()).count();
        MemorySummary {
            total,
            active: total.saturating_sub(invalidated),
            invalidated,
        }
    }

    /// 轻量会话隔离召回（对齐 `features/memory.js` 会话隔离与二元字组匹配）。
    pub fn recall(&self, query: &str, chat_id: Option<&str>, limit: usize) -> Vec<MemoryFileEntry> {
        let items = self.load_items();
        let q_toks: HashSet<String> = bigram_tokens(query).into_iter().collect();
        let scope = chat_id.unwrap_or("").trim();

        let mut scored: Vec<(f64, MemoryFileEntry)> = items
            .into_iter()
            .filter(|it| it.invalid_at.is_none())
            .filter(|it| {
                let c = it.chat_id.trim();
                if scope.is_empty() || (!c.starts_with("group:") && !c.starts_with("private:")) {
                    true
                } else {
                    c == scope
                }
            })
            .filter_map(|it| {
                if q_toks.is_empty() {
                    return Some((it.importance, it));
                }
                let hay = format!("{} {} {}", it.text, it.tags.join(" "), it.about_name);
                let h_toks: HashSet<String> = bigram_tokens(&hay).into_iter().collect();
                let hits = q_toks.intersection(&h_toks).count();
                if hits == 0 {
                    return None;
                }
                let score = (hits as f64) * (0.6 + 0.8 * it.importance.clamp(0.0, 1.0));
                Some((score, it))
            })
            .collect();

        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.at.cmp(&a.1.at)));
        scored
            .into_iter()
            .take(limit.clamp(1, 20))
            .map(|(_, it)| it)
            .collect()
    }
}

fn bigram_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = text.to_ascii_lowercase();
    let chars: Vec<char> = lower.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_alphanumeric() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            if i - start >= 2 {
                out.push(chars[start..i].iter().collect());
            }
        } else if ('\u{4E00}'..='\u{9FFF}').contains(&chars[i]) {
            let start = i;
            while i < chars.len() && ('\u{4E00}'..='\u{9FFF}').contains(&chars[i]) {
                i += 1;
            }
            let len = i - start;
            if len == 1 {
                out.push(chars[start].to_string());
            } else {
                for j in start..i - 1 {
                    out.push(chars[j..=j + 1].iter().collect());
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

// ────────────────────────── 5. ImageGenClient ──────────────────────────

#[derive(Debug, Clone)]
pub struct ReferenceImageInput {
    pub bytes: Vec<u8>,
    pub filename: String,
    pub mime: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageGenRequest {
    pub prompt: String,
    #[serde(default)]
    pub shape: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub as_gif: bool,
    #[serde(skip)]
    pub reference_images: Vec<ReferenceImageInput>,
}

/// 挂载角色三视图参考时的默认身份锁提示词（允许按场景自由换装与构图，禁止输出三视图排版）。
pub fn default_character_ref_prompt() -> &'static str {
    "Using the exact same character identity from the reference sheet (identical face, eye color/iris details, hair color/gradient/style, iconic hair accessories, and proportions), depict her naturally inside the requested scene. Freely adapt her outfit, pose, expression, and lighting to match the scene prompt. Output ONE single cohesive natural illustration/scene with NO turnaround layout, NO split panels, and NO plain reference-sheet background."
}

/// 从 `aurabot_dir/refs/` 安全加载角色三视图/设定参考图（严格限制位于 `refs/` 目录内 + 魔数 + 8MB 上限，最多 3 张）。
/// 若 `cfg.image_gen.character_ref_images` 为空，自动扫描 `aurabot_dir/refs/` 取前 2 张合法图片。
pub fn load_character_ref_images(
    cfg: &AurabotConfig,
    aurabot_dir: &Path,
) -> Vec<ReferenceImageInput> {
    let refs_dir = aurabot_dir.join("refs");
    let Ok(canon_refs_dir) = fs::canonicalize(&refs_dir) else {
        return Vec::new();
    };

    let mut candidates: Vec<PathBuf> = Vec::new();
    if !cfg.image_gen.character_ref_images.is_empty() {
        for raw in &cfg.image_gen.character_ref_images {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let p = PathBuf::from(trimmed);
            let target = if p.is_absolute() {
                p
            } else {
                let safe_rel = p.components().all(|c| {
                    !matches!(
                        c,
                        Component::ParentDir | Component::Prefix(_) | Component::RootDir
                    )
                });
                if !safe_rel {
                    continue;
                }
                if trimmed.starts_with("refs/") || trimmed.starts_with("refs\\") {
                    aurabot_dir.join(&p)
                } else {
                    refs_dir.join(&p)
                }
            };
            if let Ok(canon) = fs::canonicalize(&target) {
                if canon.starts_with(&canon_refs_dir) && canon.is_file() {
                    candidates.push(canon);
                }
            }
            if candidates.len() >= 3 {
                break;
            }
        }
    } else if let Ok(rd) = fs::read_dir(&canon_refs_dir) {
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        candidates.extend(files.into_iter().take(2));
    }

    let mut out = Vec::new();
    for path in candidates {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.len() == 0 || meta.len() as usize > MAX_SINGLE_IMAGE_BYTES {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Some(fmt) = detect_strict_image_format(&bytes) else {
            continue;
        };
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("ref.{}", fmt.ext));
        out.push(ReferenceImageInput {
            bytes,
            filename,
            mime: fmt.mime.to_string(),
        });
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnRefImageInfo {
    pub index: usize,
    pub token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// 将本回合入站图片（最多前 4 张）缓存到 `aurabot_dir/cache/turn-refs/<token>.<ext>`，
/// 并自动清理超过 30 分钟的过期缓存；返回仅含安全 token 的元数据供 Core 传递给 `qq_draw_image`。
pub fn persist_turn_ref_images(
    aurabot_dir: &Path,
    encoded_images: &[EncodedTurnImage],
    now_ms: u64,
) -> Vec<TurnRefImageInfo> {
    if encoded_images.is_empty() {
        return Vec::new();
    }
    let dir = aurabot_dir.join("cache").join("turn-refs");
    if fs::create_dir_all(&dir).is_err() {
        return Vec::new();
    }

    // 轻量清理 30 分钟前的旧缓存文件，防止磁盘膨胀
    if let Ok(rd) = fs::read_dir(&dir) {
        let cutoff = std::time::SystemTime::now().checked_sub(Duration::from_secs(30 * 60));
        if let Some(cut) = cutoff {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_file() {
                    if let Ok(meta) = ent.metadata() {
                        if let Ok(mtime) = meta.modified() {
                            if mtime < cut {
                                let _ = fs::remove_file(&p);
                            }
                        }
                    }
                }
            }
        }
    }

    let mut out = Vec::new();
    let salt = uuid::Uuid::new_v4().simple().to_string();
    let salt_short = &salt[..8];
    for (idx, img) in encoded_images.iter().take(4).enumerate() {
        let Ok(bytes) = B64.decode(img.data.trim()) else {
            continue;
        };
        if bytes.is_empty() || bytes.len() > MAX_SINGLE_IMAGE_BYTES {
            continue;
        }
        let Some(fmt) = detect_strict_image_format(&bytes) else {
            continue;
        };
        let token = format!("tr_{now_ms}_{salt_short}_{idx}");
        let file_path = dir.join(format!("{token}.{}", fmt.ext));
        if fs::write(&file_path, &bytes).is_ok() {
            out.push(TurnRefImageInfo {
                index: idx,
                token,
                label: img.name.clone(),
            });
        }
    }
    out
}

/// 轻量校验指定 `token` 对应的回合参考图文件是否仍在 `aurabot_dir/cache/turn-refs/<token>.<ext>` 磁盘上存在（零路径穿越）。
pub fn turn_ref_image_exists(aurabot_dir: &Path, token: &str) -> bool {
    let tok = token.trim();
    if tok.len() < 8
        || tok.len() > 64
        || !tok
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return false;
    }
    let dir = aurabot_dir.join("cache").join("turn-refs");
    let Ok(canon_dir) = fs::canonicalize(&dir) else {
        return false;
    };
    for ext in ["png", "jpg", "webp", "gif"] {
        let cand = dir.join(format!("{tok}.{ext}"));
        if !cand.is_file() {
            continue;
        }
        if let Ok(canon) = fs::canonicalize(&cand) {
            if canon.starts_with(&canon_dir) {
                if let Ok(meta) = fs::metadata(&canon) {
                    if meta.len() > 0 && (meta.len() as usize) <= MAX_SINGLE_IMAGE_BYTES {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// 严格按白名单 token 从 `aurabot_dir/cache/turn-refs/` 读取本回合入站参考图（零路径穿越）。
pub fn load_turn_ref_image_by_token(
    aurabot_dir: &Path,
    token: &str,
) -> Option<ReferenceImageInput> {
    let tok = token.trim();
    if tok.len() < 8
        || tok.len() > 64
        || !tok
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return None;
    }
    let dir = aurabot_dir.join("cache").join("turn-refs");
    let canon_dir = fs::canonicalize(&dir).ok()?;
    for ext in ["png", "jpg", "webp", "gif"] {
        let cand = dir.join(format!("{tok}.{ext}"));
        if !cand.is_file() {
            continue;
        }
        let canon = fs::canonicalize(&cand).ok()?;
        if !canon.starts_with(&canon_dir) {
            continue;
        }
        let meta = fs::metadata(&canon).ok()?;
        if meta.len() == 0 || meta.len() as usize > MAX_SINGLE_IMAGE_BYTES {
            continue;
        }
        let bytes = fs::read(&canon).ok()?;
        let fmt = detect_strict_image_format(&bytes)?;
        return Some(ReferenceImageInput {
            bytes,
            filename: format!("{tok}.{}", fmt.ext),
            mime: fmt.mime.to_string(),
        });
    }
    None
}

/// 零外部依赖构造 RFC 2046 `multipart/form-data` 请求体，用于 OpenAI 兼容 `/v1/images/edits` 图生图接口。
pub fn build_multipart_image_edit_body(
    boundary: &str,
    model: &str,
    prompt: &str,
    size: &str,
    as_gif: bool,
    refs: &[ReferenceImageInput],
) -> Vec<u8> {
    let mut body: Vec<u8> =
        Vec::with_capacity(refs.iter().map(|r| r.bytes.len()).sum::<usize>() + prompt.len() + 1024);
    let push_text = |buf: &mut Vec<u8>, name: &str, val: &str| {
        buf.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        buf.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
        );
        buf.extend_from_slice(val.as_bytes());
        buf.extend_from_slice(b"\r\n");
    };

    push_text(&mut body, "model", model);
    push_text(&mut body, "prompt", prompt);
    push_text(&mut body, "size", size);
    push_text(&mut body, "n", "1");
    if as_gif {
        push_text(&mut body, "output_format", "gif");
    }

    let field_name = if refs.len() <= 1 { "image" } else { "image[]" };
    for (idx, img) in refs.iter().enumerate() {
        let safe_name: String = img
            .filename
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            .collect();
        let fname = if safe_name.is_empty() {
            format!("ref_{idx}.png")
        } else {
            safe_name
        };
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"{field_name}\"; filename=\"{fname}\"\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(format!("Content-Type: {}\r\n\r\n", img.mime).as_bytes());
        body.extend_from_slice(&img.bytes);
        body.extend_from_slice(b"\r\n");
    }

    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageGenOutput {
    pub bytes: Vec<u8>,
    pub ext: String,
    pub size: String,
    pub model: String,
}

/// 计算 2K/4K 及标准宽高比生图尺寸（对齐 `gpt-image-2.6-sunburst` 与 `shape` 选项）。
pub fn resolve_image_size(base_size: &str, shape: Option<&str>) -> String {
    let sh = shape.unwrap_or("").trim().to_ascii_lowercase();
    let s_low = base_size.trim().to_ascii_lowercase();
    let tier = if s_low == "4k" || s_low.contains("4096") || s_low.contains("3840") {
        4096u32
    } else if s_low == "2k" || s_low.contains("2048") || s_low.contains("2560") {
        2048u32
    } else {
        1024u32
    };

    match sh.as_str() {
        "square" | "1:1" => format!("{tier}x{tier}"),
        "portrait" | "3:4" => match tier {
            4096 => "3072x4096".to_string(),
            2048 => "1536x2048".to_string(),
            _ => "1024x1536".to_string(),
        },
        "landscape" | "4:3" => match tier {
            4096 => "4096x3072".to_string(),
            2048 => "2048x1536".to_string(),
            _ => "1536x1024".to_string(),
        },
        "wide" | "16:9" => match tier {
            4096 => "3840x2160".to_string(),
            2048 => "2560x1440".to_string(),
            _ => "1792x1024".to_string(),
        },
        _ => {
            if base_size.contains('x') {
                base_size.trim().to_string()
            } else {
                format!("{tier}x{tier}")
            }
        }
    }
}

/// 从 `imageGen.models` 池里随机挑一个模型；池为空时回落到 `imageGen.model`，再回落到默认模型。
fn pick_image_model(ig: &crate::config::ImageGenConfig) -> String {
    let candidates: Vec<&str> = ig
        .models
        .iter()
        .map(|m| m.trim())
        .filter(|m| !m.is_empty())
        .collect();
    if !candidates.is_empty() {
        let bytes = uuid::Uuid::new_v4().into_bytes();
        let idx = (u16::from_le_bytes([bytes[0], bytes[1]]) as usize) % candidates.len();
        return candidates[idx].to_string();
    }
    if !ig.model.trim().is_empty() {
        return ig.model.trim().to_string();
    }
    "gpt-image-2.6-sunburst-4k".to_string()
}

/// OpenAI 兼容生图客户端（零硬编码密钥，支持多模型池 / `output_format: "gif"`）。
#[derive(Debug, Clone)]
pub struct ImageGenClient {
    http: reqwest::Client,
}

impl Default for ImageGenClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageGenClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { http }
    }

    /// 运行时读取生图 API Key：`cfg.image_gen.api_key` -> 环境变量 -> 私有密钥文件 -> `aurabot_dir/local/.ssll-api-key`。
    pub fn resolve_api_key(cfg: &AurabotConfig) -> Option<String> {
        Self::resolve_api_key_in_dir(cfg, None)
    }

    /// 运行时读取生图 API Key（支持相对 `aurabot_dir` 解析私有密钥文件与自动发现 `local/.ssll-api-key`）。
    pub fn resolve_api_key_in_dir(
        cfg: &AurabotConfig,
        aurabot_dir: Option<&Path>,
    ) -> Option<String> {
        fn read_first_line_secret(path: &Path) -> Option<String> {
            let raw = fs::read_to_string(path).ok()?;
            let trimmed = raw.trim_start_matches('\u{FEFF}').trim();
            let first = trimmed.lines().next().unwrap_or("").trim();
            if first.is_empty() {
                None
            } else {
                Some(first.to_string())
            }
        }

        let inline = cfg.image_gen.api_key.trim();
        if !inline.is_empty() {
            return Some(inline.to_string());
        }
        for env_name in ["AURABOT_IMAGE_API_KEY", "OPENAI_API_KEY"] {
            if let Ok(v) = std::env::var(env_name) {
                let t = v.trim();
                if !t.is_empty() {
                    return Some(t.to_string());
                }
            }
        }
        let key_file = cfg
            .extra
            .get("imageGenKeyFile")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .or_else(|| std::env::var("AURABOT_IMAGE_KEY_FILE").ok());
        if let Some(kf) = key_file {
            let trimmed = kf.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                let resolved = if p.is_absolute() {
                    Some(p)
                } else if let Some(base) = aurabot_dir {
                    let safe_rel = p.components().all(|c| {
                        !matches!(
                            c,
                            Component::ParentDir | Component::Prefix(_) | Component::RootDir
                        )
                    });
                    safe_rel.then(|| base.join(&p))
                } else {
                    Some(p)
                };
                if let Some(target) = resolved {
                    if let Some(secret) = read_first_line_secret(&target) {
                        return Some(secret);
                    }
                }
            }
        }
        if let Some(base) = aurabot_dir {
            for rel in ["local/.ssll-api-key", "local/.image-api-key"] {
                if let Some(secret) = read_first_line_secret(&base.join(rel)) {
                    return Some(secret);
                }
            }
        }
        None
    }

    /// 调用 OpenAI 兼容 `/v1/images/generations` 生成图片字节流。
    pub async fn generate(
        &self,
        cfg: &AurabotConfig,
        req: &ImageGenRequest,
    ) -> Result<ImageGenOutput, String> {
        self.generate_in_dir(cfg, req, None).await
    }

    /// 调用 OpenAI 兼容 `/v1/images/generations` 生成图片字节流（支持从 `aurabot_dir/local/.ssll-api-key` 自动解析密钥）。
    pub async fn generate_in_dir(
        &self,
        cfg: &AurabotConfig,
        req: &ImageGenRequest,
        aurabot_dir: Option<&Path>,
    ) -> Result<ImageGenOutput, String> {
        let ig = &cfg.image_gen;
        if !ig.enabled {
            return Err("生图功能未启用".to_string());
        }
        let base = ig.base_url.trim().trim_end_matches('/');
        if base.is_empty() {
            return Err("未配置 imageGen.baseUrl".to_string());
        }
        let use_img2img = ig.img2img && !req.reference_images.is_empty();
        let endpoint = if use_img2img {
            if base.ends_with("/images/edits") {
                base.to_string()
            } else if base.ends_with("/images/generations") {
                format!(
                    "{}/images/edits",
                    base.trim_end_matches("/images/generations")
                )
            } else if base.ends_with("/v1") {
                format!("{base}/images/edits")
            } else {
                format!("{base}/v1/images/edits")
            }
        } else if base.ends_with("/images/generations") {
            base.to_string()
        } else if base.ends_with("/v1") {
            format!("{base}/images/generations")
        } else {
            format!("{base}/v1/images/generations")
        };

        let model = pick_image_model(ig);
        let full_prompt = if ig.style_prompt.trim().is_empty() {
            req.prompt.trim().to_string()
        } else {
            format!("{}，{}", ig.style_prompt.trim(), req.prompt.trim())
        };
        let size = req
            .size
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                resolve_image_size(&ig.size, req.shape.as_deref().or(Some(ig.shape.as_str())))
            });

        let api_key = Self::resolve_api_key_in_dir(cfg, aurabot_dir);
        let mut builder = if use_img2img {
            let boundary = format!("----AgentSoulImgEditBoundary{}", now_millis());
            let mp_body = build_multipart_image_edit_body(
                &boundary,
                &model,
                &full_prompt,
                &size,
                req.as_gif,
                &req.reference_images,
            );
            self.http
                .post(&endpoint)
                .header(
                    "Content-Type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(mp_body)
        } else {
            let mut payload = json!({
                "model": model,
                "prompt": full_prompt,
                "size": size,
                "n": 1,
            });
            if req.as_gif {
                payload["output_format"] = json!("gif");
            }
            self.http.post(&endpoint).json(&payload)
        };
        if let Some(ref key) = api_key {
            builder = builder.header("Authorization", format!("Bearer {key}"));
        }

        let key_slice: Vec<&str> = api_key.as_deref().into_iter().collect();
        let resp = builder
            .send()
            .await
            .map_err(|e| redact_secrets(&format!("生图请求失败: {e}"), &key_slice))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| redact_secrets(&format!("读取生图响应失败: {e}"), &key_slice))?;
        if !status.is_success() {
            return Err(redact_secrets(
                &format!(
                    "生图接口返回 HTTP {}: {}",
                    status.as_u16(),
                    &text[..text.len().min(300)]
                ),
                &key_slice,
            ));
        }

        let json_body: Value =
            serde_json::from_str(&text).map_err(|e| format!("解析生图 JSON 失败: {e}"))?;
        let first = json_body
            .get("data")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .ok_or_else(|| "生图接口响应缺少 data[0]".to_string())?;

        let bytes =
            if let Some(b64) = first.get("b64_json").and_then(Value::as_str) {
                let clean = b64
                    .split_once("base64,")
                    .map(|(_, rhs)| rhs)
                    .unwrap_or(b64)
                    .trim();
                B64.decode(clean)
                    .map_err(|e| format!("解码 b64_json 失败: {e}"))?
            } else if let Some(url) = first.get("url").and_then(Value::as_str) {
                let dl =
                    self.http.get(url).send().await.map_err(|e| {
                        redact_secrets(&format!("下载生图 URL 失败: {e}"), &key_slice)
                    })?;
                if !dl.status().is_success() {
                    return Err(format!(
                        "下载生图 URL 失败（HTTP {}）",
                        dl.status().as_u16()
                    ));
                }
                dl.bytes()
                    .await
                    .map_err(|e| format!("读取生图字节流失败: {e}"))?
                    .to_vec()
            } else {
                return Err("生图接口既未返回 b64_json 也未返回 url".to_string());
            };

        let fmt = detect_image_format(&bytes);
        Ok(ImageGenOutput {
            bytes,
            ext: fmt.ext.to_string(),
            size,
            model,
        })
    }

    /// 完整生图 + 权限冷却校验 + `PaintingStore` 落盘 + `send_image_buffer`（`>1MB file:///`）管线。
    #[allow(clippy::too_many_arguments)]
    pub async fn generate_and_send<F, Fut>(
        &self,
        cfg: &AurabotConfig,
        chat: &ChatTarget,
        turn_has_owner: bool,
        req: &ImageGenRequest,
        cooldown: &GroupDrawCooldownGuard,
        paintings: &PaintingStore,
        now_ms: u64,
        send_segments: F,
    ) -> Result<PathBuf, String>
    where
        F: FnMut(&str, Vec<OneBotSegment>, &str) -> Fut,
        Fut: Future<Output = bool>,
    {
        let perm = cooldown.check_draw_permission(cfg, chat, turn_has_owner, now_ms);
        if !perm.allowed {
            return Err(perm.message);
        }

        let output = self.generate(cfg, req).await?;
        let saved_path = paintings
            .save_painting(&output.bytes, &req.prompt)
            .map_err(|e| format!("保存画作失败: {e}"))?;

        let label = format!("[生图] {}", req.prompt.chars().take(40).collect::<String>());
        let sent = send_image_buffer(
            &chat.chat_id,
            &output.bytes,
            Some(&saved_path),
            &label,
            send_segments,
        )
        .await;
        if !sent {
            return Err("图片已生成落盘，但通过 OneBot 发送失败".to_string());
        }

        cooldown.record_non_owner_draw(chat, perm.is_owner_turn, now_ms);
        Ok(saved_path)
    }
}

// ────────────────────────── 7. BiliShareScheduler ──────────────────────────

/// 返回当前本机时区的 `YYYY-MM-DD` 日期键。
pub fn current_local_day_key() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// 生成 `[0.0, 1.0)` 区间内的伪随机均匀浮点数（零外部 crate 依赖）。
pub fn random_unit_f64() -> f64 {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};

    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(now_millis());
    let v = hasher.finish();
    ((v >> 11) as f64) / ((1u64 << 53) as f64)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BiliVideoItem {
    pub bvid: String,
    pub title: String,
    pub author: String,
    pub views: u64,
    pub pubdate_sec: u64,
    pub desc: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BiliShareHistoryFile {
    pub items: BTreeMap<String, u64>,
}

/// 已分享 B 站视频去重账本（落盘 `<aurabotDir>/bili-share-history.json`）。
pub struct BiliShareHistory {
    path: PathBuf,
    data: BiliShareHistoryFile,
}

impl BiliShareHistory {
    pub fn load(aurabot_dir: &Path) -> Self {
        let path = aurabot_dir.join("bili-share-history.json");
        let data = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| {
                serde_json::from_str::<BiliShareHistoryFile>(raw.trim_start_matches('\u{FEFF}'))
                    .ok()
            })
            .unwrap_or_default();
        Self { path, data }
    }

    pub fn is_recently_shared(&self, bvid: &str, avoid_days: u32, now_ms: u64) -> bool {
        if avoid_days == 0 {
            return false;
        }
        let Some(&shared_at) = self.data.items.get(bvid.trim()) else {
            return false;
        };
        let window_ms = (avoid_days as u64).saturating_mul(86_400_000);
        now_ms.saturating_sub(shared_at) < window_ms
    }

    pub fn record_shared(&mut self, bvid: &str, avoid_days: u32, now_ms: u64) {
        let key = bvid.trim();
        if !key.is_empty() {
            self.data.items.insert(key.to_string(), now_ms);
        }
        let keep_days = avoid_days.max(7) as u64;
        let cutoff = now_ms.saturating_sub(keep_days.saturating_mul(86_400_000));
        self.data.items.retain(|_, ts| *ts >= cutoff);
    }

    pub fn save(&self) -> Result<(), std::io::Error> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(&self.data)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, format!("{body}\n"))?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BiliShareTarget {
    OwnerPrivate,
    Group(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BiliShareDecision {
    Skip(&'static str),
    Trigger(BiliShareTarget),
}

/// B 站热门刷视频与按权重分享调度器内存态。
#[derive(Debug, Clone, Default)]
pub struct BiliShareSchedulerState {
    pub day_key: String,
    pub today_shares: u32,
    pub next_check_at_ms: u64,
}

impl BiliShareSchedulerState {
    pub fn new() -> Self {
        Self::default()
    }

    fn sync_day(&mut self, day_key: &str) {
        if self.day_key != day_key {
            self.day_key = day_key.to_string();
            self.today_shares = 0;
        }
    }

    fn sample_interval_ms(min_minutes: u32, max_minutes: u32, roll_interval: f64) -> u64 {
        let min_m = min_minutes.max(5) as u64;
        let max_m = (max_minutes as u64).max(min_m);
        let span = max_m.saturating_sub(min_m);
        let r = if roll_interval.is_finite() {
            roll_interval.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let picked_m = min_m + ((span as f64) * r).round() as u64;
        picked_m.saturating_mul(60_000)
    }

    /// 按 `share_weight_group : share_weight_private` 权重从可用目标（主人私聊 / 指定群）中抽取本次分享目标。
    pub fn pick_share_target(
        cfg: &AurabotConfig,
        roll_target: f64,
        roll_group: f64,
    ) -> Option<BiliShareTarget> {
        let can_private = cfg.bili.share_to_owner && !cfg.owner_qq.trim().is_empty();
        let valid_groups: Vec<String> = cfg
            .bili
            .share_groups
            .iter()
            .map(|g| g.trim().to_string())
            .filter(|g| !g.is_empty())
            .collect();
        let can_group = !valid_groups.is_empty();

        if !can_private && !can_group {
            return None;
        }
        if can_private && !can_group {
            return Some(BiliShareTarget::OwnerPrivate);
        }
        if !can_private && can_group {
            let idx = ((roll_group.clamp(0.0, 0.999999) * valid_groups.len() as f64) as usize)
                .min(valid_groups.len() - 1);
            return Some(BiliShareTarget::Group(valid_groups[idx].clone()));
        }

        let w_priv = cfg.bili.share_weight_private as u64;
        let w_grp = cfg.bili.share_weight_group as u64;
        let total = w_priv + w_grp;
        if total == 0 {
            return Some(BiliShareTarget::OwnerPrivate);
        }
        let r = roll_target.clamp(0.0, 0.999999) * (total as f64);
        if r < (w_priv as f64) {
            Some(BiliShareTarget::OwnerPrivate)
        } else {
            let idx = ((roll_group.clamp(0.0, 0.999999) * valid_groups.len() as f64) as usize)
                .min(valid_groups.len() - 1);
            Some(BiliShareTarget::Group(valid_groups[idx].clone()))
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_tick(
        &mut self,
        cfg: &AurabotConfig,
        now_ms: u64,
        day_key: &str,
        roll_interval: f64,
        roll_target: f64,
        roll_group: f64,
    ) -> BiliShareDecision {
        self.sync_day(day_key);

        if !cfg.enabled || !cfg.bili.enabled || !cfg.bili.auto_browse {
            return BiliShareDecision::Skip("disabled");
        }
        if cfg.bili.max_shares_per_day == 0 {
            return BiliShareDecision::Skip("share_disabled_by_zero_limit");
        }

        // 首启先等一个最短间隔，避免每次重启立即发视频刷屏
        if self.next_check_at_ms == 0 {
            let init_wait =
                (cfg.bili.share_interval_min_minutes.max(5) as u64).saturating_mul(60_000);
            self.next_check_at_ms = now_ms.saturating_add(init_wait);
            return BiliShareDecision::Skip("initialized_window");
        }

        if now_ms < self.next_check_at_ms {
            return BiliShareDecision::Skip("interval_not_elapsed");
        }

        if self.today_shares >= cfg.bili.max_shares_per_day {
            return BiliShareDecision::Skip("daily_share_limit_reached");
        }

        let Some(target) = Self::pick_share_target(cfg, roll_target, roll_group) else {
            return BiliShareDecision::Skip("no_share_target");
        };

        let next_gap = Self::sample_interval_ms(
            cfg.bili.share_interval_min_minutes,
            cfg.bili.share_interval_max_minutes,
            roll_interval,
        );
        self.next_check_at_ms = now_ms.saturating_add(next_gap);
        BiliShareDecision::Trigger(target)
    }

    pub fn record_shared(&mut self, day_key: &str) {
        self.sync_day(day_key);
        self.today_shares = self.today_shares.saturating_add(1);
    }

    pub fn build_share_prompt(
        video: &BiliVideoItem,
        target: &BiliShareTarget,
        cfg: &AurabotConfig,
    ) -> String {
        let title: String = video.title.chars().take(60).collect();
        let desc: String = video.desc.chars().take(120).collect();
        let views_str = if video.views >= 10_000 {
            format!("{:.1}万", video.views as f64 / 10_000.0)
        } else {
            video.views.to_string()
        };
        let at_hint = match target {
            BiliShareTarget::Group(_)
                if cfg.bili.share_at_owner && !cfg.owner_qq.trim().is_empty() =>
            {
                format!(
                    "这是发到群里的分享，请在开头带上 <at:{}> 顺手叫一下主人一起看。",
                    cfg.owner_qq.trim()
                )
            }
            BiliShareTarget::Group(_) => "这是发到群里的日常安利分享。".to_string(),
            BiliShareTarget::OwnerPrivate => "这是私聊分享给主人的视频。".to_string(),
        };
        format!(
            "[系统 B 站刷视频分享提示] 你刚刚刷 B 站时看到一个挺有意思的热门视频：\n标题：{title}\nUP主：{}\n播放量：{views_str}\n简介：{desc}\n链接：{}\n{at_hint}请用符合你人设的自然口吻安利给对方（简短 1~2 句并务必附上上面的完整链接，不要提及本条系统提示）。",
            video.author, video.url
        )
    }
}

/// 从 B 站公开热门榜拉取并筛选一条未在去重窗口内分享过的高播放视频。
pub async fn fetch_bilibili_popular_video(
    min_views: u64,
    max_age_days: u32,
    avoid_days: u32,
    history: &BiliShareHistory,
    now_ms: u64,
) -> Result<Option<BiliVideoItem>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36")
        .build()
        .map_err(|e| format!("构造 B 站 HTTP 客户端失败: {e}"))?;

    let mut last_err = String::new();
    let mut body_opt: Option<Value> = None;
    const MAX_ATTEMPTS: usize = 3;
    for attempt in 1..=MAX_ATTEMPTS {
        let res = client
            .get("https://api.bilibili.com/x/web-interface/popular?ps=20&pn=1")
            .header("Referer", "https://www.bilibili.com/")
            .send()
            .await;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
                Ok(parsed) => {
                    body_opt = Some(parsed);
                    break;
                }
                Err(e) => {
                    last_err = format!("解析 B 站热门响应失败: {e}");
                }
            },
            Ok(resp) => {
                last_err = format!("B 站热门接口返回 HTTP {}", resp.status());
            }
            Err(e) => {
                last_err = format!("请求 B 站热门接口失败: {e}");
            }
        }
        if attempt < MAX_ATTEMPTS {
            tokio::time::sleep(std::time::Duration::from_secs((attempt as u64) * 2)).await;
        }
    }
    let body = body_opt.ok_or(last_err)?;
    let list = body
        .pointer("/data/list")
        .and_then(Value::as_array)
        .ok_or_else(|| "B 站热门响应缺少 data.list".to_string())?;

    let now_sec = now_ms / 1000;
    let max_age_sec = (max_age_days as u64).saturating_mul(86_400);

    for item in list {
        let bvid = item
            .get("bvid")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if bvid.is_empty() || history.is_recently_shared(&bvid, avoid_days, now_ms) {
            continue;
        }
        let views = item
            .pointer("/stat/view")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if views < min_views {
            continue;
        }
        let pubdate_sec = item.get("pubdate").and_then(Value::as_u64).unwrap_or(0);
        if max_age_sec > 0 && pubdate_sec > 0 && now_sec.saturating_sub(pubdate_sec) > max_age_sec {
            continue;
        }
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }
        let author = item
            .pointer("/owner/name")
            .and_then(Value::as_str)
            .unwrap_or("未知UP主")
            .trim()
            .to_string();
        let desc = item
            .get("desc")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        return Ok(Some(BiliVideoItem {
            url: format!("https://www.bilibili.com/video/{bvid}"),
            bvid,
            title,
            author,
            views,
            pubdate_sec,
            desc,
        }));
    }
    Ok(None)
}
