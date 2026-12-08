use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    /// H-018: atalhos globais (Ctrl+Shift+F1/F2/F3; macOS Control+Option+1/2/3) ligados.
    #[serde(default = "default_true")]
    pub hotkeys_enabled: bool,
    /// H-018: fechar a janela mantem o LiteGif em segundo plano (minimizado, atalhos ativos).
    #[serde(default = "default_keep_in_background")]
    pub keep_in_background: bool,
}

fn default_true() -> bool {
    true
}

/// Segundo plano ao fechar vem ligado onde ha icone na bandeja/barra de menus para sair
/// (Windows/macOS); no Linux nao ha bandeja, entao fechar encerra o programa por padrao.
pub const fn default_keep_in_background() -> bool {
    cfg!(any(target_os = "windows", target_os = "macos"))
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            language: Language::En,
            last_save_dir: String::new(),
            last_profile: QualityProfileId::Balanced,
            hotkeys_enabled: true,
            keep_in_background: default_keep_in_background(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetOsKind {
    Windows,
    MacOs,
    Linux,
}

impl TargetOsKind {
    pub const fn current() -> Self {
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            Self::Linux
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SettingsEnvContext {
    pub config_dir_override: Option<PathBuf>,
    pub appimage_path: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub local_appdata: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub temp_dir: Option<PathBuf>,
}

impl SettingsEnvContext {
    pub fn from_process_env() -> Self {
        Self {
            config_dir_override: non_empty_env_path("LITEGIF_CONFIG_DIR"),
            appimage_path: non_empty_env_path("APPIMAGE"),
            appdata: non_empty_env_path("APPDATA"),
            local_appdata: non_empty_env_path("LOCALAPPDATA"),
            xdg_config_home: non_empty_env_path("XDG_CONFIG_HOME"),
            home: non_empty_env_path("HOME").or_else(|| non_empty_env_path("USERPROFILE")),
            temp_dir: Some(env::temp_dir()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SettingsStore {
    config_file: PathBuf,
    portable: bool,
}

impl SettingsStore {
    /// Resolves configuration file path following strict priority:
    /// 1. Explicit `LITEGIF_CONFIG_DIR` environment override.
    /// 2. Portable mode (`--portable` flag OR `portable.marker` next to executable, `$APPIMAGE`,
    ///    or parent directory of macOS `.app` bundle), writing to `<portable_dir>/data/config.json`
    ///    without touching OS user profile folders (RNF-07).
    /// 3. Standard per-OS configuration folder (`%APPDATA%\LiteGif`, `~/Library/Application Support/LiteGif`,
    ///    or `$XDG_CONFIG_HOME/litegif` / `~/.config/litegif`).
    pub fn resolve(force_portable: bool, exe_dir: Option<&Path>) -> Self {
        let env_ctx = SettingsEnvContext::from_process_env();
        let resolved_exe_dir = exe_dir
            .map(Path::to_path_buf)
            .or_else(current_exe_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::resolve_with_context(
            force_portable,
            &resolved_exe_dir,
            TargetOsKind::current(),
            &env_ctx,
        )
    }

    pub fn resolve_with_context(
        force_portable: bool,
        exe_dir: &Path,
        os_kind: TargetOsKind,
        env_ctx: &SettingsEnvContext,
    ) -> Self {
        if let Some(override_dir) = &env_ctx.config_dir_override {
            return Self {
                config_file: override_dir.join("config.json"),
                portable: force_portable,
            };
        }

        if let Some(portable_root) = detect_portable_root(force_portable, exe_dir, env_ctx) {
            return Self {
                config_file: portable_root.join("data").join("config.json"),
                portable: true,
            };
        }

        let base_dir = default_os_config_dir_for(os_kind, env_ctx);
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

    /// Loads settings resiliently (ref. B-001): invalid UTF-8 (`0xFF 0xFE`), truncated JSON,
    /// non-object payloads, or invalid/boolean/string `schema_version` recover defaults cleanly.
    pub fn load_or_default(&self, fallback_language: Language) -> AppSettings {
        let fallback = AppSettings {
            schema_version: SETTINGS_SCHEMA_VERSION,
            language: fallback_language,
            last_save_dir: String::new(),
            last_profile: QualityProfileId::Balanced,
            hotkeys_enabled: true,
            keep_in_background: default_keep_in_background(),
        };

        let Ok(bytes) = fs::read(&self.config_file) else {
            return fallback;
        };
        let Ok(raw_text) = std::str::from_utf8(&bytes) else {
            return fallback;
        };
        let Ok(root) = serde_json::from_str::<Value>(raw_text) else {
            return fallback;
        };
        let Some(obj) = root.as_object() else {
            return fallback;
        };

        let Some(schema_val) = obj.get("schema_version") else {
            return fallback;
        };
        if schema_val.is_boolean()
            || schema_val.as_u64() != Some(u64::from(SETTINGS_SCHEMA_VERSION))
        {
            return fallback;
        }

        let language = obj
            .get("language")
            .and_then(|v| serde_json::from_value::<Language>(v.clone()).ok())
            .unwrap_or(fallback_language);

        let last_save_dir = obj
            .get("last_save_dir")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();

        let last_profile = obj
            .get("last_profile")
            .and_then(|v| serde_json::from_value::<QualityProfileId>(v.clone()).ok())
            .unwrap_or(QualityProfileId::Balanced);

        let hotkeys_enabled = obj
            .get("hotkeys_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let keep_in_background = obj
            .get("keep_in_background")
            .and_then(Value::as_bool)
            .unwrap_or_else(default_keep_in_background);

        AppSettings {
            schema_version: SETTINGS_SCHEMA_VERSION,
            language,
            last_save_dir,
            last_profile,
            hotkeys_enabled,
            keep_in_background,
        }
    }

    pub fn save_atomic(&self, settings: &AppSettings) -> Result<()> {
        let parent = self.config_file.parent().ok_or_else(|| {
            LiteGifError::new("error.settings.save", "missing parent config directory")
        })?;
        fs::create_dir_all(parent)
            .map_err(|err| LiteGifError::new("error.settings.save", err.to_string()))?;

        let normalized = AppSettings {
            schema_version: SETTINGS_SCHEMA_VERSION,
            language: settings.language,
            last_save_dir: settings.last_save_dir.clone(),
            last_profile: settings.last_profile,
            hotkeys_enabled: settings.hotkeys_enabled,
            keep_in_background: settings.keep_in_background,
        };
        let serialized = serde_json::to_vec_pretty(&normalized)
            .map_err(|err| LiteGifError::new("error.settings.save", err.to_string()))?;

        let pid = std::process::id();
        let file_name = self
            .config_file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.json");
        let tmp_path = parent.join(format!("{file_name}.{pid}.tmp"));

        let write_result = (|| -> std::io::Result<()> {
            let mut file = File::create(&tmp_path)?;
            file.write_all(&serialized)?;
            file.sync_all()?;
            Ok(())
        })();

        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(LiteGifError::new("error.settings.save", err.to_string()));
        }

        fs::rename(&tmp_path, &self.config_file).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            LiteGifError::new("error.settings.save", err.to_string())
        })
    }
}

fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    let val = env::var(key).ok()?;
    let trimmed = val.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

fn current_exe_dir() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}

/// Detects whether portable mode applies and returns the writable `<portable_dir>` root.
fn detect_portable_root(
    force_portable: bool,
    exe_dir: &Path,
    env_ctx: &SettingsEnvContext,
) -> Option<PathBuf> {
    // 1. Direct marker beside the binary itself.
    if exe_dir.join(PORTABLE_MARKER_NAME).is_file() {
        return Some(exe_dir.to_path_buf());
    }

    // 2. Linux AppImage: check beside `$APPIMAGE` (outer file on disk, outside read-only FUSE mount).
    let appimage_dir = env_ctx
        .appimage_path
        .as_deref()
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty());
    if let Some(outer_dir) = appimage_dir {
        if outer_dir.join(PORTABLE_MARKER_NAME).is_file() {
            return Some(outer_dir.to_path_buf());
        }
    }

    // 3. macOS `.app` bundle: `<parent>/LiteGif.app/Contents/MacOS` -> check `<parent>/portable.marker`.
    let macos_bundle_parent = detect_macos_bundle_parent(exe_dir);
    if let Some(bundle_parent) = &macos_bundle_parent {
        if bundle_parent.join(PORTABLE_MARKER_NAME).is_file() {
            return Some(bundle_parent.clone());
        }
    }

    // 4. Explicit `--portable` CLI flag: prefer outer writable directory for AppImage / `.app`.
    if force_portable {
        if let Some(outer_dir) = appimage_dir {
            return Some(outer_dir.to_path_buf());
        }
        if let Some(bundle_parent) = macos_bundle_parent {
            return Some(bundle_parent);
        }
        return Some(exe_dir.to_path_buf());
    }

    None
}

/// If `exe_dir` matches `<bundle_parent>/<Name>.app/Contents/MacOS`, returns `<bundle_parent>`.
fn detect_macos_bundle_parent(exe_dir: &Path) -> Option<PathBuf> {
    let macos_name = exe_dir.file_name()?.to_str()?;
    if !macos_name.eq_ignore_ascii_case("MacOS") {
        return None;
    }
    let contents_dir = exe_dir.parent()?;
    let contents_name = contents_dir.file_name()?.to_str()?;
    if !contents_name.eq_ignore_ascii_case("Contents") {
        return None;
    }
    let bundle_dir = contents_dir.parent()?;
    let bundle_name = bundle_dir.file_name()?.to_str()?;
    if !bundle_name.to_ascii_lowercase().ends_with(".app") {
        return None;
    }
    let parent = bundle_dir.parent()?;
    if parent.as_os_str().is_empty() {
        Some(PathBuf::from("."))
    } else {
        Some(parent.to_path_buf())
    }
}

fn default_os_config_dir_for(os_kind: TargetOsKind, env_ctx: &SettingsEnvContext) -> PathBuf {
    match os_kind {
        TargetOsKind::Windows => {
            if let Some(appdata) = &env_ctx.appdata {
                return appdata.join("LiteGif");
            }
            if let Some(local_appdata) = &env_ctx.local_appdata {
                return local_appdata.join("LiteGif");
            }
            if let Some(home) = &env_ctx.home {
                return home.join("AppData").join("Roaming").join("LiteGif");
            }
        }
        TargetOsKind::MacOs => {
            if let Some(home) = &env_ctx.home {
                return home
                    .join("Library")
                    .join("Application Support")
                    .join("LiteGif");
            }
        }
        TargetOsKind::Linux => {
            if let Some(xdg) = &env_ctx.xdg_config_home {
                return xdg.join("litegif");
            }
            if let Some(home) = &env_ctx.home {
                return home.join(".config").join("litegif");
            }
        }
    }

    env_ctx
        .temp_dir
        .clone()
        .unwrap_or_else(env::temp_dir)
        .join("litegif-config")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    fn unique_test_dir(tag: &str) -> PathBuf {
        let pid = std::process::id();
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("litegif-settings-{tag}-{pid}-{seq}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test dir");
        dir
    }

    #[test]
    fn resolves_explicit_env_override_with_highest_priority() {
        let root = unique_test_dir("override");
        let exe_dir = root.join("bin");
        let override_dir = root.join("custom-cfg");
        fs::create_dir_all(&exe_dir).expect("exe dir");
        fs::write(exe_dir.join(PORTABLE_MARKER_NAME), b"portable").expect("marker");

        let ctx = SettingsEnvContext {
            config_dir_override: Some(override_dir.clone()),
            ..SettingsEnvContext::default()
        };
        let store =
            SettingsStore::resolve_with_context(false, &exe_dir, TargetOsKind::Windows, &ctx);
        assert_eq!(store.config_file(), override_dir.join("config.json"));
        assert!(!store.is_portable());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn portable_marker_and_flag_isolate_from_os_folders() {
        let root = unique_test_dir("portable-isolation");
        let usb_dir = root.join("usb-stick");
        let fake_appdata = root.join("FakeAppData");
        let fake_home = root.join("FakeHome");
        fs::create_dir_all(&usb_dir).expect("usb dir");
        fs::write(usb_dir.join(PORTABLE_MARKER_NAME), b"").expect("marker");

        let ctx = SettingsEnvContext {
            appdata: Some(fake_appdata.clone()),
            home: Some(fake_home.clone()),
            ..SettingsEnvContext::default()
        };
        let store =
            SettingsStore::resolve_with_context(false, &usb_dir, TargetOsKind::Windows, &ctx);
        assert!(store.is_portable());
        assert_eq!(
            store.config_file(),
            usb_dir.join("data").join("config.json")
        );

        let custom = AppSettings {
            schema_version: SETTINGS_SCHEMA_VERSION,
            language: Language::PtBr,
            last_save_dir: "D:/Exports".to_owned(),
            last_profile: QualityProfileId::Light,
            hotkeys_enabled: false,
            keep_in_background: !default_keep_in_background(),
        };
        store.save_atomic(&custom).expect("atomic save in portable");
        assert!(usb_dir.join("data").join("config.json").is_file());
        assert!(!fake_appdata.exists(), "must never touch %APPDATA%");
        assert!(!fake_home.exists(), "must never touch HOME");

        let loaded = store.load_or_default(Language::En);
        assert_eq!(loaded, custom);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn detects_portable_marker_beside_linux_appimage_and_macos_bundle() {
        let root = unique_test_dir("appimage-macos");

        // Linux AppImage mounted in /tmp/.mount_xxx/usr/bin while real file is in /media/usb/LiteGif.AppImage
        let squashfs_bin = root.join("mount_ro").join("usr").join("bin");
        let appimage_usb = root.join("linux_usb");
        fs::create_dir_all(&squashfs_bin).expect("squashfs");
        fs::create_dir_all(&appimage_usb).expect("appimage usb");
        fs::write(appimage_usb.join(PORTABLE_MARKER_NAME), b"").expect("appimage marker");

        let linux_ctx = SettingsEnvContext {
            appimage_path: Some(appimage_usb.join("LiteGif-x86_64.AppImage")),
            home: Some(root.join("linux_home")),
            ..SettingsEnvContext::default()
        };
        let linux_store = SettingsStore::resolve_with_context(
            false,
            &squashfs_bin,
            TargetOsKind::Linux,
            &linux_ctx,
        );
        assert!(linux_store.is_portable());
        assert_eq!(
            linux_store.config_file(),
            appimage_usb.join("data").join("config.json")
        );

        // macOS .app bundle in /Volumes/Portable/LiteGif.app/Contents/MacOS
        let mac_usb = root.join("mac_usb");
        let mac_exe_dir = mac_usb.join("LiteGif.app").join("Contents").join("MacOS");
        fs::create_dir_all(&mac_exe_dir).expect("mac bundle");
        fs::write(mac_usb.join(PORTABLE_MARKER_NAME), b"").expect("mac marker");

        let mac_ctx = SettingsEnvContext {
            home: Some(root.join("mac_home")),
            ..SettingsEnvContext::default()
        };
        let mac_store =
            SettingsStore::resolve_with_context(false, &mac_exe_dir, TargetOsKind::MacOs, &mac_ctx);
        assert!(mac_store.is_portable());
        assert_eq!(
            mac_store.config_file(),
            mac_usb.join("data").join("config.json")
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolves_standard_os_config_paths_across_windows_macos_linux() {
        let root = unique_test_dir("os-defaults");
        let exe_dir = root.join("installed_bin");
        fs::create_dir_all(&exe_dir).expect("exe dir");

        let win_ctx = SettingsEnvContext {
            appdata: Some(PathBuf::from("C:/Users/Alice/AppData/Roaming")),
            ..SettingsEnvContext::default()
        };
        let win_store =
            SettingsStore::resolve_with_context(false, &exe_dir, TargetOsKind::Windows, &win_ctx);
        assert!(!win_store.is_portable());
        assert_eq!(
            win_store.config_file(),
            PathBuf::from("C:/Users/Alice/AppData/Roaming")
                .join("LiteGif")
                .join("config.json")
        );

        let mac_ctx = SettingsEnvContext {
            home: Some(PathBuf::from("/Users/alice")),
            ..SettingsEnvContext::default()
        };
        let mac_store =
            SettingsStore::resolve_with_context(false, &exe_dir, TargetOsKind::MacOs, &mac_ctx);
        assert_eq!(
            mac_store.config_file(),
            PathBuf::from("/Users/alice")
                .join("Library")
                .join("Application Support")
                .join("LiteGif")
                .join("config.json")
        );

        let linux_xdg_ctx = SettingsEnvContext {
            xdg_config_home: Some(PathBuf::from("/home/alice/.xdg")),
            home: Some(PathBuf::from("/home/alice")),
            ..SettingsEnvContext::default()
        };
        let linux_xdg = SettingsStore::resolve_with_context(
            false,
            &exe_dir,
            TargetOsKind::Linux,
            &linux_xdg_ctx,
        );
        assert_eq!(
            linux_xdg.config_file(),
            PathBuf::from("/home/alice/.xdg")
                .join("litegif")
                .join("config.json")
        );

        let linux_home_ctx = SettingsEnvContext {
            home: Some(PathBuf::from("/home/alice")),
            ..SettingsEnvContext::default()
        };
        let linux_home = SettingsStore::resolve_with_context(
            false,
            &exe_dir,
            TargetOsKind::Linux,
            &linux_home_ctx,
        );
        assert_eq!(
            linux_home.config_file(),
            PathBuf::from("/home/alice")
                .join(".config")
                .join("litegif")
                .join("config.json")
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn recovers_cleanly_from_corrupt_utf8_truncated_and_invalid_schema_versions() {
        let root = unique_test_dir("b001-recovery");
        let cfg = root.join("config.json");
        let store = SettingsStore::from_file(cfg.clone(), true);

        let invalid_payloads: &[&[u8]] = &[
            &[0xFF, 0xFE, 0x00, 0x41],
            b"{\"schema_version\": 1, \"language\": \"pt-BR\"",
            b"[]",
            b"null",
            b"{\"schema_version\": true, \"language\": \"en\"}",
            b"{\"schema_version\": \"1\", \"language\": \"en\"}",
            b"{\"schema_version\": null, \"language\": \"en\"}",
            b"{\"schema_version\": 99, \"language\": \"en\"}",
            b"{\"schema_version\": 0, \"language\": \"en\"}",
            b"{\"schema_version\": -1, \"language\": \"en\"}",
            b"{\"schema_version\": 1.5, \"language\": \"en\"}",
        ];

        for payload in invalid_payloads {
            fs::write(&cfg, payload).expect("write corrupt config");
            let recovered = store.load_or_default(Language::PtBr);
            assert_eq!(recovered.schema_version, SETTINGS_SCHEMA_VERSION);
            assert_eq!(recovered.language, Language::PtBr);
            assert_eq!(recovered.last_save_dir, "");
            assert_eq!(recovered.last_profile, QualityProfileId::Balanced);
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn settings_from_older_versions_get_hotkey_and_background_defaults() {
        let root = unique_test_dir("h018-defaults");
        let cfg = root.join("config.json");
        let store = SettingsStore::from_file(cfg.clone(), true);

        fs::write(
            &cfg,
            b"{\"schema_version\": 1, \"language\": \"en\", \"last_save_dir\": \"\", \"last_profile\": \"light\"}",
        )
        .expect("write legacy config");
        let legacy = store.load_or_default(Language::PtBr);
        assert!(legacy.hotkeys_enabled);
        assert_eq!(legacy.keep_in_background, default_keep_in_background());

        fs::write(
            &cfg,
            b"{\"schema_version\": 1, \"hotkeys_enabled\": \"yes\", \"keep_in_background\": 3}",
        )
        .expect("write invalid flags");
        let invalid = store.load_or_default(Language::PtBr);
        assert!(invalid.hotkeys_enabled);
        assert_eq!(invalid.keep_in_background, default_keep_in_background());

        let _ = fs::remove_dir_all(&root);
    }
}
