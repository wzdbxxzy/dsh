use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MusicEntry {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub plays: u32,
    #[serde(default)]
    pub added: u64,
    #[serde(default)]
    pub last: u64,
}

pub fn path() -> PathBuf {
    crate::config::app_dir().join("music.json")
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn load() -> Vec<MusicEntry> {
    let Ok(text) = std::fs::read_to_string(path()) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save(items: &[MusicEntry]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(items).map_err(|e| e.to_string())?;
    std::fs::write(path(), text).map_err(|e| e.to_string())
}

pub fn add(url: &str, title: &str) -> Result<MusicEntry, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("URL 不能为空".into());
    }
    let mut items = load();
    let title = if title.trim().is_empty() {
        "未命名".to_string()
    } else {
        title.trim().to_string()
    };
    if let Some(existing) = items.iter_mut().find(|item| item.url == url) {
        existing.title = title.clone();
        let updated = existing.clone();
        save(&items)?;
        return Ok(updated);
    }
    let entry = MusicEntry {
        title,
        url: url.to_string(),
        plays: 0,
        added: now(),
        last: 0,
    };
    items.push(entry.clone());
    save(&items)?;
    Ok(entry)
}

pub fn touch(url: &str) {
    let mut items = load();
    if let Some(item) = items.iter_mut().find(|item| item.url == url) {
        item.plays += 1;
        item.last = now();
        let _ = save(&items);
    }
}
