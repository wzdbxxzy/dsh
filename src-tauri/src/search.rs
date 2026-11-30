use std::collections::{HashMap, HashSet};
use std::path::Path;

use nucleo_matcher::{Config as NucleoConfig, Matcher, Utf32Str};
use serde::Serialize;

use crate::actions::Action;
use crate::catalog::AppItem;
use crate::config::Config;
use crate::fileindex::FileIndex;
use crate::history::History;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub target: String,
    pub kind: String,
    pub source: String,
    pub score: i32,
}

const SETTINGS: &[(&str, &str)] = &[
    ("显示设置", "ms-settings:display"),
    ("声音设置", "ms-settings:sound"),
    ("网络和 Internet", "ms-settings:network"),
    ("已安装的应用", "ms-settings:appsfeatures"),
    ("Windows 更新", "ms-settings:windowsupdate"),
    ("电源和电池", "ms-settings:powersleep"),
    ("蓝牙和设备", "ms-settings:bluetooth"),
    ("隐私和安全性", "ms-settings:privacy"),
    ("默认应用", "ms-settings:defaultapps"),
    ("存储感知", "ms-settings:storagesense"),
];

pub fn search_all(
    apps: &[AppItem],
    files: &FileIndex,
    history: &History,
    config: &Config,
    actions: &[Action],
    query: &str,
    limit: usize,
) -> Vec<Hit> {
    let limit = limit.clamp(1, 200);
    let query = query.trim();

    if query.is_empty() {
        return empty_query(apps, history, config, actions, limit);
    }

    if let Some(prompt) = oc_prompt(query) {
        return opencode_hit(&prompt);
    }

    if let Some(prompt) = ai_prompt(query) {
        return agent_hit(&prompt);
    }

    if let Some((url, title)) = add_music_query(query) {
        return add_music_hit(&url, &title);
    }

    if let Some((title, category, value)) = add_clip_query(query) {
        return add_clip_hit(&title, &category, &value);
    }

    if let Some(filter) = clips_query(query) {
        return clips_hits(filter);
    }

    if let Some(filter) = music_query(query) {
        return music_hits(filter);
    }

    if let Some((action, args)) = crate::actions::find(actions, query) {
        return action_results(action, &args);
    }

    if let Some(rest) = query.strip_prefix('>') {
        return shell_hit(rest.trim());
    }
    if let Some(rest) = query.strip_prefix("??") {
        return web_hit(rest.trim());
    }
    if let Some(rest) = query.strip_prefix('$') {
        return settings_hits(rest.trim(), limit);
    }
    if query.starts_with(':') {
        return Vec::new();
    }

    let mut hits = Vec::new();
    // 直接输入/粘贴一个存在的文件路径（比如 L:\out\tts.wav）时，第一行就是打开它
    if let Some(hit) = path_hit(query) {
        return vec![hit];
    }
    if let Some(hit) = url_hit(query) {
        hits.push(hit);
    }
    hits.extend(fuzzy(
        apps,
        files,
        &history.boosts(),
        query,
        limit.saturating_sub(hits.len()),
    ));
    hits
}

fn ai_prompt(query: &str) -> Option<String> {
    let lower = query.to_lowercase();
    for prefix in ["ai:", "ai：", "ai "] {
        if lower.starts_with(prefix) {
            return Some(query[prefix.len()..].trim().to_string());
        }
    }
    None
}

fn agent_hit(prompt: &str) -> Vec<Hit> {
    if prompt.is_empty() {
        return vec![hint("输入要交给后台 Agent 的任务，例如 ai: 把桌面的截图按日期整理")];
    }
    vec![Hit {
        id: "agent".into(),
        title: format!("后台 Agent：{prompt}"),
        subtitle: "无头运行 OpenCode，回车开始；:tasks 看进度".into(),
        target: prompt.to_string(),
        kind: "agent".into(),
        source: "builtin".into(),
        score: 0,
    }]
}

