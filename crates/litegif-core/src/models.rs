use std::fmt;

use serde::{Deserialize, Serialize};

pub const MIN_CAPTURE_SIZE_PX: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Language {
    #[serde(rename = "pt-BR")]
    PtBr,
    #[serde(rename = "en")]
    #[default]
    En,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::PtBr, Self::En];

    pub fn as_code(self) -> &'static str {
        match self {
            Self::PtBr => "pt-BR",
            Self::En => "en",
        }
    }

    /// Detects the initial UI language from OS/POSIX/Windows locale tags.
    /// Maps `pt`, `pt-*`, `pt_*`, `pt.*` and `portuguese*` to `PtBr`, falling back to `En`.
    pub fn from_locale_tag(tag: &str) -> Self {
        let normalized = tag.trim().to_ascii_lowercase();
        if normalized == "pt"
            || normalized.starts_with("pt-")
            || normalized.starts_with("pt_")
            || normalized.starts_with("pt.")
            || normalized.starts_with("portuguese")
            || normalized.starts_with("português")
        {
            Self::PtBr
        } else {
            Self::En
        }
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_code())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum QualityProfileId {
    Light,
    #[default]
    Balanced,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QualityProfileSpec {
    pub id: QualityProfileId,
    pub default_scale_percent: u8,
    pub max_width: Option<u32>,
    pub default_fps: u8,
    pub max_colors: u16,
    pub floyd_steinberg: bool,
    pub dedup_mae_threshold: f32,
}

impl QualityProfileId {
    pub const ALL: [Self; 3] = [Self::Light, Self::Balanced, Self::High];

    pub fn spec(self) -> QualityProfileSpec {
        match self {
            Self::Light => QualityProfileSpec {
                id: Self::Light,
                default_scale_percent: 60,
                max_width: Some(800),
                default_fps: 8,
                max_colors: 64,
                floyd_steinberg: false,
                dedup_mae_threshold: 2.5,
            },
            Self::Balanced => QualityProfileSpec {
                id: Self::Balanced,
                default_scale_percent: 80,
                max_width: Some(1080),
                default_fps: 12,
                max_colors: 128,
                floyd_steinberg: false,
                dedup_mae_threshold: 0.8,
            },
            Self::High => QualityProfileSpec {
                id: Self::High,
                default_scale_percent: 100,
                max_width: None,
                default_fps: 15,
                max_colors: 256,
                floyd_steinberg: true,
                dedup_mae_threshold: 0.0,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl CaptureRect {
    pub fn from_points(x1: i32, y1: i32, x2: i32, y2: i32) -> Self {
        let left = x1.min(x2);
        let top = y1.min(y2);
        let width = x1.abs_diff(x2);
        let height = y1.abs_diff(y2);
        Self {
            x: left,
            y: top,
            width,
            height,
        }
    }

    pub fn is_valid(self) -> bool {
        self.width >= MIN_CAPTURE_SIZE_PX && self.height >= MIN_CAPTURE_SIZE_PX
    }
}
