use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::errors::{LiteGifError, Result};
use crate::models::{Language, QualityProfileId};

pub const SETTINGS_SCHEMA_VERSION: u32 = 1;
pub const PORTABLE_MARKER_NAME: &str = "portable.marker";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    pub schema_version: u32,
    pub language: Language,
    pub last_save_dir: String,
    pub last_profile: QualityProfileId,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            language: Language::En,
            last_save_dir: String::new(),
            last_profile: QualityProfileId::Balanced,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SettingsStore {
    config_file: PathBuf,
    portable: bool,
}

impl SettingsStore {
    pub fn resolve(force_portable: bool, exe_dir: Option<&Path>) -> Self {
        if let Ok(override_dir) = env::var("LITEGIF_CONFIG_DIR") {
            let trimmed = override_dir.trim();
            if !trimmed.is_empty() {
                return Self {
                    config_file: PathBuf::from(trimmed).join("config.json"),
                    portable: force_portable,
                };
            }
        }

        let detected_exe_dir = exe_dir
            .map(Path::to_path_buf)
            .or_else(current_exe_dir)
            .unwrap_or_else(|| PathBuf::from("."));

        let has_marker = detected_exe_dir.join(PORTABLE_MARKER_NAME).is_file();
        if force_portable || has_marker {
            return Self {
                config_file: detected_exe_dir.join("data").join("config.json"),
                portable: true,
            };
        }

        let base_dir = default_os_config_dir();
        Self {
            config_file: base_dir.join("config.json"),
            portable: false,
        }
    }

    pub fn from_file(config_file: PathBuf, portable: bool) -> Self {
        Self {
            config_file,
            portable,
        }
    }

    pub fn config_file(&self) -> &Path {
        &self.config_file
    }

    pub fn is_portable(&self) -> bool {
        self.portable
    }

    /// Loads settings resiliently (ref. B-001): invalid UTF-8 or corrupt JSON falls back cleanly.
    pub fn load_or_default(&self, fallback_language: Language) -> AppSettings {
        let fallback = AppSettings {
            language: fallback_language,
            ..AppSettings::default()
        };
        let Ok(bytes) = fs::read(&self.config_file) else {
            return fallback;
        };
        let Ok(raw_text) = std::str::from_utf8(&bytes) else {
            return fallback;
        };
        let Ok(parsed) = serde_json::from_str::<AppSettings>(raw_text) else {
            return fallback;
        };
        if parsed.schema_version != SETTINGS_SCHEMA_VERSION {
            return fallback;
        }
        parsed
    }

    pub fn save_atomic(&self, settings: &AppSettings) -> Result<()> {
        let parent = self.config_file.parent().ok_or_else(|| {
            LiteGifError::new("error.settings.save", "missing parent config directory")
        })?;
        fs::create_dir_all(parent)
            .map_err(|err| LiteGifError::new("error.settings.save", err.to_string()))?;

        let serialized = serde_json::to_vec_pretty(settings)
            .map_err(|err| LiteGifError::new("error.settings.save", err.to_string()))?;

        let tmp_path = self.config_file.with_extension("json.tmp");
        fs::write(&tmp_path, serialized)
            .map_err(|err| LiteGifError::new("error.settings.save", err.to_string()))?;
        fs::rename(&tmp_path, &self.config_file).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            LiteGifError::new("error.settings.save", err.to_string())
        })
    }
}

fn current_exe_dir() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}

fn default_os_config_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                return PathBuf::from(appdata).join("LiteGif");
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("LiteGif");
            }
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("litegif");
            }
        }
        if let Ok(home) = env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home).join(".config").join("litegif");
            }
        }
    }

    env::temp_dir().join("litegif-config")
}
