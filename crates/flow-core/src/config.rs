use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlowAppConfig {
    pub mukutistsh_path: String,
    pub editor_only_mode: bool,
    pub library_dir: String,
    pub plugin_dir: String,
    pub artifacts_dir: String,
    pub window_width: i32,
    pub window_height: i32,
    pub show_minimap: bool,
    pub show_execution_panel: bool,
    pub snap_to_grid: bool,
    pub default_timeout_secs: u64,
    pub max_log_entries: usize,
    pub rendering_backend: String,
}

impl Default for FlowAppConfig {
    fn default() -> Self {
        let data_root = default_data_dir();
        Self {
            mukutistsh_path: String::new(),
            editor_only_mode: false,
            library_dir: data_root.join("workflows").to_string_lossy().into_owned(),
            plugin_dir: data_root.join("plugins").to_string_lossy().into_owned(),
            artifacts_dir: data_root
                .join("generated-mkti")
                .to_string_lossy()
                .into_owned(),
            window_width: 1220,
            window_height: 700,
            show_minimap: true,
            show_execution_panel: true,
            snap_to_grid: true,
            default_timeout_secs: 120,
            max_log_entries: 2_000,
            rendering_backend: "auto".to_string(),
        }
    }
}

pub fn default_config_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("banyux-flow").join("config.toml");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".config")
            .join("banyux-flow")
            .join("config.toml");
    }
    PathBuf::from("config.toml")
}

pub fn default_data_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("banyux-flow");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("banyux-flow");
    }
    PathBuf::from(".banyux-flow")
}

impl FlowAppConfig {
    pub fn load_default() -> (Self, Vec<String>) {
        let path = default_config_path();
        if !path.exists() {
            return (Self::default(), Vec::new());
        }
        Self::load_from_path(&path)
    }

    pub fn load_from_path(path: &Path) -> (Self, Vec<String>) {
        match fs::read_to_string(path) {
            Ok(raw) => Self::load_from_str(&raw),
            Err(e) => (
                Self::default(),
                vec![format!(
                    "Could not read {}: {e}; using defaults",
                    path.display()
                )],
            ),
        }
    }

    pub fn load_from_str(raw: &str) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let mut cfg = match toml::from_str::<Self>(raw) {
            Ok(c) => c,
            Err(e) => {
                warnings.push(format!(
                    "Invalid TOML config ({e}); falling back to safe defaults"
                ));
                Self::default()
            }
        };
        cfg.window_width = cfg.window_width.clamp(800, 7680);
        cfg.window_height = cfg.window_height.clamp(540, 4320);
        cfg.default_timeout_secs = cfg.default_timeout_secs.clamp(1, 86_400);
        cfg.max_log_entries = cfg.max_log_entries.clamp(100, 20_000);
        (cfg, warnings)
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
        let body = toml::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize TOML config: {e}"))?;
        let tmp = path.with_extension("toml.tmp");
        let mut f = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| format!("Failed to write temp config: {e}"))?;
        f.write_all(body.as_bytes())
            .map_err(|e| format!("Failed to flush config: {e}"))?;
        f.sync_all()
            .map_err(|e| format!("Failed to sync config: {e}"))?;
        fs::rename(&tmp, path).map_err(|e| format!("Failed to save config: {e}"))
    }
}