fn add_music_query(query: &str) -> Option<(String, String)> {
    let lower = query.to_lowercase();
    for prefix in ["addmusic ", "加音乐 ", "添加音乐 "] {
        if lower.starts_with(prefix) {
            let rest = query[prefix.len()..].trim();
            let (url, title) = match rest.split_once(' ') {
                Some((url, title)) => (url, title.trim()),
                None => (rest, ""),
            };
            return Some((url.to_string(), title.to_string()));
        }
    }
    None
}

fn add_music_hit(url: &str, title: &str) -> Vec<Hit> {
    if url.is_empty() {
        return vec![hint("用法：addmusic https://b23.tv/xxxx 轻松英文歌")];
    }
    let name = if title.is_empty() { "未命名" } else { title };
    vec![Hit {
        id: "music-add".into(),
        title: format!("添加音乐：{name}"),
        subtitle: format!("{url} · 回车保存到音乐库"),
        target: format!("{url}\n{title}"),
        kind: "music-add".into(),
        source: "builtin".into(),
        score: 0,
    }]
}

fn add_clip_query(query: &str) -> Option<(String, String, String)> {
    let lower = query.to_lowercase();
    for prefix in ["addclip ", "存剪切板 ", "存剪贴板 "] {
        if lower.starts_with(prefix) {
            let rest = query[prefix.len()..].trim();
            // 语法：addclip 标题 | 分类 | 内容          （分类可省略，写两个 |）
            let parts: Vec<&str> = rest.split('|').map(str::trim).collect();
            return Some(match parts.len() {
                0 => (String::new(), String::new(), String::new()),
                1 => (String::new(), String::new(), parts[0].to_string()),
                2 => (parts[0].to_string(), String::new(), parts[1].to_string()),
                _ => (
                    parts[0].to_string(),
                    parts[1].to_string(),
                    parts[2..].join(" | "),
                ),
            });
        }
    }
    None
}

fn add_clip_hit(title: &str, category: &str, value: &str) -> Vec<Hit> {
    if value.trim().is_empty() {
        return vec![hint("用法：addclip 标题 | 分类 | 内容（分类可空）")];
    }
    let (preview, _) = crate::clips::preview_of(value);
    let shown_title = if title.is_empty() { "（未命名）" } else { title };
    vec![Hit {
        id: "clip-add".into(),
        title: format!("保存到快速粘贴：{shown_title}"),
        subtitle: format!(
            "{} · {preview}",
            if category.is_empty() { "其它" } else { category }
        ),
        target: format!("{title}\n{category}\n{value}"),
        kind: "clip-add".into(),
        source: "builtin".into(),
        score: 0,
    }]
}

fn clips_query(query: &str) -> Option<&str> {
    let lower = query.to_lowercase();
    for prefix in ["clip", "粘贴", "剪切板", "剪贴板"] {
        if lower == prefix {
            return Some("");
        }
        if lower.starts_with(&format!("{prefix} ")) {
            return Some(query[prefix.len() + 1..].trim());
        }
    }
    None
}

fn clips_hits(filter: &str) -> Vec<Hit> {
    let wanted = filter.to_lowercase();
    let mut items: Vec<crate::clips::ClipView> = crate::clips::load().iter().map(crate::clips::view).collect();
    if !wanted.is_empty() {
        items.retain(|item| {
            item.title.to_lowercase().contains(&wanted)
                || item.category.to_lowercase().contains(&wanted)
        });
    }
    items.sort_by(|a, b| b.uses.cmp(&a.uses).then_with(|| a.title.cmp(&b.title)));

    let mut hits: Vec<Hit> = Vec::new();

    // 第一条永远是「保存当前剪贴板」，不用敲 addclip 也能存
    if wanted.is_empty() {
        hits.push(Hit {
            id: "clip-save".into(),
            title: "保存当前剪贴板到快速粘贴".into(),
            subtitle: "把剪贴板里的文字存成一条记录".into(),
            target: String::new(),
            kind: "clip-save".into(),
            source: "builtin".into(),
            score: 0,
        });
    }

    if items.is_empty() {
        if wanted.is_empty() {
            hits.push(hint("还没有记录；先用 Ctrl+C 复制内容，再回车保存"));
        } else {
            hits.push(hint("没有匹配的快速粘贴内容"));
        }
        return hits;
    }

    hits.extend(items.into_iter().map(|item| Hit {
        id: format!("clip:{}", item.id),
        title: item.title,
        // 第二行放内容本身（长内容截断），方便确认存的是不是想要的那条
        subtitle: format!(
            "{} · 用过 {} 次 · {}",
            item.category,
            item.uses,
            item.preview
        ),
        target: item.id,
        kind: "clip".into(),
        source: "builtin".into(),
        score: 0,
    }));
    hits
}

