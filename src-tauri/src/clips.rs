use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClipEntry {
    pub id: String,
    pub title: String,
    pub category: String,
    pub value: String,
    #[serde(default)]
    pub uses: u32,
    #[serde(default)]
    pub added: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipView {
    pub id: String,
    pub title: String,
    pub category: String,
    pub preview: String,
    pub kind: String,
    pub uses: u32,
}

pub fn path() -> PathBuf {
    crate::config::app_dir().join("clips.json")
}

pub fn now() -> u64 {
    crate::music::now()
}

pub fn load() -> Vec<ClipEntry> {
    let Ok(text) = std::fs::read_to_string(path()) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn save(items: &[ClipEntry]) -> Result<(), String> {
    if let Some(dir) = path().parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text = serde_json::to_string_pretty(items).map_err(|e| e.to_string())?;
    std::fs::write(path(), text).map_err(|e| e.to_string())
}

/// 脱敏预览：短内容直接显示，长内容截断，疑似密钥只显示头尾。
pub fn preview_of(value: &str) -> (String, String) {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return ("（空）".into(), "empty".into());
    }
    if trimmed.chars().all(|ch| ch.is_ascii_digit()) && trimmed.chars().count() >= 7 {
        let mask = format!("****{}", &trimmed[trimmed.len().saturating_sub(4)..]);
        return (format!("{} 位号码 · {mask}", trimmed.chars().count()), "secret".into());
    }
    let head: String = trimmed.chars().take(60).collect();
    if trimmed.chars().count() > 60 {
        return (format!("{head}…（{} 字）", trimmed.chars().count()), "text".into());
    }
    (trimmed.replace('\n', " "), "text".into())
}

pub fn view(entry: &ClipEntry) -> ClipView {
    let (preview, kind) = preview_of(&entry.value);
    ClipView {
        id: entry.id.clone(),
        title: entry.title.clone(),
        category: entry.category.clone(),
        preview,
        kind,
        uses: entry.uses,
    }
}

pub fn add(title: &str, category: &str, value: &str) -> Result<ClipEntry, String> {
    if value.trim().is_empty() {
        return Err("内容是空的".into());
    }
    let mut items = load();
    let title = if title.trim().is_empty() {
        preview_of(value).0.chars().take(24).collect::<String>()
    } else {
        title.trim().to_string()
    };
    if let Some(existing) = items.iter_mut().find(|item| item.value == value) {
        existing.title = title.clone();
        if !category.trim().is_empty() {
            existing.category = category.trim().to_string();
        }
        let updated = existing.clone();
        save(&items)?;
        return Ok(updated);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let entry = ClipEntry {
        id: format!("c{stamp}"),
        title,
        category: if category.trim().is_empty() {
            "其它".into()
        } else {
            category.trim().to_string()
        },
        value: value.to_string(),
        uses: 0,
        added: now(),
    };
    items.push(entry.clone());
    save(&items)?;
    Ok(entry)
}

pub fn get(id: &str) -> Result<ClipEntry, String> {
    let mut items = load();
    let position = items
        .iter()
        .position(|item| item.id == id)
        .ok_or("剪贴板条目不存在")?;
    let entry = items[position].clone();
    items[position].uses += 1;
    let _ = save(&items);
    Ok(entry)
}

pub fn remove(id: &str) -> Result<(), String> {
    let mut items = load();
    let before = items.len();
    items.retain(|item| item.id != id);
    if items.len() == before {
        return Err("剪贴板条目不存在".into());
    }
    save(&items)
}

pub fn set_category(id: &str, category: &str) -> Result<(), String> {
    let mut items = load();
    let entry = items
        .iter_mut()
        .find(|item| item.id == id)
        .ok_or("剪贴板条目不存在")?;
    entry.category = if category.trim().is_empty() {
        "其它".into()
    } else {
        category.trim().to_string()
    };
    let entry = entry.clone();
    save(&items)?;
    let _ = entry;
    Ok(())
}
