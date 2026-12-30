//! Program backgrounds. Independent from the Windows WorkerW wallpaper host.
//! Persist catalog keys only, never user-provided URLs, paths or theme content.
use crate::{ion::ION_WALLPAPER_GALLERY, ui_preset::UiPreset, AgentSoulApp};
use egui::{Context, TextureId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(
    tag = "source",
    content = "key",
    rename_all = "kebab-case",
    deny_unknown_fields
)]
pub enum Wallpaper {
    #[default]
    Follow,
    Plain,
    Ion(String),
    P3r(String),
    Local(String),
}
pub type Selections = BTreeMap<String, Wallpaper>;
impl Wallpaper {
    pub fn known(&self) -> bool {
        match self {
            Self::Plain | Self::Follow => true,
            Self::Ion(id) => ION_WALLPAPER_GALLERY.iter().any(|x| x.slug == id.as_str()),
            Self::P3r(id) => {
                !id.is_empty()
                    && id.len() <= 96
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            }
            Self::Local(code) => {
                !code.is_empty() && code.len() <= 10 && code.bytes().all(|c| c.is_ascii_digit())
            }
        }
    }
    pub fn current(map: &Selections, preset: UiPreset) -> Option<&Self> {
        map.get(preset.profile().id).filter(|x| x.known())
    }
}
impl AgentSoulApp {
    pub(crate) fn commit_wallpaper(&mut self, choice: Wallpaper) -> bool {
        let preset = crate::theme::active_ui_preset();
        if self.low_power_lite_mode || !choice.known() || self.theme_center.is_previewing() {
            self.show_toast("请先退出低功耗或主题试穿，再选择独立背景", false);
            return false;
        }
        if let Err(e) = crate::lifecycle::save_wallpaper(&self.prefs_dir, preset, &choice) {
            self.show_toast(format!("未能保存背景 · {e}"), false);
            return false;
        }
        self.theme_center
            .wallpapers
            .insert(preset.profile().id.to_owned(), choice);
        true
    }

    /// None follows the theme. Some(None) suppresses the picture.
    pub(crate) fn pinned_background(
        &mut self,
        ctx: &Context,
        has_actor: bool,
    ) -> Option<Option<(TextureId, [usize; 2])>> {
        let selection = Wallpaper::current(
            &self.theme_center.wallpapers,
            crate::theme::active_ui_preset(),
        )?;
        if matches!(selection, Wallpaper::Follow) {
            return None;
        }
        if self.low_power_lite_mode || matches!(selection, Wallpaper::Plain) {
            return Some(None);
        }
        if has_actor && !self.pure_wallpaper_mode {
            return Some(
                self.live2d_bank
                    .ion_scenery(ctx, true)
                    .map(|h| (h.id(), h.size())),
            );
        }
        match selection {
            Wallpaper::Ion(id) => {
                let i = ION_WALLPAPER_GALLERY
                    .iter()
                    .position(|x| x.slug == id.as_str())?;
                Some(
                    self.v22_tex_cache
                        .load_ion_gallery_backdrop(ctx, &self.v22_assets, i),
                )
            }
            Wallpaper::P3r(id) => {
                let entry = self.p3r_wallpapers.find_by_slug(id)?;
                Some(
                    self.v22_tex_cache
                        .load_p3r_wallpaper_full_with_meta(ctx, entry)
                        .map(|x| (x.tex_id, x.size)),
                )
            }
            Wallpaper::Local(code) => {
                self.ion_oneshot.ensure_custom_loaded(&self.prefs_dir);
                let mut file = self
                    .ion_oneshot
                    .custom_wallpapers
                    .iter()
                    .filter(|x| &x.code == code);
                let item = file.next()?;
                if file.next().is_some() {
                    return None;
                }
                self.v22_tex_cache
                    .load_custom_wallpaper_file(ctx, Path::new(&item.path))
                    .map(Some)
            }
            _ => None,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn one_wallpaper_per_preset_never_accepts_a_path_or_ui_changes() {
        let mut choices = Selections::new();
        let selected = Wallpaper::Ion(ION_WALLPAPER_GALLERY[2].slug.into());
        choices.insert("classic".into(), selected.clone());
        assert_eq!(
            Wallpaper::current(&choices, UiPreset::Classic),
            Some(&selected)
        );
        assert!(Wallpaper::current(&choices, UiPreset::IonStarTide).is_none());
        assert!(!Wallpaper::P3r("../wall".into()).known());
        assert!(!Wallpaper::Local("a.jpg".into()).known());
        assert!(!Wallpaper::Ion("other".into()).known());
        assert!(serde_json::from_value::<Wallpaper>(
            json!({"source":"ion","key":"x","themeId":"a"})
        )
        .is_err());
    }
}
