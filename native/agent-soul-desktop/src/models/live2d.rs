// Auto-split domain module from models.rs — live2d
#![allow(unused_imports, dead_code)]
use super::*;
use super::core::*;
use super::team::*;


/// Wave 10 P1 #18：Live2D 与桌宠统一配置 DTO（对齐 `GET / PUT /api/live2d/config`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live2dPetInteractionConfig {
    #[serde(default)]
    pub gaze_follow: Option<bool>,
    #[serde(default)]
    pub mouse_interact: Option<bool>,
    #[serde(default)]
    pub pixel_click_through: Option<bool>,
    #[serde(default)]
    pub fullscreen_auto_hide: Option<bool>,
    #[serde(default)]
    pub fullscreen_policy: Option<String>,
    #[serde(default)]
    pub boss_key: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live2dPetPowerConfig {
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub idle_sleep_sec: Option<u64>,
    #[serde(default)]
    pub vram_budget_mb: Option<u32>,
    #[serde(default)]
    pub texture_quality: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live2dPetConfigDto {
    #[serde(default)]
    pub schema: Option<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub active_model_id: Option<String>,
    #[serde(default)]
    pub carrier: Option<String>,
    #[serde(default)]
    pub interaction: Live2dPetInteractionConfig,
    #[serde(default)]
    pub power: Live2dPetPowerConfig,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live2dPetConfigResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub schema: Option<String>,
    #[serde(default)]
    pub config: Option<Live2dPetConfigDto>,
    #[serde(default)]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvatarInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub preview_url: Option<String>,
    #[serde(default)]
    pub model3_url: Option<String>,
    #[serde(default)]
    pub layers: BTreeMap<String, String>,
    #[serde(default)]
    pub rig: Option<Value>,
    #[serde(default)]
    pub palette: Option<Value>,
    #[serde(default)]
    pub created_at: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvatarsListResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub active_id: String,
    #[serde(default)]
    pub stage_mode: String,
    #[serde(default)]
    pub avatars: Vec<AvatarInfo>,
    #[serde(default)]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSyncedAvatarInfo {
    #[serde(default)]
    pub synced: bool,
    #[serde(default)]
    pub avatar_id: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicroRigValidateResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub format_version: u32,
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub crc_verified: bool,
    #[serde(default)]
    pub blob_count: usize,
    #[serde(default)]
    pub pose_count: usize,
    #[serde(default)]
    pub poses: Vec<String>,
    #[serde(default)]
    pub transition_clip_count: usize,
    #[serde(default)]
    pub privacy_clean: bool,
    #[serde(default)]
    pub requires_external_hosting: bool,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}