fn music_query(query: &str) -> Option<&str> {    let lower = query.to_lowercase();
    for prefix in ["music", "音乐"] {
        if lower == prefix {
            return Some("");
        }
        if lower.starts_with(&format!("{prefix} ")) {
            return Some(query[prefix.len() + 1..].trim());
        }
    }
    None
}

fn music_hits(filter: &str) -> Vec<Hit> {
    let wanted = filter.to_lowercase();
    let mut rows: Vec<Hit> = crate::music::load()
        .into_iter()
        .filter(|item| {
            wanted.is_empty()
                || item.title.to_lowercase().contains(&wanted)
                || item.url.to_lowercase().contains(&wanted)
        })
        .map(|item| Hit {
            id: format!("music:{}", item.url),
            title: item.title,
            subtitle: format!("音乐 · 播放 {} 次 · 回车后台播放", item.plays),
            target: item.url,
            kind: "music".into(),
            source: "builtin".into(),
            score: 0,
        })
        .collect();

    if rows.is_empty() {
        rows.push(hint(if wanted.is_empty() {
            "音乐库是空的；用 addmusic <url> <名字> 添加"
        } else {
            "没有匹配的音乐"
        }));
    }
    rows
}

fn is_domain(text: &str) -> bool {
    let host = text
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(text)
        .split(':')
        .next()
        .unwrap_or(text);
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    if labels.iter().all(|label| {
        !label.is_empty() && label.chars().all(|ch| ch.is_ascii_digit())
    }) {
        return labels.len() == 4;
    }
    let tld = labels[labels.len() - 1];
    tld.len() >= 2
        && tld.chars().all(|ch| ch.is_ascii_alphabetic())
        && labels.iter().all(|label| {
            !label.is_empty()
                && label
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
        })
}

fn path_hit(query: &str) -> Option<Hit> {
    let raw = query.trim().trim_matches('"').trim_matches('\'');
    if raw.len() < 3 || raw.contains('\n') {
        return None;
    }
    let looks_like_path = raw.contains(":\\")
        || raw.contains(":/")
        || raw.starts_with("\\\\")
        || raw.starts_with(".\\")
        || raw.contains('\\');
    if !looks_like_path {
        return None;
    }

    let path = Path::new(raw);
    if !path.exists() {
        return None;
    }

    let title = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| raw.to_string());
    let is_dir = path.is_dir();
    let parent = path
        .parent()
        .map(|parent| parent.to_string_lossy().to_string())
        .unwrap_or_default();
    let subtitle = if is_dir {
        format!("文件夹 · {parent}")
    } else {
        format!("{} · {parent}", file_kind_label(path))
    };

    Some(Hit {
        id: format!("path:{raw}"),
        title,
        subtitle,
        target: raw.to_string(),
        kind: if is_dir { "dir".into() } else { "file".into() },
        source: "builtin".into(),
        score: 0,
    })
}

fn file_kind_label(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "wav" | "mp3" | "flac" | "m4a" | "ogg" | "aac" | "opus" => "音频",
        "mp4" | "mkv" | "mov" | "avi" | "webm" => "视频",
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" => "图片",
        "pdf" => "PDF",
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" => "文档",
        "zip" | "7z" | "rar" | "gz" => "压缩包",
        "exe" | "bat" | "cmd" | "ps1" => "程序",
        "py" | "rs" | "ts" | "js" | "json" | "toml" | "yaml" | "yml" | "sql" => "代码",
        _ => "文件",
    }
}

