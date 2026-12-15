use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub download_path: String,
    pub export_path: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        let videos = dirs::video_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            download_path: videos.join("bilibili").to_string_lossy().into_owned(),
            export_path: videos
                .join("bilibili-export")
                .to_string_lossy()
                .into_owned(),
        }
    }
}

/// Settings file: `<config_dir>/bilibili-exporter/settings.json`.
fn settings_file() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("bilibili-exporter").join("settings.json"))
}

/// Old Tauri app settings file (`tauri-settings`, file name "bilibili-export"),
/// used for a best-effort one-time migration.
fn legacy_settings_file() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| {
        dir.join("picus.bilibili-exporter")
            .join("bilibili-export.json")
    })
}

pub fn load() -> AppConfig {
    if let Some(path) = settings_file()
        && let Ok(text) = fs::read_to_string(&path)
        && let Ok(config) = serde_json::from_str::<AppConfig>(&text)
    {
        return config;
    }

    if let Some(path) = legacy_settings_file()
        && let Ok(text) = fs::read_to_string(&path)
        && let Some(config) = parse_legacy_settings(&text)
    {
        return config;
    }

    AppConfig::default()
}

/// The legacy `tauri-settings` layout is not guaranteed; accept the three
/// fields either at the top level or inside any single nested object.
fn parse_legacy_settings(text: &str) -> Option<AppConfig> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let root = value.as_object()?;
    let has_str = |v: &serde_json::Value, k: &str| v.get(k).and_then(|f| f.as_str()).is_some();

    let mut candidates = Vec::new();
    if value.is_object() {
        candidates.push(value.clone());
    }
    candidates.extend(root.values().filter(|v| v.is_object()).cloned());

    for candidate in candidates {
        if has_str(&candidate, "downloadPath") && has_str(&candidate, "exportPath") {
            return Some(AppConfig {
                download_path: candidate["downloadPath"].as_str()?.to_string(),
                export_path: candidate["exportPath"].as_str()?.to_string(),
            });
        }
    }
    None
}

pub fn save(config: &AppConfig) -> Result<()> {
    let path = settings_file().context("config directory not available")?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(config)?;
    fs::write(&path, text).with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_legacy_top_level() {
        let text =
            r#"{"downloadPath":"D:\\bili","exportPath":"D:\\out","ffmpegPath":"ffmpeg.exe"}"#;
        let cfg = parse_legacy_settings(text).unwrap();
        assert_eq!(cfg.download_path, "D:\\bili");
    }

    #[test]
    fn parse_legacy_nested() {
        let text = r#"{"bilibili-export":{"downloadPath":"D:\\b","exportPath":"D:\\o","ffmpegPath":"f.exe"}}"#;
        let cfg = parse_legacy_settings(text).unwrap();
        assert_eq!(cfg.export_path, "D:\\o");
    }

    #[test]
    fn parse_legacy_rejects_incomplete() {
        assert!(parse_legacy_settings(r#"{"downloadPath":"D:\\b"}"#).is_none());
        assert!(parse_legacy_settings("not json").is_none());
    }
}
