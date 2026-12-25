//! Asset catalog manifest absorbing `DesktopCanvas-3.7.0`'s 10-slot semantic
//! palette contract, 5-slot decor texture contract (`scene/stamp/paper/frame/rule`),
//! declarative card module registry, and 5 ION silent event sound slots.

use crate::oklch::Rgba8;
use crate::theme::{ColorMode, DesktopCanvasPalette, ThemeArchetype};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The exact 10 semantic palette slot names from `DesktopCanvas-3.7.0/app/skins/*.json`.
pub const DESKTOP_CANVAS_PALETTE_SLOTS: [&str; 10] = [
    "paper", "text", "muted", "accent", "onAccent", "soft", "line", "warm", "mark", "overlay",
];

/// The exact 5 decor texture slot names from `DesktopCanvas-3.7.0/app/themes.py` `ROLES`.
pub const DESKTOP_CANVAS_DECOR_ROLES: [&str; 5] = ["scene", "stamp", "paper", "frame", "rule"];

/// One of the 5 DesktopCanvas decor texture roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecorRole {
    Scene,
    Stamp,
    Paper,
    Frame,
    Rule,
}

impl DecorRole {
    pub const ALL: [DecorRole; 5] = [
        DecorRole::Scene,
        DecorRole::Stamp,
        DecorRole::Paper,
        DecorRole::Frame,
        DecorRole::Rule,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            DecorRole::Scene => "scene",
            DecorRole::Stamp => "stamp",
            DecorRole::Paper => "paper",
            DecorRole::Frame => "frame",
            DecorRole::Rule => "rule",
        }
    }
}

/// Reference to a local relative asset file (never an absolute host path).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetRef {
    pub path: String,
    pub role: DecorRole,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
}

/// DesktopCanvas-3.7.0 5-slot decor texture contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecorSlots {
    pub scene: AssetRef,
    pub stamp: AssetRef,
    pub paper: AssetRef,
    pub frame: AssetRef,
    pub rule: AssetRef,
}

impl DecorSlots {
    pub fn for_theme_id(theme_id: &str) -> Self {
        let mk = |role: DecorRole| AssetRef {
            path: format!("themes/{theme_id}/{}.png", role.as_str()),
            role,
            sha256: None,
            license: Some("project-internal".to_string()),
            source_url: None,
            author: None,
        };
        Self {
            scene: mk(DecorRole::Scene),
            stamp: mk(DecorRole::Stamp),
            paper: mk(DecorRole::Paper),
            frame: mk(DecorRole::Frame),
            rule: mk(DecorRole::Rule),
        }
    }

    pub fn all_refs(&self) -> [&AssetRef; 5] {
        [&self.scene, &self.stamp, &self.paper, &self.frame, &self.rule]
    }
}

/// Five silent-by-default ION WAV event sound slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventSoundRole {
    EchoHit,
    MemoryWrite,
    SoftReminder,
    StageComplete,
    TaskDelivered,
}

impl EventSoundRole {
    pub const ALL: [EventSoundRole; 5] = [
        EventSoundRole::EchoHit,
        EventSoundRole::MemoryWrite,
        EventSoundRole::SoftReminder,
        EventSoundRole::StageComplete,
        EventSoundRole::TaskDelivered,
    ];

    pub const fn asset_path(self) -> &'static str {
        match self {
            EventSoundRole::EchoHit => "ion/sounds/echo_hit.wav",
            EventSoundRole::MemoryWrite => "ion/sounds/memory_write.wav",
            EventSoundRole::SoftReminder => "ion/sounds/soft_reminder.wav",
            EventSoundRole::StageComplete => "ion/sounds/stage_complete.wav",
            EventSoundRole::TaskDelivered => "ion/sounds/task_delivered.wav",
        }
    }
}

/// Declarative card module descriptor absorbed from `DesktopCanvas-3.7.0/app/modules/*.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleCardSpec {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub description: String,
}

/// One registered theme entry in the asset manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeManifestEntry {
    pub id: String,
    pub label: String,
    pub mode: ColorMode,
    pub archetype: ThemeArchetype,
    pub palette: DesktopCanvasPalette,
    pub decor: DecorSlots,
}

/// Root asset catalog manifest (`manifest.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetManifest {
    pub schema_version: String,
    pub themes: Vec<ThemeManifestEntry>,
    pub modules: Vec<ModuleCardSpec>,
    pub event_sounds: Vec<EventSoundRole>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    EmptyThemeId,
    AbsoluteAssetPath(String),
    InvalidHexColor { theme: String, slot: String, value: String },
    RoleMismatch { theme: String, expected: DecorRole, actual: DecorRole },
    DuplicateThemeId(String),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::EmptyThemeId => f.write_str("theme id must not be empty"),
            ManifestError::AbsoluteAssetPath(p) => {
                write!(f, "absolute host path forbidden in asset manifest: {p}")
            }
            ManifestError::InvalidHexColor { theme, slot, value } => {
                write!(f, "theme `{theme}` slot `{slot}` has invalid hex color `{value}`")
            }
            ManifestError::RoleMismatch {
                theme,
                expected,
                actual,
            } => write!(
                f,
                "theme `{theme}` decor role mismatch: expected {}, got {}",
                expected.as_str(),
                actual.as_str()
            ),
            ManifestError::DuplicateThemeId(id) => write!(f, "duplicate theme id: {id}"),
        }
    }
}