fn url_hit(query: &str) -> Option<Hit> {
    if query.chars().any(char::is_whitespace) {
        return None;
    }
    let lower = query.to_lowercase();
    let url = if lower.starts_with("http://") || lower.starts_with("https://") {
        query.to_string()
    } else if is_domain(query) {
        format!("https://{query}")
    } else {
        return None;
    };
    Some(Hit {
        id: format!("url:{url}"),
        title: format!("打开 {url}"),
        subtitle: "在默认浏览器中访问".into(),
        target: url,
        kind: "url".into(),
        source: "builtin".into(),
        score: 0,
    })
}

fn oc_prompt(query: &str) -> Option<String> {
    let lower = query.to_lowercase();
    for prefix in ["oc:", "oc：", "oc "] {
        if lower.starts_with(prefix) {
            return Some(query[prefix.len()..].trim().to_string());
        }
    }
    None
}

fn opencode_hit(prompt: &str) -> Vec<Hit> {
    if prompt.is_empty() {
        return vec![hint("输入要交给 OpenCode 的任务，例如 oc: 清理C盘临时文件")];
    }
    vec![Hit {
        id: "opencode".into(),
        title: format!("OpenCode：{prompt}"),
        subtitle: "在终端里打开并发送（可继续补充指令）".into(),
        target: prompt.to_string(),
        kind: "opencode".into(),
        source: "builtin".into(),
        score: 0,
    }]
}

fn action_results(action: &Action, args: &str) -> Vec<Hit> {
    if !action.choices.is_empty() {
        return action
            .choices
            .iter()
            .enumerate()
            .map(|(index, choice)| Hit {
                id: format!("choice:{}:{index}", action.id),
                title: choice.label.clone(),
                subtitle: if choice.description.is_empty() {
                    choice.value.clone()
                } else {
                    format!("{} · {}", choice.value, choice.description)
                },
                target: choice.value.clone(),
                kind: "copy".into(),
                source: "action".into(),
                score: 0,
            })
            .collect();
    }

    if let Some(scan) = &action.scan {
        let files = crate::actions::scan_files(scan);
        let (head, tail) = match args.trim().split_once(char::is_whitespace) {
            Some((head, tail)) => (head, tail.trim()),
            None => (args.trim(), ""),
        };
        let is_path = head.contains('\\') || head.contains('/');
        if !is_path && !head.starts_with('-') {
            let filter = head.to_lowercase();
            let mut rows = Vec::new();
            for path in files {
                let stem = path
                    .file_stem()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default();
                if !filter.is_empty() && !stem.to_lowercase().contains(&filter) {
                    continue;
                }
                let parent = path
                    .parent()
                    .map(|parent| parent.to_string_lossy().to_string())
                    .unwrap_or_default();
                let target = if tail.is_empty() {
                    format!("{} {}", action.id, path.display())
                } else {
                    format!("{} {} {}", action.id, path.display(), tail)
                };
                rows.push(Hit {
                    id: format!("script:{}", path.display()),
                    title: stem,
                    subtitle: format!("脚本 · {}", compact_dir(&parent)),
                    target,
                    kind: "action".into(),
                    source: "action".into(),
                    score: 0,
                });
            }
            if !rows.is_empty() {
                return rows;
            }
        }
    }

    let mut hits = vec![action_hit(action, args)];

    if !action.params.is_empty() && (args.is_empty() || args.starts_with("--")) {
        for param in &action.params {
            let default = action
                .defaults
                .get(&param.key)
                .cloned()
                .unwrap_or_default();
            let label = if param.label.is_empty() {
                param.description.clone()
            } else {
                format!("{} · {}", param.label, param.description)
            };
            hits.push(Hit {
                id: format!("param:{}:{}", action.id, param.key),
                title: format!("--{}", param.key),
                subtitle: if default.is_empty() {
                    label
                } else {
                    format!("{label} · 默认: {default}")
                },
                target: format!("{} --{} ", action.id, param.key),
                kind: "param".into(),
                source: "action".into(),
                score: 0,
            });
        }
    }

    hits
}

