//! Cosmetic UI preferences stored at `<install-dir>/config/ui.json`.
//!
//! Strictly unpinned and ignored by the relay daemon/scheduler/doctor. Missing or
//! corrupt files fall back cleanly to defaults without blocking startup.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const UI_PREFS_SCHEMA: u32 = 1;
pub const DEFAULT_PORT: u16 = 1236;
pub const DEFAULT_WINDOW_SIZE: [f32; 2] = [960.0, 680.0];
pub const MIN_WINDOW_SIZE: [f32; 2] = [840.0, 600.0];
pub const MAX_WINDOW_SIZE: [f32; 2] = [3840.0, 2160.0];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiPrefs {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub theme: ThemePreference,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_size: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_port: Option<u16>,
    #[serde(default)]
    pub rail_collapsed: bool,
}

fn default_schema() -> u32 {
    UI_PREFS_SCHEMA
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            schema: UI_PREFS_SCHEMA,
            theme: ThemePreference::System,
            window_size: None,
            default_port: Some(DEFAULT_PORT),
            rail_collapsed: false,
        }
    }
}

impl UiPrefs {
    pub fn path(install_dir: &Path) -> PathBuf {
        install_dir.join("config").join("ui.json")
    }

    pub fn effective_port(&self, cli_override: Option<u16>) -> u16 {
        cli_override.or(self.default_port).unwrap_or(DEFAULT_PORT)
    }

    pub fn effective_window_size(&self) -> [f32; 2] {
        match self.window_size {
            Some([w, h]) if w.is_finite() && h.is_finite() => [
                w.clamp(MIN_WINDOW_SIZE[0], MAX_WINDOW_SIZE[0]),
                h.clamp(MIN_WINDOW_SIZE[1], MAX_WINDOW_SIZE[1]),
            ],
            _ => DEFAULT_WINDOW_SIZE,
        }
    }

    pub fn load(install_dir: &Path) -> Self {
        let path = Self::path(install_dir);
        let Ok(raw) = fs::read(&path) else {
            return Self::default();
        };
        if raw.len() > 32 * 1024 {
            return Self::default();
        }
        match serde_json::from_slice::<Self>(&raw) {
            Ok(mut prefs) if prefs.schema == UI_PREFS_SCHEMA => {
                if let Some([w, h]) = prefs.window_size {
                    prefs.window_size = if w.is_finite() && h.is_finite() {
                        Some([
                            w.clamp(MIN_WINDOW_SIZE[0], MAX_WINDOW_SIZE[0]),
                            h.clamp(MIN_WINDOW_SIZE[1], MAX_WINDOW_SIZE[1]),
                        ])
                    } else {
                        None
                    };
                }
                prefs
            }
            _ => Self::default(),
        }
    }

    pub fn save(&self, install_dir: &Path) -> Result<(), String> {
        let dir = install_dir.join("config");
        fs::create_dir_all(&dir).map_err(|e| format!("cannot create config dir: {e}"))?;
        let path = Self::path(install_dir);
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| format!("cannot serialize ui.json: {e}"))?;
        let tmp = dir.join("ui.json.tmp");
        fs::write(&tmp, &bytes).map_err(|e| format!("cannot write ui.json.tmp: {e}"))?;
        fs::rename(&tmp, &path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("cannot replace ui.json: {e}")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch_dir(name: &str) -> PathBuf {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "modelrelay-ui-prefs-{name}-{}-{uniq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_and_corrupt_ui_json_fall_back_cleanly() {
        let dir = scratch_dir("fallback");
        assert_eq!(UiPrefs::load(&dir), UiPrefs::default());

        fs::create_dir_all(dir.join("config")).unwrap();
        fs::write(UiPrefs::path(&dir), b"{not valid json").unwrap();
        assert_eq!(UiPrefs::load(&dir), UiPrefs::default());

        fs::write(UiPrefs::path(&dir), br#"{"schema":99,"theme":"dark"}"#).unwrap();
        assert_eq!(UiPrefs::load(&dir), UiPrefs::default());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_and_load_clamps_window_size_and_preserves_theme() {
        let dir = scratch_dir("roundtrip");
        let prefs = UiPrefs {
            schema: UI_PREFS_SCHEMA,
            theme: ThemePreference::Light,
            window_size: Some([100.0, 9999.0]),
            default_port: Some(1240),
            rail_collapsed: true,
        };
        prefs.save(&dir).unwrap();
        let loaded = UiPrefs::load(&dir);
        assert_eq!(loaded.theme, ThemePreference::Light);
        assert_eq!(loaded.default_port, Some(1240));
        assert!(loaded.rail_collapsed);
        assert_eq!(loaded.window_size, Some([MIN_WINDOW_SIZE[0], 2160.0]));
        assert_eq!(loaded.effective_port(Some(0)), 0);
        assert_eq!(loaded.effective_port(None), 1240);
        let _ = fs::remove_dir_all(&dir);
    }
}