impl std::error::Error for ManifestError {}

impl AssetManifest {
    /// Validate palette slots, relative asset paths, decor role alignment, and uniqueness.
    pub fn validate(&self) -> Result<(), ManifestError> {
        let mut seen = std::collections::BTreeSet::new();
        for t in &self.themes {
            if t.id.trim().is_empty() {
                return Err(ManifestError::EmptyThemeId);
            }
            if !seen.insert(t.id.as_str()) {
                return Err(ManifestError::DuplicateThemeId(t.id.clone()));
            }

            let palette_checks: [(&str, &str); 10] = [
                ("paper", &t.palette.paper),
                ("text", &t.palette.text),
                ("muted", &t.palette.muted),
                ("accent", &t.palette.accent),
                ("onAccent", &t.palette.on_accent),
                ("soft", &t.palette.soft),
                ("line", &t.palette.line),
                ("warm", &t.palette.warm),
                ("mark", &t.palette.mark),
                ("overlay", &t.palette.overlay),
            ];
            for (slot, val) in palette_checks {
                if Rgba8::from_hex(val).is_none() {
                    return Err(ManifestError::InvalidHexColor {
                        theme: t.id.clone(),
                        slot: slot.to_string(),
                        value: val.to_string(),
                    });
                }
            }

            for (expected_role, asset) in DecorRole::ALL.into_iter().zip(t.decor.all_refs()) {
                if asset.role != expected_role {
                    return Err(ManifestError::RoleMismatch {
                        theme: t.id.clone(),
                        expected: expected_role,
                        actual: asset.role,
                    });
                }
                if is_forbidden_absolute_path(&asset.path) {
                    return Err(ManifestError::AbsoluteAssetPath(asset.path.clone()));
                }
            }
        }
        Ok(())
    }

    pub fn find_theme(&self, id: &str) -> Option<&ThemeManifestEntry> {
        self.themes.iter().find(|t| t.id == id)
    }
}