fn action_hit(action: &Action, args: &str) -> Hit {    Hit {
        id: format!("action:{}", action.id),
        title: action.title.clone(),
        subtitle: if args.is_empty() {
            action.description.clone()
        } else {
            format!("{} {}", action.id, args)
        },
        target: if args.is_empty() {
            action.id.clone()
        } else {
            format!("{} {}", action.id, args)
        },
        kind: "action".into(),
        source: "action".into(),
        score: 0,
    }
}

fn shell_hit(command: &str) -> Vec<Hit> {
    if command.is_empty() {
        return vec![hint("输入要执行的命令，例如 > git status")];
    }
    vec![Hit {
        id: "shell".into(),
        title: command.to_string(),
        subtitle: "在 PowerShell 中执行".into(),
        target: command.to_string(),
        kind: "shell".into(),
        source: "builtin".into(),
        score: 0,
    }]
}

fn web_hit(query: &str) -> Vec<Hit> {
    if query.is_empty() {
        return vec![hint("输入要搜索的网页内容，例如 ?? rust async")];
    }
    vec![Hit {
        id: "web".into(),
        title: format!("搜索网页：{query}"),
        subtitle: "用默认浏览器打开 Bing".into(),
        target: query.to_string(),
        kind: "web".into(),
        source: "builtin".into(),
        score: 0,
    }]
}

fn settings_hits(query: &str, limit: usize) -> Vec<Hit> {
    let needle = query.to_lowercase();
    SETTINGS
        .iter()
        .filter(|(name, _)| needle.is_empty() || name.to_lowercase().contains(&needle))
        .take(limit)
        .map(|(name, uri)| Hit {
            id: format!("setting:{uri}"),
            title: (*name).to_string(),
            subtitle: "Windows 设置".into(),
            target: (*uri).to_string(),
            kind: "setting".into(),
            source: "builtin".into(),
            score: 0,
        })
        .collect()
}

fn hint(text: &str) -> Hit {
    Hit {
        id: "hint".into(),
        title: text.to_string(),
        subtitle: String::new(),
        target: String::new(),
        kind: "hint".into(),
        source: "builtin".into(),
        score: 0,
    }
}

fn empty_query(
    apps: &[AppItem],
    history: &History,
    config: &Config,
    actions: &[Action],
    limit: usize,
) -> Vec<Hit> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let boosts = history.boosts();

    for item in &config.pinned {
        if seen.insert(item.target.clone()) {
            out.push(Hit {
                id: format!("pin:{}", item.target),
                title: item.title.clone(),
                subtitle: format!("固定 · {}", parent_label(&item.target)),
                target: item.target.clone(),
                kind: item.kind.clone(),
                source: "pinned".into(),
                score: 3000,
            });
        }
    }

    for recent in history.top_by_frecency(12) {
        if seen.insert(recent.target.clone()) {
            out.push(Hit {
                id: format!("recent:{}", recent.target),
                title: recent.title.clone(),
                subtitle: format!("最近 · {}", parent_label(&recent.target)),
                target: recent.target.clone(),
                kind: recent.kind.clone(),
                source: "recent".into(),
                score: 2000,
            });
        }
    }

    // 空查询只列「真正用过的应用」：动作（gen、fofa…）和最近打开过的应用，按常用度排序；
    // 没用过的应用等用户输入后再搜。
    let mut frequent: Vec<(i32, Hit)> = Vec::new();
    for action in actions {
        let boost = boosts.get(&action.id).copied().unwrap_or(0);
        if boost <= 0 {
            continue;
        }
        frequent.push((
            boost,
            Hit {
                id: format!("action:{}", action.id),
                title: action.title.clone(),
                subtitle: format!("动作 · {}", action.aliases.first().cloned().unwrap_or_else(|| action.id.clone())),
                target: action.id.clone(),
                kind: "action".into(),
                source: "app".into(),
                score: boost,
            },
        ));
    }
    for app in apps {
        let boost = boosts.get(&app.target).copied().unwrap_or(0);
        if boost <= 0 {
            continue;
        }
        frequent.push((
            boost,
            Hit {
                id: format!("app:{}", app.target),
                title: app.name.clone(),
                subtitle: parent_label(&app.target),
                target: app.target.clone(),
                kind: app.kind.clone(),
                source: "app".into(),
                score: boost,
            },
        ));
    }
    frequent.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
    for (_, hit) in frequent {
        if out.len() >= limit {
            break;
        }
        if seen.insert(hit.target.clone()) {
            out.push(hit);
        }
    }

    out.truncate(limit);
    out
}

