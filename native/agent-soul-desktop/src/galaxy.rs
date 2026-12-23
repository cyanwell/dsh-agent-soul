//! Soul 六层观测维度定义（v2.5 星系舞台已正式退役，仅保留六层星轨 / 聚焦详情 / 灵境光环共用的 `GalaxyDimension`）。

use crate::theme::ThemeId;
use egui::Color32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GalaxyDimension {
    Echo,
    Vital,
    Capability,
    Archive,
    Ops,
    Events,
}

impl GalaxyDimension {
    pub const ALL: [Self; 6] = [
        Self::Echo,
        Self::Vital,
        Self::Capability,
        Self::Archive,
        Self::Ops,
        Self::Events,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Echo => "echo",
            Self::Vital => "vital",
            Self::Capability => "capability",
            Self::Archive => "archive",
            Self::Ops => "ops",
            Self::Events => "events",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Echo => "ECHO · 记忆",
            Self::Vital => "Vital · 体征",
            Self::Capability => "Capability · 能力",
            Self::Archive => "Archive · 档案",
            Self::Ops => "Ops · 运维",
            Self::Events => "Events · 事件",
        }
    }

    pub fn short_zh(self) -> &'static str {
        match self {
            Self::Echo => "Ⅰ ECHO",
            Self::Vital => "Ⅱ VITAL",
            Self::Capability => "Ⅲ 能力",
            Self::Archive => "Ⅳ 档案",
            Self::Ops => "Ⅴ 运维",
            Self::Events => "Ⅵ 事件",
        }
    }

    pub fn base_color(self) -> Color32 {
        match self {
            Self::Echo => crate::theme::active_palette().semantic_info,
            Self::Vital => crate::theme::active_palette().semantic_ok,
            Self::Capability => crate::theme::active_palette().accent_secondary,
            Self::Archive => Color32::from_rgb(0x93, 0xC5, 0xFD),
            Self::Ops => Color32::from_rgb(0x34, 0xD3, 0x99),
            Self::Events => Color32::from_rgb(0xC0, 0x84, 0xFC),
        }
    }

    pub fn themed_color(self, theme: ThemeId) -> Color32 {
        match theme {
            ThemeId::SpatialAstralStudy | ThemeId::IonTide => self.base_color(),
            ThemeId::AbyssalBiolume => match self {
                Self::Echo => Color32::from_rgb(0x4A, 0xD2, 0xF8),
                Self::Vital => Color32::from_rgb(0x5A, 0xA8, 0xFF),
                Self::Capability => Color32::from_rgb(0xF0, 0xC0, 0x6D),
                Self::Archive => Color32::from_rgb(0x93, 0xC5, 0xFD),
                Self::Ops => Color32::from_rgb(0x4C, 0xE0, 0xC6),
                Self::Events => Color32::from_rgb(0x60, 0xA5, 0xFA),
            },
            ThemeId::ObsidianPrism => match self {
                Self::Echo => Color32::from_rgb(0x69, 0xA9, 0xFF),
                Self::Vital => Color32::from_rgb(0x2E, 0xD4, 0xB5),
                Self::Capability => Color32::from_rgb(0xF2, 0xB6, 0x49),
                Self::Archive => Color32::from_rgb(0xA7, 0xB0, 0xBC),
                Self::Ops => Color32::from_rgb(0x2E, 0xD4, 0xB5),
                Self::Events => Color32::from_rgb(0xE5, 0x53, 0x3D),
            },
            ThemeId::NeoCeladonEditorial => match self {
                Self::Echo => Color32::from_rgb(0x3D, 0x5C, 0x7A),
                Self::Vital => Color32::from_rgb(0x2D, 0x6E, 0x68),
                Self::Capability => Color32::from_rgb(0x5B, 0x4E, 0x9B),
                Self::Archive => Color32::from_rgb(0x1F, 0x66, 0x61),
                Self::Ops => Color32::from_rgb(0x1B, 0x6B, 0x4F),
                Self::Events => Color32::from_rgb(0xB8, 0x43, 0x35),
            },
            ThemeId::SunlitConservatory => match self {
                Self::Echo => Color32::from_rgb(0x2E, 0x6A, 0x52),
                Self::Vital => Color32::from_rgb(0x23, 0x6D, 0x48),
                Self::Capability => Color32::from_rgb(0x8C, 0x52, 0x32),
                Self::Archive => Color32::from_rgb(0x2B, 0x5E, 0x7A),
                Self::Ops => Color32::from_rgb(0x3A, 0x6B, 0x4C),
                Self::Events => Color32::from_rgb(0xB5, 0x44, 0x34),
            },
            ThemeId::AstrolabeLattice => match self {
                Self::Echo => Color32::from_rgb(0x7B, 0xB6, 0xFF),
                Self::Vital => Color32::from_rgb(0xE5, 0xBD, 0x68),
                Self::Capability => Color32::from_rgb(0xF0, 0xCB, 0x7E),
                Self::Archive => Color32::from_rgb(0x9D, 0xB4, 0xE8),
                Self::Ops => Color32::from_rgb(0x47, 0xD6, 0xAD),
                Self::Events => Color32::from_rgb(0xE8, 0x8A, 0x5A),
            },
            ThemeId::GoldenDuskStudy => match self {
                Self::Echo => Color32::from_rgb(0xF5, 0xAD, 0x56),
                Self::Vital => Color32::from_rgb(0xFB, 0xBF, 0x68),
                Self::Capability => Color32::from_rgb(0xD8, 0x96, 0xFF),
                Self::Archive => Color32::from_rgb(0xF4, 0x97, 0x8E),
                Self::Ops => Color32::from_rgb(0x5E, 0xDB, 0xA8),
                Self::Events => Color32::from_rgb(0xFF, 0x8C, 0x69),
            },
            ThemeId::GeminiStarcat => match self {
                Self::Echo => Color32::from_rgb(0x9B, 0xB6, 0xFF),
                Self::Vital => Color32::from_rgb(0x5C, 0xE6, 0xC8),
                Self::Capability => Color32::from_rgb(0xF6, 0xC8, 0x6E),
                Self::Archive => Color32::from_rgb(0xC7, 0xA6, 0xFF),
                Self::Ops => Color32::from_rgb(0xF5, 0x9A, 0xC2),
                Self::Events => Color32::from_rgb(0xFF, 0x8A, 0xA8),
            },
            ThemeId::P3rReload => match self {
                Self::Echo => Color32::from_rgb(0x49, 0xE6, 0xFF),
                Self::Vital => Color32::from_rgb(0x3B, 0xE8, 0xB0),
                Self::Capability => Color32::from_rgb(0xFF, 0xBE, 0x55),
                Self::Archive => Color32::from_rgb(0xAE, 0x9D, 0xFF),
                Self::Ops => Color32::from_rgb(0x7A, 0xF0, 0xFF),
                Self::Events => Color32::from_rgb(0xFF, 0x7C, 0x9A),
            },
            ThemeId::HorizonPorcelain => match self {
                Self::Echo => Color32::from_rgb(0x16, 0x46, 0xCC),
                Self::Vital => Color32::from_rgb(0x04, 0x6A, 0x4C),
                Self::Capability => Color32::from_rgb(0x96, 0x44, 0x06),
                Self::Archive => Color32::from_rgb(0x03, 0x5E, 0x91),
                Self::Ops => Color32::from_rgb(0x13, 0x3E, 0xB0),
                Self::Events => Color32::from_rgb(0xAE, 0x12, 0x38),
            },
            ThemeId::HorizonVoid => match self {
                Self::Echo => Color32::from_rgb(0x38, 0xBD, 0xF8),
                Self::Vital => Color32::from_rgb(0x6E, 0xE7, 0xB7),
                Self::Capability => Color32::from_rgb(0xFB, 0xBF, 0x24),
                Self::Archive => Color32::from_rgb(0xAA, 0x9F, 0xFF),
                Self::Ops => Color32::from_rgb(0x7D, 0xD3, 0xFC),
                Self::Events => Color32::from_rgb(0xFF, 0x82, 0x98),
            },
            ThemeId::TideLetterR2 => match self {
                Self::Echo => Color32::from_rgb(0x00, 0x2F, 0xA7),
                Self::Vital => Color32::from_rgb(0x00, 0x5E, 0x53),
                Self::Capability => Color32::from_rgb(0x84, 0x40, 0x08),
                Self::Archive => Color32::from_rgb(0x3A, 0x5B, 0x79),
                Self::Ops => Color32::from_rgb(0x10, 0x23, 0x2C),
                Self::Events => Color32::from_rgb(0x98, 0x26, 0x23),
            },
            ThemeId::EndfieldIndustrial => match self {
                Self::Echo => Color32::from_rgb(0xFF, 0xE1, 0x00),
                Self::Vital => Color32::from_rgb(0x00, 0xD4, 0xAA),
                Self::Capability => Color32::from_rgb(0x5C, 0xC8, 0xFF),
                Self::Archive => Color32::from_rgb(0x9A, 0xA5, 0xB1),
                Self::Ops => Color32::from_rgb(0xFF, 0xEE, 0x55),
                Self::Events => Color32::from_rgb(0xFF, 0x6B, 0x4A),
            },
            ThemeId::WeaveLinenDay => match self {
                Self::Echo => Color32::from_rgb(0x23, 0x4B, 0x7A),
                Self::Vital => Color32::from_rgb(0x23, 0x5A, 0x38),
                Self::Capability => Color32::from_rgb(0x8C, 0x4E, 0x12),
                Self::Archive => Color32::from_rgb(0x4E, 0x3F, 0x33),
                Self::Ops => Color32::from_rgb(0x1A, 0x3B, 0x63),
                Self::Events => Color32::from_rgb(0x99, 0x2F, 0x28),
            },
            ThemeId::WeaveIndigoNight => match self {
                Self::Echo => Color32::from_rgb(0x7A, 0xB4, 0xF5),
                Self::Vital => Color32::from_rgb(0x7F, 0xD1, 0xA1),
                Self::Capability => Color32::from_rgb(0xF2, 0xBE, 0x6B),
                Self::Archive => Color32::from_rgb(0xC5, 0xD1, 0xE3),
                Self::Ops => Color32::from_rgb(0x9B, 0xC9, 0xFF),
                Self::Events => Color32::from_rgb(0xF4, 0x94, 0x8C),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_dimensions_labels_and_themed_colors_are_well_defined() {
        assert_eq!(GalaxyDimension::ALL.len(), 6);
        assert_eq!(GalaxyDimension::Echo.short_zh(), "Ⅰ ECHO");
        assert_eq!(GalaxyDimension::Vital.short_zh(), "Ⅱ VITAL");
        assert_eq!(GalaxyDimension::Capability.short_zh(), "Ⅲ 能力");
        assert_eq!(GalaxyDimension::Archive.short_zh(), "Ⅳ 档案");
        assert_eq!(GalaxyDimension::Ops.short_zh(), "Ⅴ 运维");
        assert_eq!(GalaxyDimension::Events.short_zh(), "Ⅵ 事件");

        for dim in GalaxyDimension::ALL {
            assert!(!dim.key().is_empty());
            assert!(!dim.label().is_empty());
            for theme in ThemeId::ALL {
                let col = dim.themed_color(theme);
                assert_eq!(col.a(), 255);
            }
        }
    }
}
