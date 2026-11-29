use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecentItem {
    pub title: String,
    pub target: String,
    pub kind: String,
    #[serde(default)]
    pub count: u32,
    #[serde(default)]
    pub last: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    pub items: Vec<RecentItem>,
}

fn history_path() -> PathBuf {
    crate::config::app_dir().join("recent.json")
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 频率 + 新近度。次数封顶，避免一个老项目永远霸榜。
fn frecency_score(item: &RecentItem) -> i32 {
    let age = now_secs().saturating_sub(item.last);
    let recency = match age {
        0..=3_600 => 60,
        3_601..=86_400 => 40,
        86_401..=604_800 => 20,
        604_801..=2_592_000 => 8,
        _ => 0,
    };
    let uses = (item.count.min(20) as i32) * 4;
    (uses + recency).min(120)
}

impl History {
    pub fn load() -> Self {
        let Ok(text) = std::fs::read_to_string(history_path()) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    fn save(&self) {
        let path = history_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text);
        }
    }

    pub fn record(&mut self, title: &str, target: &str, kind: &str) {
        let now = now_secs();
        if let Some(index) = self.items.iter().position(|item| item.target == target) {
            let mut item = self.items.remove(index);
            item.count = item.count.saturating_add(1);
            item.last = now;
            item.title = title.to_string();
            item.kind = kind.to_string();
            self.items.insert(0, item);
        } else {
            self.items.insert(
                0,
                RecentItem {
                    title: title.to_string(),
                    target: target.to_string(),
                    kind: kind.to_string(),
                    count: 1,
                    last: now,
                },
            );
        }
        self.items.truncate(50);
        self.save();
    }

    /// 目标路径 → 加权分，搜索时直接查表。
    pub fn boosts(&self) -> HashMap<String, i32> {
        self.items
            .iter()
            .map(|item| (item.target.clone(), frecency_score(item)))
            .collect()
    }

    /// 空查询时按常用度排序，而不是单纯按最近使用时间。
    pub fn top_by_frecency(&self, n: usize) -> Vec<&RecentItem> {
        let mut items: Vec<&RecentItem> = self.items.iter().collect();
        items.sort_by(|a, b| {
            frecency_score(b)
                .cmp(&frecency_score(a))
                .then_with(|| b.last.cmp(&a.last))
        });
        items.truncate(n);
        items
    }
}