pub(crate) fn is_forbidden_absolute_path(path: &str) -> bool {
    let p = path.trim();
    if p.starts_with('/') || p.starts_with('\\') || p.contains("..") {
        return true;
    }
    let bytes = p.as_bytes();
    // Windows drive letter `C:\` or `C:/`
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

/// Canonical asset manifest seeded with the 8 official `DesktopCanvas-3.7.0` themes
/// (`themes.json` + `skins/*.json`) mapped onto the 4 AgentSoul `ThemeArchetype`s.
pub fn default_manifest() -> AssetManifest {
    let themes = vec![
        ThemeManifestEntry {
            id: "selene".to_string(),
            label: "星港".to_string(),
            mode: ColorMode::Dark,
            archetype: ThemeArchetype::AtmosphericGlass,
            palette: DesktopCanvasPalette {
                paper: "#111F3C".into(),
                text: "#F4F4F9".into(),
                muted: "#BDCCE2".into(),
                accent: "#F9CD75".into(),
                on_accent: "#1B2338".into(),
                soft: "#263B61".into(),
                line: "#526689".into(),
                warm: "#FFC46C".into(),
                mark: "#394468".into(),
                overlay: "#111F3CEB".into(),
            },
            decor: DecorSlots::for_theme_id("selene"),
        },
        ThemeManifestEntry {
            id: "river".to_string(),
            label: "青岚".to_string(),
            mode: ColorMode::Light,
            archetype: ThemeArchetype::EditorialPaper,
            palette: DesktopCanvasPalette {
                paper: "#F4F8F0".into(),
                text: "#123731".into(),
                muted: "#425D57".into(),
                accent: "#00675F".into(),
                on_accent: "#FFFFFF".into(),
                soft: "#DEEFE6".into(),
                line: "#B0CCC0".into(),
                warm: "#BC5324".into(),
                mark: "#FBEDC2".into(),
                overlay: "#123731DE".into(),
            },
            decor: DecorSlots::for_theme_id("river"),
        },
        ThemeManifestEntry {
            id: "maple".to_string(),
            label: "枫渡".to_string(),
            mode: ColorMode::Light,
            archetype: ThemeArchetype::EditorialPaper,
            palette: DesktopCanvasPalette {
                paper: "#FFF4E0".into(),
                text: "#462821".into(),
                muted: "#704932".into(),
                accent: "#993B21".into(),
                on_accent: "#FFFFFF".into(),
                soft: "#F6E2C5".into(),
                line: "#CFB195".into(),
                warm: "#BC5222".into(),
                mark: "#F9DF98".into(),
                overlay: "#462821DE".into(),
            },
            decor: DecorSlots::for_theme_id("maple"),
        },
        ThemeManifestEntry {
            id: "mori".to_string(),
            label: "苔灯".to_string(),
            mode: ColorMode::Dark,
            archetype: ThemeArchetype::EditorialPaper,
            palette: DesktopCanvasPalette {
                paper: "#102F2C".into(),
                text: "#F7F9E3".into(),
                muted: "#B7D6BF".into(),
                accent: "#F6D26A".into(),
                on_accent: "#233117".into(),
                soft: "#25483D".into(),
                line: "#52725B".into(),
                warm: "#FDB562".into(),
                mark: "#465036".into(),
                overlay: "#102F2CEB".into(),
            },
            decor: DecorSlots::for_theme_id("mori"),
        },
        ThemeManifestEntry {
            id: "soda".to_string(),
            label: "橘子汽水".to_string(),
            mode: ColorMode::Light,
            archetype: ThemeArchetype::IonFrameless,
            palette: DesktopCanvasPalette {
                paper: "#FFF8E9".into(),
                text: "#392813".into(),
                muted: "#6A4A33".into(),
                accent: "#A53812".into(),
                on_accent: "#FFFFFF".into(),
                soft: "#FFE7C1".into(),
                line: "#DFB383".into(),
                warm: "#CC5324".into(),
                mark: "#FFE7A1".into(),
                overlay: "#392813DE".into(),
            },
            decor: DecorSlots::for_theme_id("soda"),
        },
        ThemeManifestEntry {
            id: "pixel".to_string(),
            label: "像素夜航".to_string(),
            mode: ColorMode::Dark,
            archetype: ThemeArchetype::CharacterTactical,
            palette: DesktopCanvasPalette {
                paper: "#171731".into(),
                text: "#F6F4FF".into(),
                muted: "#CECEF5".into(),
                accent: "#7CF4E3".into(),
                on_accent: "#142134".into(),
                soft: "#2C2B59".into(),
                line: "#625F93".into(),
                warm: "#FFACBF".into(),
                mark: "#473762".into(),
                overlay: "#171731EB".into(),
            },
            decor: DecorSlots::for_theme_id("pixel"),
        },
        ThemeManifestEntry {
            id: "bloom".to_string(),
            label: "花信".to_string(),
            mode: ColorMode::Light,
            archetype: ThemeArchetype::IonFrameless,
            palette: DesktopCanvasPalette {
                paper: "#FFF6FA".into(),
                text: "#44263C".into(),
                muted: "#72465A".into(),
                accent: "#9C3361".into(),
                on_accent: "#FFFFFF".into(),
                soft: "#F7DFEB".into(),
                line: "#D6B6C6".into(),
                warm: "#BD4162".into(),
                mark: "#FFDFD5".into(),
                overlay: "#44263CDE".into(),
            },
            decor: DecorSlots::for_theme_id("bloom"),
        },
        ThemeManifestEntry {
            id: "bay".to_string(),
            label: "海盐".to_string(),
            mode: ColorMode::Light,
            archetype: ThemeArchetype::AtmosphericGlass,
            palette: DesktopCanvasPalette {
                paper: "#F2FAFF".into(),
                text: "#0A3455".into(),
                muted: "#355775".into(),
                accent: "#005DAA".into(),
                on_accent: "#FFFFFF".into(),
                soft: "#DCEFFF".into(),
                line: "#ABC8DD".into(),
                warm: "#BD4B23".into(),
                mark: "#FFE1AA".into(),
                overlay: "#0A3455DE".into(),
            },
            decor: DecorSlots::for_theme_id("bay"),
        },
    ];

    let modules = vec![
        ModuleCardSpec {
            id: "status".into(),
            width: 376,
            height: 104,
            description: "状态或进度卡片（value 0..=1，metric 短数值）".into(),
        },
        ModuleCardSpec {
            id: "note".into(),
            width: 360,
            height: 180,
            description: "便签说明卡片".into(),
        },
        ModuleCardSpec {
            id: "compare".into(),
            width: 420,
            height: 160,
            description: "双栏对比卡片".into(),
        },
        ModuleCardSpec {
            id: "reader".into(),
            width: 560,
            height: 360,
            description: "阅读专栏卡片（68ch）".into(),
        },
        ModuleCardSpec {
            id: "rail".into(),
            width: 360,
            height: 64,
            description: "通体状态轨卡片".into(),
        },
    ];

    AssetManifest {
        schema_version: "1.0.0".to_string(),
        themes,
        modules,
        event_sounds: EventSoundRole::ALL.to_vec(),
    }
}
