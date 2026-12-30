//! Layout identity is independent of a theme's palette, artwork and motion.
//! DesktopShellMode is a compatibility field for the two original frame hosts.
use crate::theme::{DesktopShellMode, ThemeId};
pub use crate::ui_preset_data::{Profile, UiPreset};

impl UiPreset {
    pub fn from_host(host: DesktopShellMode) -> Self {
        match host {
            DesktopShellMode::Classic => Self::Classic,
            DesktopShellMode::TideArc => Self::TideArc,
        }
    }

    pub fn resolve(
        saved: Option<&str>,
        legacy: Option<DesktopShellMode>,
        hint: Option<&str>,
        palette: ThemeId,
    ) -> Self {
        // A theme can suggest the very first layout. It cannot replace a
        // saved layout, including a legacy explicit Classic selection.
        saved.and_then(Self::parse)
            .or_else(|| legacy.map(Self::from_host))
            .or_else(|| hint.and_then(Self::parse))
            .unwrap_or(match palette {
                ThemeId::IonTide => Self::DEFAULT,
                ThemeId::TideLetterR2 => Self::TideArc,
                _ => Self::Classic,
            })
    }

    pub fn compatible(id: &str, host: DesktopShellMode) -> Self {
        Self::parse(id).filter(|k| k.profile().host == host)
            .unwrap_or_else(|| Self::from_host(host))
    }

    pub fn alternative(self, remembered: Self) -> Self {
        if self != Self::Classic { return Self::Classic; }
        if remembered == Self::Classic { Self::TideArc } else { remembered }
    }
}

/// Only an actual animation or stream needs rapid frames. A resting reader
/// does not spend an ambient budget merely because the theme is ION.
pub fn repaint_ms(profile: Profile, full_motion: bool, stage: bool, moving: bool) -> Option<u64> {
    if moving { return Some(16); }
    if full_motion && stage && profile.ambient_fps > 0 {
        return Some(1000 / u64::from(profile.ambient_fps));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_native_theme_and_layout_pairs_keep_the_layout() {
        for theme in ThemeId::ALL {
            for preset in UiPreset::ALL {
                let id = preset.profile().id;
                let choice = UiPreset::resolve(Some(id), Some(DesktopShellMode::Classic), Some("tide-arc"), theme);
                assert_eq!(choice, preset, "{theme:?} / {id}");
                assert_eq!(UiPreset::compatible(id, choice.profile().host), choice);
                assert_eq!(repaint_ms(choice.profile(), true, false, false), None);
                assert_eq!(repaint_ms(choice.profile(), false, true, false), None);
                assert_eq!(repaint_ms(choice.profile(), true, false, true), Some(16));
            }
        }
    }

    #[test]
    fn previous_shell_alias_and_explicit_preferences_have_distinct_meanings() {
        use UiPreset::*;
        assert_eq!(UiPreset::resolve(Some("astral-island"),None,None,ThemeId::P3rReload),IonStarTide);
        assert_eq!(UiPreset::resolve(None,Some(DesktopShellMode::Classic),Some("ion-star-tide"),ThemeId::IonTide),Classic);
        assert_eq!(UiPreset::resolve(None,None,None,ThemeId::IonTide),IonStarTide);
        assert_eq!(UiPreset::parse("unregistered"), None);
        assert_eq!(Classic.alternative(IonStarTide),IonStarTide);
        assert_eq!(IonStarTide.alternative(IonStarTide),Classic);
        assert_eq!(Classic.alternative(TideArc),TideArc);
        assert_eq!(repaint_ms(IonStarTide.profile(),true,true,false), Some(33));
    }
}