fn fuzzy(
    apps: &[AppItem],
    files: &FileIndex,
    boosts: &HashMap<String, i32>,
    query: &str,
    limit: usize,
) -> Vec<Hit> {
    let mut matcher = Matcher::new(NucleoConfig::DEFAULT);
    let mut needle_buf = Vec::new();
    let mut haystack_buf = Vec::new();
    let needle = Utf32Str::new(query, &mut needle_buf);

    let first = query.chars().next().map(|c| c.to_ascii_lowercase());
    let search_path = query.contains('\\') || query.contains('/');

    let mut scored: Vec<(i32, u8, Hit)> = Vec::new();

    for app in apps {
        let stem = Path::new(&app.target)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();

        let mut best = {
            let haystack = Utf32Str::new(&app.name, &mut haystack_buf);
            matcher.fuzzy_match_greedy(haystack, needle)
        };
        if !stem.is_empty() {
            let haystack = Utf32Str::new(&stem, &mut haystack_buf);
            if let Some(score) = matcher.fuzzy_match_greedy(haystack, needle) {
                best = Some(best.map_or(score, |current| current.max(score)));
            }
        }
        if let Some(parent) = Path::new(&app.target)
            .parent()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().to_string())
        {
            let haystack = Utf32Str::new(&parent, &mut haystack_buf);
            if let Some(score) = matcher.fuzzy_match_greedy(haystack, needle) {
                best = Some(best.map_or(score, |current| current.max(score)));
            }
        }

        if let Some(score) = best {
            let boost = boosts.get(&app.target).copied().unwrap_or(0);
            scored.push((
                score as i32 + 20 + boost,
                0,
                Hit {
                    id: format!("app:{}", app.target),
                    title: app.name.clone(),
                    subtitle: parent_label(&app.target),
                    target: app.target.clone(),
                    kind: app.kind.clone(),
                    source: "app".into(),
                    score: score as i32 + boost,
                },
            ));
        }
    }

    for entry in &files.entries {
        if !search_path {
            if let Some(ch) = first {
                if ch.is_ascii_alphanumeric() && !entry.name_lower.contains(ch) {
                    continue;
                }
            }
        }

        let haystack_text: &str = if search_path {
            &entry.path
        } else {
            &entry.name_lower
        };
        let haystack = Utf32Str::new(haystack_text, &mut haystack_buf);
        if let Some(score) = matcher.fuzzy_match_greedy(haystack, needle) {
            let title = entry
                .path
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or("")
                .to_string();
            let boost = boosts.get(&entry.path).copied().unwrap_or(0);
            // 可执行文件优先于文件夹：想打开 v2ray 时应该给 v2ray.exe，而不是它所在目录
            let ext_boost = if entry.is_dir {
                -12
            } else if entry.path.to_lowercase().ends_with(".exe") {
                12
            } else if matches!(
                entry.path.rsplit('.').next().unwrap_or("").to_lowercase().as_str(),
                "bat" | "cmd" | "ps1" | "lnk"
            ) {
                6
            } else {
                0
            };
            scored.push((
                score as i32 + boost + ext_boost,
                1,
                Hit {
                    id: format!("file:{}", entry.path),
                    title,
                    subtitle: parent_label(&entry.path),
                    target: entry.path.clone(),
                    kind: if entry.is_dir { "dir".into() } else { "file".into() },
                    source: "file".into(),
                    score: score as i32 + boost + ext_boost,
                },
            ));
        }
    }

    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.title.cmp(&b.2.title))
    });

    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(limit);
    for (score, _, hit) in scored {
        if !seen.insert(hit.target.clone()) {
            continue;
        }
        out.push(Hit { score, ..hit });
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn parent_label(path: &str) -> String {
    let parent = Path::new(path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    compact_dir(&parent)
}

fn compact_dir(path: &str) -> String {
    let parts: Vec<&str> = path
        .split(['\\', '/'])
        .filter(|segment| !segment.is_empty())
        .collect();
    if parts.len() <= 2 {
        return path.to_string();
    }
    format!("…\\{}", parts[parts.len() - 2..].join("\\"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fileindex::{FileEntry, FileIndex};
    use crate::history::{now_secs, History, RecentItem};

    fn file(path: &str) -> FileEntry {
        let name = path.rsplit(['\\', '/']).next().unwrap_or("").to_string();
        FileEntry {
            path: path.into(),
            name_lower: name.to_lowercase(),
            is_dir: false,
        }
    }

    #[test]
    fn frecency_puts_frequently_opened_file_first() {
        let files = FileIndex {
            entries: vec![file(r"C:\a\report.md"), file(r"D:\b\report.md")],
        };
        let history = History {
            items: vec![RecentItem {
                title: "report.md".into(),
                target: r"D:\b\report.md".into(),
                kind: "file".into(),
                count: 9,
                last: now_secs(),
            }],
        };
        let config = Config::default();
        let hits = search_all(&[], &files, &history, &config, &[], "report", 10);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].target, r"D:\b\report.md");
    }

    #[test]
    fn app_matches_by_executable_stem() {
        let apps = vec![AppItem {
            name: "\u{8bb0}\u{4e8b}\u{672c}".into(),
            target: r"C:\Windows\System32\notepad.exe".into(),
            kind: "app".into(),
            source: "builtin".into(),
        }];
        let config = Config::default();
        let history = History::default();
        let files = FileIndex::default();
        let hits = search_all(&apps, &files, &history, &config, &[], "notepad", 10);
        assert_eq!(
            hits.first().map(|hit| hit.target.as_str()),
            Some(r"C:\Windows\System32\notepad.exe")
        );
    }

    #[test]
    fn oc_prefix_creates_opencode_action() {
        let config = Config::default();
        let hits = search_all(
            &[],
            &FileIndex::default(),
            &History::default(),
            &config,
            &[],
            "oc: \u{6e05}\u{7406}C\u{76d8}",
            10,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, "opencode");
        assert_eq!(hits[0].target, "\u{6e05}\u{7406}C\u{76d8}");
    }

    #[test]
    fn action_alias_matches_with_args() {
        let action = Action {
            id: "genimage".into(),
            title: "生成人像".into(),
            aliases: vec!["genImage".into()],
            description: String::new(),
            positional: Some("prompt".into()),
            defaults: HashMap::new(),
            choices: Vec::new(),
            scan: None,
            params: Vec::new(),
            steps: Vec::new(),
        };
        let config = Config::default();
        let hits = search_all(
            &[],
            &FileIndex::default(),
            &History::default(),
            &config,
            &[action],
            "genImage --prompt \"a cat\"",
            10,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, "action");
        assert_eq!(hits[0].target, "genimage --prompt \"a cat\"");
    }

    #[test]
    fn varied_queries_do_not_panic() {
        let files = FileIndex {
            entries: vec![
                file(r"C:\a\index.html"),
                file(r"C:\b\README.md"),
                file("D:\\\u{9879}\u{76ee}\\\u{62a5}\u{544a}2026.md"),
            ],
        };
        let apps = vec![AppItem {
            name: "\u{8bb0}\u{4e8b}\u{672c}".into(),
            target: r"C:\Windows\System32\notepad.exe".into(),
            kind: "app".into(),
            source: "builtin".into(),
        }];
        let history = History::default();
        let config = Config::default();
        let queries = [
            "a", "A", "ab", "AB", "a_b", "index", "INDEX", "readme", "R",
            "\u{4e2d}\u{6587}", "\u{62a5}\u{544a}", "\u{9879}\u{76ee}", "\u{4e2d}\u{6587}abc",
            "zzz", "!", " ", "-", "_", "notepad", "Notepad", "not", "np", "html", "md",
        ];
        for query in queries {
            let _ = search_all(&apps, &files, &history, &config, &[], query, 20);
        }
    }
}
