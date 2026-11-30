mod actions;
mod catalog;
mod config;
mod fileindex;
mod history;
mod music;
mod clips;
mod search;

use std::io::Read;
use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use catalog::AppItem;
use config::{Config, PinnedItem};
use fileindex::FileIndex;
use history::History;
use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tauri_plugin_opener::OpenerExt;

struct AppState {
    apps: Vec<AppItem>,
    actions: Vec<actions::Action>,
    files: Arc<RwLock<FileIndex>>,
    history: Mutex<History>,
    config: Mutex<Config>,
    hotkey: Mutex<String>,
    game_mode: AtomicBool,
    scanning: Arc<AtomicBool>,
    shown: AtomicBool,
    shown_at: Mutex<Option<Instant>>,
    focus_retries: AtomicU8,
    started: Instant,
    tasks: Mutex<Vec<TaskInfo>>,
}

#[cfg(windows)]
fn foreground_info() -> String {    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowTextW,
    };

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return "none".into();
        }
        let mut title = [0u16; 256];
        let title_len = GetWindowTextW(hwnd, &mut title);
        let mut class = [0u16; 256];
        let class_len = GetClassNameW(hwnd, &mut class);
        format!(
            "\"{}\" [{}]",
            String::from_utf16_lossy(&title[..title_len as usize]),
            String::from_utf16_lossy(&class[..class_len as usize])
        )
    }
}

#[cfg(not(windows))]
fn foreground_info() -> String {
    String::new()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Stats {
    app_count: usize,
    file_count: usize,
    scanning: bool,
    hotkey: String,
    autostart: bool,
    game_mode: bool,
    tasks_running: usize,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskInfo {
    id: String,
    title: String,
    status: String,
    pid: u32,
    started: u64,
    ended: u64,
    exit_code: Option<i32>,
    log: String,
    tail: String,
    session: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PreviewData {
    title: String,
    subtitle: String,
    text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShellResult {
    code: i32,
    stdout: String,
    stderr: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ActionResult {
    output: String,
    message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ParamView {
    key: String,
    label: String,
    description: String,
    value: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ActionForm {
    id: String,
    title: String,
    description: String,
    positional: Option<String>,
    params: Vec<ParamView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ImageItem {
    name: String,
    path: String,
    size: u64,
    modified: u64,
}

#[tauri::command]
fn search_items(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Vec<search::Hit> {
    let files = state.files.read().unwrap();
    let history = state.history.lock().unwrap();
    let config = state.config.lock().unwrap();
    search::search_all(
        &state.apps,
        &files,
        &history,
        &config,
        &state.actions,
        &query,
        limit.unwrap_or(60),
    )
}

#[tauri::command]
fn stats(state: State<'_, AppState>) -> Stats {
    Stats {
        app_count: state.apps.len(),
        file_count: state.files.read().map(|f| f.entries.len()).unwrap_or(0),
        scanning: state.scanning.load(Ordering::SeqCst),
        hotkey: state.hotkey.lock().unwrap().clone(),
        autostart: state.config.lock().unwrap().autostart,
        game_mode: state.game_mode.load(Ordering::SeqCst),
        tasks_running: state
            .tasks
            .lock()
            .map(|tasks| tasks.iter().filter(|task| task.status == "running").count())
            .unwrap_or(0),
    }
}

#[tauri::command]
fn open_hit(
    app: AppHandle,
    state: State<'_, AppState>,
    target: String,
    title: String,
    action: String,
    kind: String,
) -> Result<(), String> {
    match action.as_str() {
        "copy" => {
            let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
            clipboard.set_text(target).map_err(|e| e.to_string())?;
            return Ok(());
        }
        "reveal" => app
            .opener()
            .reveal_item_in_dir(Path::new(&target))
            .map_err(|e| e.to_string())?,
        "admin" => run_as_admin(&target)?,
        "action" => {
            let found = state
                .actions
                .iter()
                .find(|item| item.id.eq_ignore_ascii_case(&target))
                .cloned()
                .ok_or_else(|| format!("找不到动作：{target}"))?;
            let all = state.actions.clone();
            let outcome = actions::run(&found, "", &all).map_err(|e| e.to_string())?;
            state.history.lock().unwrap().record(&title, &target, "action");
            eprintln!(
                "[gsh] action from empty list: {target} {:?}",
                outcome.messages
            );
            return Ok(());
        }
        _ => {
            if kind == "opencode" {
                launch_opencode(&target)?;
            } else if kind == "url" || kind == "web-open" {
                app.opener()
                    .open_url(target.clone(), None::<&str>)
                    .map_err(|e| e.to_string())?;
            } else if kind == "web" {
                let url = format!(
                    "https://www.bing.com/search?q={}",
                    percent_encode(&target)
                );
                app.opener()
                    .open_url(url, None::<&str>)
                    .map_err(|e| e.to_string())?;
            } else if kind == "setting" {
                app.opener()
                    .open_url(target.clone(), None::<&str>)
                    .map_err(|e| e.to_string())?;
            } else {
                // Windows 11 的 .wav/.mp3 默认关联是商店里的 Microsoft Media Player，
                // 从常驻进程直接 ShellExecute 常常静默失败，交给 explorer 打开更稳
                let ext = target.to_lowercase().rsplit('.').next().unwrap_or("").to_string();
                let is_audio = matches!(
                    ext.as_str(),
                    "wav" | "mp3" | "flac" | "m4a" | "ogg" | "aac" | "opus" | "wma"
                );
                if is_audio {
                    let mut cmd = Command::new("explorer.exe");
                    cmd.arg(&target);
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        cmd.creation_flags(0x0800_0000);
                    }
                    if cmd.spawn().is_ok() {
                        eprintln!("[gsh] open audio via explorer: {target}");
                        state.history.lock().unwrap().record(&title, &target, "file");
                        hide_main(&app);
                        return Ok(());
                    }
                }
                app.opener()
                    .open_path(target.clone(), None::<&str>)
                    .map_err(|e| e.to_string())?;
            }
        }
    }

    if matches!(kind.as_str(), "app" | "file" | "dir") {
        state.history.lock().unwrap().record(&title, &target, &kind);
    }

    eprintln!("[gsh] hide after open");
    hide_main(&app);
    Ok(())
}

#[tauri::command]
fn preview_item(target: String, kind: String) -> PreviewData {
    if matches!(kind.as_str(), "shell" | "web" | "setting" | "hint") {
        return PreviewData {
            title: file_name_of(&target),
            subtitle: String::new(),
            text: "无可预览内容".into(),
        };
    }

    // 音频文件：预览只给提示，回车交给默认播放器
    let lower = target.to_lowercase();
    if matches!(
        lower.rsplit('.').next().unwrap_or(""),
        "wav" | "mp3" | "flac" | "m4a" | "ogg" | "aac" | "opus"
    ) {
        let meta = std::fs::metadata(&target).ok();
        return PreviewData {
            title: file_name_of(&target),
            subtitle: meta.as_ref().map(|m| human_size(m.len())).unwrap_or_default(),
            text: "音频文件 · 回车用默认播放器打开".into(),
        };
    }

    let path = Path::new(&target);
    let title = file_name_of(&target);

    if kind == "dir" || path.is_dir() {
        let mut names: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten().take(200) {
                let name = entry.file_name().to_string_lossy().to_string();
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    names.push(format!("{name}/"));
                } else {
                    names.push(name);
                }
            }
        }
        names.sort();
        names.truncate(60);
        return PreviewData {
            title,
            subtitle: "目录".into(),
            text: if names.is_empty() {
                "（空目录）".into()
            } else {
                names.join("\n")
            },
        };
    }

    let meta = std::fs::metadata(path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let subtitle = format!("{} · {}", human_size(size), modified_label(meta.as_ref()));

    if is_text_file(&target) && size <= 512 * 1024 {
        if let Ok(file) = std::fs::File::open(path) {
            let mut buffer = vec![0u8; 16 * 1024];
            let read = file.take(16 * 1024).read(&mut buffer).unwrap_or(0);
            let text = String::from_utf8_lossy(&buffer[..read]).to_string();
            return PreviewData {
                title,
                subtitle,
                text,
            };
        }
    }

    PreviewData {
        title,
        subtitle,
        text: "（二进制文件，未预览）".into(),
    }
}

#[tauri::command]
async fn run_shell(command: String) -> Result<ShellResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut process = std::process::Command::new("powershell");
        process.args(["-NoProfile", "-NonInteractive", "-Command", &command]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            process.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let output = process.output().map_err(|e| e.to_string())?;
        Ok::<ShellResult, String>(ShellResult {
            code: output.status.code().unwrap_or(-1),
            stdout: truncate(&String::from_utf8_lossy(&output.stdout), 200_000),
            stderr: truncate(&String::from_utf8_lossy(&output.stderr), 50_000),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn run_action(
    state: State<'_, AppState>,
    target: String,
) -> Result<ActionResult, String> {
    let (id, args) = match target.split_once(' ') {
        Some((id, args)) => (id, args.trim()),
        None => (target.as_str(), ""),
    };

    let action = state
        .actions
        .iter()
        .find(|action| action.id.eq_ignore_ascii_case(id))
        .cloned()
        .ok_or_else(|| format!("找不到动作：{id}"))?;
    let all = state.actions.clone();
    let args = args.to_string();

    let outcome = tauri::async_runtime::spawn_blocking(move || actions::run(&action, &args, &all))
        .await
        .map_err(|err| err.to_string())??;

    Ok(ActionResult {
        output: outcome.output,
        message: outcome.messages.join("\n"),
    })
}

fn tasks_dir() -> std::path::PathBuf {
    crate::config::app_dir().join("tasks")
}

fn tail_of(path: &Path, lines: usize, max_bytes: u64) -> String {
    let readable = readable_log(path, max_bytes);
    let recent: Vec<&String> = readable.iter().rev().take(lines).collect();
    recent
        .into_iter()
        .rev()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n")
}

/// 把 JSON 事件流转成可读文本：只保留模型输出和错误，跳过步骤/计费/工具调用等噪音。
fn readable_log(path: &Path, max_bytes: u64) -> Vec<String> {
    use std::io::{Read as _, Seek, SeekFrom};

    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let start = len.saturating_sub(max_bytes);
    let _ = file.seek(SeekFrom::Start(start));
    let mut buf = Vec::new();
    let _ = file.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);

    let mut readable: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('{') {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
                let kind = value.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if kind == "error" {
                    let message = value
                        .pointer("/error/message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("执行出错");
                    readable.push(format!("[错误] {message}"));
                } else if kind == "tool_use" {
                    let tool = value.pointer("/part/tool").and_then(|v| v.as_str()).unwrap_or("tool");
                    readable.push(format!("[工具] {tool}"));
                } else if let Some(part) = value.pointer("/part/text").and_then(|v| v.as_str()) {
                    readable.push(part.to_string());
                }
                continue;
            }
        }
        readable.push(trimmed.to_string());
    }
    readable
}

/// 从磁盘上的任务日志推断状态：最后一条事件是 step_finish/stop 或报错，就算已结束。
fn log_summary(id: &str, path: &Path) -> Option<TaskInfo> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let mtime = modified
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let now = crate::music::now();

    let lines = readable_log(path, 64 * 1024);
    let tail: String = lines
        .iter()
        .rev()
        .take(4)
        .rev()
        .map(|s| s.replace('\n', " "))
        .collect::<Vec<_>>()
        .join("\n");

    let first_line = lines.first().cloned().unwrap_or_default();
    let title = first_line.chars().take(60).collect::<String>();
    let title = if title.trim().is_empty() {
        format!("任务 {id}")
    } else {
        title
    };

    // 最后一条原始事件决定状态
    let mut last_type = String::new();
    if let Ok(text) = std::fs::read_to_string(path) {
        for line in text.lines() {
            let trimmed = line.trim();
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
                let kind = value.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if kind == "error" {
                    last_type = "error".into();
                } else if kind == "step_finish"
                    && value.pointer("/part/reason").and_then(|v| v.as_str()) == Some("stop")
                {
                    last_type = "stop".into();
                }
            }
        }
    }

    let status = match last_type.as_str() {
        "stop" => "done",
        "error" => "failed",
        _ if now.saturating_sub(mtime) < 180 => "running",
        _ => "stopped",
    };

    Some(TaskInfo {
        id: id.to_string(),
        title,
        status: status.to_string(),
        pid: 0,
        started: mtime.saturating_sub(1),
        ended: mtime,
        exit_code: None,
        log: path.to_string_lossy().to_string(),
        tail,
        session: String::new(),
    })
}

/// 读磁盘上的任务日志；已在内存里的任务以内存状态为准。
fn disk_tasks(skip: &[String]) -> Vec<TaskInfo> {
    let mut items = Vec::new();
    let Ok(entries) = std::fs::read_dir(tasks_dir()) else {
        return items;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("log") {
            continue;
        }
        let Some(id) = path.file_stem().map(|s| s.to_string_lossy().to_string()) else {
            continue;
        };
        if skip.iter().any(|s| s == &id) {
            continue;
        }
        if let Some(info) = log_summary(&id, &path) {
            items.push(info);
        }
    }
    items
}

/// 清理旧的已结束任务：保留最近 `keep` 个日志，其余已结束的删掉。
fn prune_tasks(live: &[String], keep: usize) -> usize {
    let Ok(entries) = std::fs::read_dir(tasks_dir()) else {
        return 0;
    };
    let mut logs: Vec<(u64, std::path::PathBuf, String, bool)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("log") {
            continue;
        }
        let id = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let mtime = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let running = live.iter().any(|s| s == &id)
            || crate::music::now().saturating_sub(mtime) < 180;
        logs.push((mtime, path, id, running));
    }
    logs.sort_by(|a, b| b.0.cmp(&a.0));
    let mut removed = 0;
    for (index, (_, path, _, running)) in logs.iter().enumerate() {
        if index < keep || *running {
            continue;
        }
        if std::fs::remove_file(path).is_ok() {
            removed += 1;
        }
    }
    removed
}

fn spawn_task(app: &AppHandle, title: &str, mut cmd: Command) -> Result<String, String> {
    let dir = tasks_dir();
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let id = format!("t{stamp}");
    let log_path = dir.join(format!("{id}.log"));
    let out = std::fs::File::create(&log_path).map_err(|err| err.to_string())?;
    let err = out.try_clone().map_err(|err| err.to_string())?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let mut child = cmd.spawn().map_err(|err| format!("启动任务失败：{err}"))?;    let pid = child.id();
    let info = TaskInfo {
        id: id.clone(),
        title: title.to_string(),
        status: "running".into(),
        pid,
        started: music::now(),
        ended: 0,
        exit_code: None,
        log: log_path.to_string_lossy().to_string(),
        tail: String::new(),
        session: String::new(),
    };
    if let Some(state) = app.try_state::<AppState>() {
        state.tasks.lock().unwrap().push(info);
    }

    let handle = app.clone();
    let task_id = id.clone();
    std::thread::spawn(move || {
        let status = child.wait();
        if let Some(state) = handle.try_state::<AppState>() {
            if let Ok(mut tasks) = state.tasks.lock() {
                if let Some(task) = tasks.iter_mut().find(|task| task.id == task_id) {
                    if task.status == "running" {
                        match status {
                            Ok(code) if code.success() => {
                                task.status = "done".into();
                                task.exit_code = code.code();
                            }
                            Ok(code) => {
                                task.status = "failed".into();
                                task.exit_code = code.code();
                            }
                            Err(_) => task.status = "failed".into(),
                        }
                        task.ended = music::now();
                    }
                }
            }
        }
        let _ = handle.emit("gsh://tasks", ());
    });

    let _ = app.emit("gsh://tasks", ());
    Ok(id)
}

#[tauri::command]
fn task_forget(state: State<'_, AppState>, id: String) -> Result<(), String> {
    if let Ok(mut tasks) = state.tasks.lock() {
        let running = tasks
            .iter()
            .find(|task| task.id == id)
            .map(|task| task.status == "running" || task.status == "waiting")
            .unwrap_or(false);
        if running {
            return Err("任务还在运行，先按 Del 停止".into());
        }
        tasks.retain(|task| task.id != id);
    }
    let path = tasks_dir().join(format!("{id}.log"));
    if path.exists() {
        std::fs::remove_file(&path).map_err(|err| err.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn task_list(state: State<'_, AppState>) -> Vec<TaskInfo> {
    let mut tasks: Vec<TaskInfo> = state
        .tasks
        .lock()
        .unwrap()
        .iter()
        .rev()
        .cloned()
        .collect();

    for task in &mut tasks {
        task.tail = tail_of(Path::new(&task.log), 20, 6000);
        if task.status == "running" {
            if let Ok(meta) = std::fs::metadata(Path::new(&task.log)) {
                if let Ok(modified) = meta.modified() {
                    if modified
                        .elapsed()
                        .map(|age| age.as_secs() > 120)
                        .unwrap_or(false)
                    {
                        task.status = "waiting".into();
                    }
                }
            }
        }
    }

    // 补上磁盘上的历史任务（gsh 重启后内存里是空的）
    let live: Vec<String> = tasks.iter().map(|task| task.id.clone()).collect();
    let mut history = disk_tasks(&live);
    prune_tasks(&live, 20);
    let _ = &mut history;
    tasks.extend(history);

    tasks.sort_by(|a, b| b.started.cmp(&a.started));
    tasks.truncate(30);
    tasks
}

#[tauri::command]
fn task_stop(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let pid = state
        .tasks
        .lock()
        .unwrap()
        .iter()
        .find(|task| task.id == id)
        .map(|task| task.pid)
        .ok_or("任务不存在")?;
    let mut cmd = Command::new("taskkill");
    cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let _ = cmd.output();
    if let Ok(mut tasks) = state.tasks.lock() {
        if let Some(task) = tasks.iter_mut().find(|task| task.id == id) {
            if task.status == "running" {
                task.status = "stopped".into();
                task.ended = music::now();
            }
        }
    }
    Ok(())
}

#[tauri::command]
fn music_add(url: String, title: String) -> Result<String, String> {
    let entry = music::add(&url, &title)?;
    Ok(format!("已添加：{}", entry.title))
}

#[tauri::command]
fn music_play(app: AppHandle, url: String, title: String) -> Result<String, String> {
    let safe = url.replace('"', "%22");
    let line = format!(
        "yt-dlp --no-playlist -f bestaudio -o - \"{safe}\" | ffplay -nodisp -autoexit -loglevel error -"
    );
    let mut cmd = Command::new("cmd");
    cmd.args(["/c", &line]);
    let id = spawn_task(&app, &format!("音乐 · {title}"), cmd)?;
    music::touch(&url);
    Ok(id)
}

#[tauri::command]
fn agent_start(app: AppHandle, prompt: String, auto: Option<bool>) -> Result<String, String> {
    let cli = find_opencode_cli().ok_or("找不到 OpenCode CLI，请确认桌面版已安装")?;
    let short: String = prompt.chars().take(30).collect();
    let mut cmd = Command::new(cli);
    cmd.arg("run")
        .arg("--format")
        .arg("json")
        .arg("--title")
        .arg(format!("gsh: {short}"));
    if auto.unwrap_or(true) {
        cmd.arg("--auto");
    }
    // 一次性后台任务：明确要求它不要停下来问人
    let full = format!(
        "这是一次性后台任务：不要向我提问，也不要等待确认；遇到不确定的地方按最稳妥的方式自行判断并继续；完成后用几句话总结做了什么。任务：{prompt}"
    );
    cmd.arg(&full);
    if let Ok(home) = std::env::var("USERPROFILE") {
        cmd.current_dir(home);
    }
    let id = spawn_task(&app, &format!("AI · {short}"), cmd)?;

    let handle = app.clone();
    let task_id = id.clone();
    std::thread::spawn(move || {
        let path = tasks_dir().join(format!("{task_id}.log"));
        for _ in 0..60 {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Some(session) = extract_session(&text) {
                    if let Some(state) = handle.try_state::<AppState>() {
                        if let Ok(mut tasks) = state.tasks.lock() {
                            if let Some(task) = tasks.iter_mut().find(|task| task.id == task_id) {
                                task.session = session;
                            }
                        }
                    }
                    let _ = handle.emit("gsh://tasks", ());
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });

    Ok(id)
}

fn extract_session(text: &str) -> Option<String> {
    const KEY: &str = "\"sessionID\":\"";
    let pos = text.find(KEY)?;
    let rest = &text[pos + KEY.len()..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

#[tauri::command]
fn task_attach(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let session = state
        .tasks
        .lock()
        .unwrap()
        .iter()
        .find(|task| task.id == id)
        .map(|task| task.session.clone())
        .ok_or("任务不存在")?;
    if session.is_empty() {
        return Err("这个任务没有可接管的会话".into());
    }
    let cli = find_opencode_cli().ok_or("找不到 OpenCode CLI")?;
    let mut cmd = Command::new("wt.exe");
    cmd.args(["-w", "0", "new-tab", "--title", "OpenCode", "--"]);
    cmd.arg(cli);
    cmd.args(["--session", &session]);
    if let Ok(home) = std::env::var("USERPROFILE") {
        cmd.current_dir(home);
    }
    cmd.spawn()
        .map_err(|err| format!("打开终端失败：{err}"))?;
    Ok(())
}

#[tauri::command]
fn task_reply(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    text: String,
) -> Result<String, String> {
    let session = state
        .tasks
        .lock()
        .unwrap()
        .iter()
        .find(|task| task.id == id)
        .map(|task| task.session.clone())
        .ok_or("任务不存在")?;
    if session.is_empty() {
        return Err("这个任务没有可回复的会话".into());
    }
    let cli = find_opencode_cli().ok_or("找不到 OpenCode CLI")?;
    let short: String = text.chars().take(24).collect();
    let mut cmd = Command::new(cli);
    cmd.arg("run")
        .arg("--format")
        .arg("json")
        .arg("--auto")
        .arg("--session")
        .arg(&session)
        .arg(&text);
    if let Ok(home) = std::env::var("USERPROFILE") {
        cmd.current_dir(home);
    }
    spawn_task(&app, &format!("回复 · {short}"), cmd)
}

#[tauri::command]
fn action_form(state: State<'_, AppState>, id: String) -> Option<ActionForm> {
    let action = state
        .actions
        .iter()
        .find(|action| action.id.eq_ignore_ascii_case(&id))?;
    let params = action
        .params
        .iter()
        .map(|param| ParamView {
            key: param.key.clone(),
            label: param.label.clone(),
            description: param.description.clone(),
            value: action.defaults.get(&param.key).cloned().unwrap_or_default(),
        })
        .collect();
    Some(ActionForm {
        id: action.id.clone(),
        title: action.title.clone(),
        description: action.description.clone(),
        positional: action.positional.clone(),
        params,
    })
}

#[tauri::command]
fn preview_action(
    state: State<'_, AppState>,
    id: String,
    values: HashMap<String, String>,
) -> Result<String, String> {
    let action = state
        .actions
        .iter()
        .find(|action| action.id.eq_ignore_ascii_case(&id))
        .ok_or_else(|| format!("找不到动作：{id}"))?;
    Ok(actions::preview(action, &values).join("\n"))
}

#[tauri::command]
async fn run_action_values(
    state: State<'_, AppState>,
    id: String,
    values: HashMap<String, String>,
) -> Result<ActionResult, String> {
    let action = state
        .actions
        .iter()
        .find(|action| action.id.eq_ignore_ascii_case(&id))
        .cloned()
        .ok_or_else(|| format!("找不到动作：{id}"))?;
    let all = state.actions.clone();

    let outcome =
        tauri::async_runtime::spawn_blocking(move || actions::run_values(&action, &values, &all))
            .await
            .map_err(|err| err.to_string())??;

    Ok(ActionResult {
        output: outcome.output,
        message: outcome.messages.join("\n"),
    })
}

#[tauri::command]
fn run_terminal(command: String) -> Result<(), String> {
    actions::open_terminal(&command)
}

#[tauri::command]
fn list_images(dir: String, limit: Option<usize>) -> Vec<ImageItem> {
    let mut items = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return items;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let modified = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        items.push(ImageItem {
            name: path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default(),
            path: path.to_string_lossy().to_string(),
            size: meta.len(),
            modified,
        });
    }
    items.sort_by(|a, b| b.modified.cmp(&a.modified));
    items.truncate(limit.unwrap_or(24));
    items
}

#[tauri::command]
fn image_data(path: String) -> Result<String, String> {
    let file = Path::new(&path);
    let meta = std::fs::metadata(file).map_err(|err| err.to_string())?;
    if meta.len() > 12 * 1024 * 1024 {
        return Err("图片超过 12MB，直接在资源管理器里看吧".into());
    }
    let bytes = std::fs::read(file).map_err(|err| err.to_string())?;
    let ext = file
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        _ => "image/png",
    };
    Ok(format!("data:{mime};base64,{}", base64_encode(&bytes)))
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0b11) << 4) | (b1 >> 4)] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((b1 & 0b1111) << 2) | (b2 >> 6)] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[b2 & 0b111111] as char
        } else {
            '='
        });
    }
    out
}

#[tauri::command]
fn clips_list() -> Vec<clips::ClipView> {
    let mut items: Vec<clips::ClipView> = clips::load().iter().map(clips::view).collect();
    items.sort_by(|a, b| b.uses.cmp(&a.uses).then_with(|| a.title.cmp(&b.title)));
    items
}

#[tauri::command]
fn clip_add(title: String, category: String, value: String) -> Result<String, String> {
    let entry = clips::add(&title, &category, &value)?;
    Ok(format!("已保存：{}", entry.title))
}

#[tauri::command]
fn clip_current() -> Result<String, String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    let text = clipboard.get_text().map_err(|e| format!("读取剪贴板失败：{e}"))?;
    if text.trim().is_empty() {
        return Err("剪贴板是空的".into());
    }
    let title: String = text
        .trim()
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(24)
        .collect();
    let entry = clips::add(&title, "剪贴板", &text)?;
    Ok(format!("已保存：{}", entry.title))
}

#[tauri::command]
fn clip_preview(id: String) -> Result<String, String> {
    let items = clips::load();
    let entry = items
        .iter()
        .find(|item| item.id == id)
        .ok_or("剪贴板条目不存在")?;
    Ok(format!(
        "[{}/{}]\n{}",
        entry.category, entry.title, entry.value
    ))
}

#[tauri::command]
fn clip_copy(id: String) -> Result<String, String> {
    let entry = clips::get(&id)?;
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard
        .set_text(entry.value.clone())
        .map_err(|e| e.to_string())?;
    Ok(format!("已复制：{}", entry.title))
}

#[tauri::command]
fn clip_remove(id: String) -> Result<(), String> {
    clips::remove(&id)
}

#[tauri::command]
fn clip_set_category(id: String, category: String) -> Result<(), String> {
    clips::set_category(&id, &category)
}

#[tauri::command]
fn gsh_command(app: AppHandle, state: State<'_, AppState>, command: String) -> Result<String, String> {
    let trimmed = command.trim();
    let mut parts = trimmed.split_whitespace();
    let name = parts.next().unwrap_or("");

    match name {
        "autostart" => {
            let on = matches!(parts.next(), Some("on") | Some("1") | Some("true"));
            config::set_autostart(on)?;
            let mut config = state.config.lock().unwrap();
            config.autostart = on;
            config.save();
            Ok(if on {
                "已开启开机自启".into()
            } else {
                "已关闭开机自启".into()
            })
        }
        "reindex" => {
            let (roots, max_files) = {
                let config = state.config.lock().unwrap();
                (config.roots.clone(), config.max_files)
            };
            spawn_scan(
                app.clone(),
                state.files.clone(),
                state.scanning.clone(),
                roots,
                max_files,
            );
            Ok("已开始重建索引".into())
        }
        "addroot" => {
            let path = trimmed["addroot".len()..].trim().trim_matches('"');
            if path.is_empty() {
                return Err("用法：:addroot D:\\Projects".into());
            }
            if !Path::new(path).is_dir() {
                return Err(format!("目录不存在：{path}"));
            }
            let (roots, max_files) = {
                let mut config = state.config.lock().unwrap();
                if !config.roots.iter().any(|root| root.eq_ignore_ascii_case(path)) {
                    config.roots.push(path.to_string());
                    config.save();
                }
                (config.roots.clone(), config.max_files)
            };
            spawn_scan(
                app.clone(),
                state.files.clone(),
                state.scanning.clone(),
                roots,
                max_files,
            );
            Ok(format!("已添加索引目录：{path}"))
        }
        "game" => {
            let on = matches!(parts.next(), Some("on"));
            if on {
                let _ = app.global_shortcut().unregister_all();
            } else {
                let hotkey = register_hotkey(&app);
                *state.hotkey.lock().unwrap() = hotkey;
            }
            state.game_mode.store(on, Ordering::SeqCst);
            Ok(if on {
                "游戏模式：热键已暂停".into()
            } else {
                "游戏模式已关闭".into()
            })
        }
        "middle" => {
            let on = matches!(parts.next(), Some("on") | Some("1") | Some("true"));
            set_middle_click(&app, on);
            let mut config = state.config.lock().unwrap();
            config.middle_click = on;
            config.save();
            Ok(if on {
                "中键弹出：已开启".into()
            } else {
                "中键弹出：已关闭".into()
            })
        }
        "quit" => {
            app.exit(0);
            Ok("已退出".into())
        }
        _ => Ok(
            "可用命令：:tasks  :autostart on|off  :middle on|off  :reindex  :addroot <目录>  :game on|off  :quit"
                .into(),
        ),
    }
}

#[tauri::command]
fn toggle_pin(state: State<'_, AppState>, target: String, title: String, kind: String) -> bool {
    let mut config = state.config.lock().unwrap();
    let pinned = if let Some(index) = config.pinned.iter().position(|item| item.target == target) {
        config.pinned.remove(index);
        false
    } else {
        config.pinned.push(PinnedItem {
            title,
            target,
            kind,
        });
        true
    };
    config.save();
    pinned
}

#[tauri::command]
fn hide_window(app: AppHandle) {
    eprintln!("[gsh] hide_window command");
    hide_main(&app);
}

fn show_at_cursor(app: &AppHandle) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    let window = match app.get_webview_window("main") {
        Some(window) => window,
        None => return,
    };

    // 已经显示时：只做「隐藏」，绝不能先挪位置/抢焦点，否则按下中键的瞬间会闪一下旧窗口
    if app
        .try_state::<AppState>()
        .map(|state| state.shown.load(Ordering::SeqCst))
        .unwrap_or(false)
    {
        toggle_window(app);
        return;
    }

    let mut point = POINT::default();
    let has_cursor = unsafe { GetCursorPos(&mut point) }.is_ok();
    let Ok(size) = window.outer_size() else {
        toggle_window(app);
        return;
    };

    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };

    if has_cursor {
        let w = size.width as i32;
        let h = size.height as i32;
        let mut x = point.x - w / 2;
        let mut y = point.y - h / 2;
        if screen_w > 0 {
            x = x.clamp(0, (screen_w - w).max(0));
        }
        if screen_h > 0 {
            y = y.clamp(0, (screen_h - h).max(0));
        }
        let _ = window.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(x, y)));
    }
    toggle_window(app);
}

fn register_hotkey(app: &AppHandle) -> String {
    let _ = app.global_shortcut().unregister_all();

    let candidates = [
        (Shortcut::new(Some(Modifiers::ALT), Code::Space), "Alt+Space"),
        (
            Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Space),
            "Ctrl+Alt+Space",
        ),
    ];

    for (shortcut, label) in candidates {
        if app.global_shortcut().register(shortcut).is_ok() {
            return label.to_string();
        }
    }
    "未注册".to_string()
}

/// 鼠标中键：在鼠标位置弹出窗口。需要低级鼠标钩子（WH_MOUSE_LL），
/// 注册失败（被其它软件占用）时静默跳过。
#[cfg(windows)]
fn install_middle_click_hook(app: &AppHandle) -> bool {
    use std::sync::OnceLock;
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, SetWindowsHookExW, WH_MOUSE_LL};

    static APP: OnceLock<AppHandle> = OnceLock::new();
    let _ = APP.set(app.clone());

    unsafe extern "system" fn proc(
        code: i32,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        // 0x0207 = WM_MBUTTONDOWN
        if code >= 0
            && wparam.0 as u32 == 0x0207
            && MIDDLE_ENABLED.load(std::sync::atomic::Ordering::SeqCst)
        {
            if let Some(handle) = APP.get() {
                let h = handle.clone();
                let _ = handle.run_on_main_thread(move || show_at_cursor(&h));
            }
        }
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    // HHOOK 必须在拥有消息循环的线程上生效；这里挂到独立线程并保持其消息循环。
    static KEEP: OnceLock<std::thread::JoinHandle<()>> = OnceLock::new();
    let _ = KEEP.set(std::thread::spawn(move || {
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG};

        match unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(proc), None, 0) } {
            Ok(_hook) => {
                eprintln!(
                    "[gsh] middle-click hook ok (thread {})",
                    unsafe { GetCurrentThreadId() }
                );
                if !MIDDLE_ENABLED.load(std::sync::atomic::Ordering::SeqCst) {
                    eprintln!("[gsh] middle-click disabled by config");
                }
                let mut msg = MSG::default();
                while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {}
            }
            Err(err) => eprintln!("[gsh] middle-click hook failed: {err}"),
        }
    }));
    true
}

pub static MIDDLE_ENABLED: AtomicBool = AtomicBool::new(true);

/// 运行时开关中键弹出（:middle on|off 会同时写配置）。
#[cfg(windows)]
fn set_middle_click(_app: &AppHandle, enabled: bool) {
    MIDDLE_ENABLED.store(enabled, Ordering::SeqCst);
}

#[cfg(not(windows))]
fn set_middle_click(_app: &AppHandle, _enabled: bool) {
    MIDDLE_ENABLED.store(enabled, Ordering::SeqCst);
}

#[cfg(not(windows))]
fn install_middle_click_hook(_app: &AppHandle) -> bool {
    false
}

/// 强制把窗口拉到前台并拿到键盘焦点。
/// `set_focus()` 在 WebView2 还没完成激活时会静默失败，配合前台 foreground lock，
/// 结果就是"窗口出现了，但打字进不去"。AttachThreadInput 是绕过 foreground lock 的标准做法。
fn hide_main(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        state.shown.store(false, Ordering::SeqCst);
        if let Ok(mut shown_at) = state.shown_at.lock() {
            eprintln!(
                "[gsh +{}ms] hide_main (clear launch window)",
                state.started.elapsed().as_millis()
            );
            // 主动隐藏时清除启动窗口期标记，避免失焦处理器把窗口重新抢回来
            *shown_at = None;
        }
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
}

#[cfg(windows)]
fn activate(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
        ShowWindow, SwitchToThisWindow, SW_SHOW,
    };

    unsafe {
        let foreground = GetForegroundWindow();
        let foreground_thread = GetWindowThreadProcessId(foreground, None);
        let current = GetCurrentThreadId();
        let attach = foreground_thread != 0 && foreground_thread != current;

        if attach {
            let _ = AttachThreadInput(current, foreground_thread, true);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = BringWindowToTop(hwnd);
        let set_ok = SetForegroundWindow(hwnd).as_bool();
        SwitchToThisWindow(hwnd, true);
        if attach {
            let _ = AttachThreadInput(current, foreground_thread, false);
        }
        let now = GetForegroundWindow();
        eprintln!(
            "[gsh] force thread={current} fg_thread={foreground_thread} attach={attach} set_fg={set_ok} ours={}",
            now.0 == hwnd.0
        );
    }
}

#[cfg(windows)]
fn force_foreground(window: &tauri::WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        activate(hwnd);
    }
}

#[cfg(not(windows))]
fn force_foreground(_window: &tauri::WebviewWindow) {}

#[cfg(windows)]
fn attach_current_foreground_thread() {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    unsafe {
        let foreground = GetForegroundWindow();
        let foreground_thread = GetWindowThreadProcessId(foreground, None);
        let current = GetCurrentThreadId();
        if foreground_thread != 0 && foreground_thread != current {
            let _ = AttachThreadInput(current, foreground_thread, true);
        }
    }
}

#[cfg(not(windows))]
fn attach_current_foreground_thread() {}

fn toggle_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    let elapsed = app
        .try_state::<AppState>()
        .map(|state| state.started.elapsed().as_millis())
        .unwrap_or(0);

    // 用内部状态机而不是异步的窗口可见性：连点时不会读到滞后的状态
    let was_shown = app
        .try_state::<AppState>()
        .map(|state| state.shown.swap(false, Ordering::SeqCst))
        .unwrap_or(false);

    if was_shown {
        eprintln!("[gsh +{elapsed}ms] toggle -> hide");
        hide_main(app);
        return;
    }

    if let Some(state) = app.try_state::<AppState>() {
        state.shown.store(true, Ordering::SeqCst);
        if let Ok(mut shown_at) = state.shown_at.lock() {
            *shown_at = Some(Instant::now());
        }
        state.focus_retries.store(0, Ordering::SeqCst);
    }
    eprintln!("[gsh +{elapsed}ms] toggle -> show fg={}", foreground_info());

    // 显示 + 抢前台放在同一主线程任务里，避免先显示一帧再抢焦点造成闪烁。
    // 窗口隐藏过之后，系统会把前台焦点还给别的窗口（foreground lock），
    // 这时要把「原来的前台窗口线程」也 Attach 进来，否则 SetForegroundWindow 会被忽略，
    // 结果是窗口看得见但键盘焦点还在别的程序上，点外部也不会产生失焦事件。
    let _ = window.emit("gsh://shown", ());
    let main_window = window.clone();
    let _ = app.run_on_main_thread(move || {
        // 先把「当前前台窗口所在的线程」一起 Attach 进来，否则 SetForegroundWindow 会被系统忽略，
        // 窗口虽然显示出来，键盘焦点还在别的程序上，点外面就不会产生失焦事件。
        attach_current_foreground_thread();
        let _ = main_window.show();
        let _ = main_window.set_focus();
        force_foreground(&main_window);
    });

    let retry_app = app.clone();
    let retry_window = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        if !retry_window.is_visible().unwrap_or(false) {
            return;
        }
        // 已经拿到焦点就不要再次抢，避免窗口跳一下
        if retry_window.is_focused().unwrap_or(false) {
            return;
        }
        eprintln!("[gsh] retry activate");
        let _ = retry_app.run_on_main_thread(move || {
            let _ = retry_window.set_focus();
            force_foreground(&retry_window);
        });
    });
}

fn spawn_scan(
    app: AppHandle,
    files: Arc<RwLock<FileIndex>>,
    scanning: Arc<AtomicBool>,
    roots: Vec<String>,
    max_files: usize,
) {
    if scanning.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = app.emit("gsh://index-start", ());

    std::thread::spawn(move || {
        let started = Instant::now();
        let entries = fileindex::scan(&roots, max_files);
        let scan_ms = started.elapsed().as_millis() as u64;
        let count = entries.len();
        let scanned_at = history::now_secs();

        *files.write().unwrap() = FileIndex { entries };
        scanning.store(false, Ordering::SeqCst);

        if let Ok(index) = files.read() {
            fileindex::save_cache(&roots, &index.entries, scanned_at);
        }

        eprintln!("[gsh] 索引完成：{count} 项，{scan_ms}ms");
        let _ = app.emit(
            "gsh://index",
            serde_json::json!({ "count": count, "scanMs": scan_ms }),
        );
    });
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars).collect();
        out.push_str("\n…（输出已截断）");
        out
    }
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn file_name_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn modified_label(meta: Option<&std::fs::Metadata>) -> String {
    let Some(meta) = meta else {
        return String::new();
    };
    let Ok(modified) = meta.modified() else {
        return String::new();
    };
    let Ok(elapsed) = modified.elapsed() else {
        return String::new();
    };
    let days = elapsed.as_secs() / 86_400;
    if days == 0 {
        "今天".into()
    } else {
        format!("{days} 天前")
    }
}

fn is_text_file(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "txt"
            | "md"
            | "markdown"
            | "rs"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "json"
            | "toml"
            | "yaml"
            | "yml"
            | "py"
            | "go"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "cs"
            | "java"
            | "kt"
            | "html"
            | "css"
            | "scss"
            | "sh"
            | "ps1"
            | "bat"
            | "cmd"
            | "log"
            | "ini"
            | "cfg"
            | "conf"
            | "sql"
            | "csv"
            | "xml"
            | "vue"
            | "svelte"
            | "lock"
            | "gitignore"
            | "env"
    )
}

fn find_opencode_cli() -> Option<std::path::PathBuf> {
    use std::time::UNIX_EPOCH;

    let appdata = std::env::var("APPDATA").ok()?;
    let base = std::path::Path::new(&appdata).join(r"ai.opencode.desktop\cli");
    let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;

    for entry in std::fs::read_dir(base).ok()?.flatten() {
        let exe = entry.path().join("opencode-cli.exe");
        if !exe.exists() {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .unwrap_or(UNIX_EPOCH);
        if best
            .as_ref()
            .map(|(time, _)| modified > *time)
            .unwrap_or(true)
        {
            best = Some((modified, exe));
        }
    }

    best.map(|(_, path)| path)
}

fn launch_opencode(prompt: &str) -> Result<(), String> {
    let cli = find_opencode_cli().ok_or("找不到 OpenCode CLI，请确认桌面版已安装")?;

    let mut command = std::process::Command::new("wt.exe");
    command.args(["-w", "0", "new-tab", "--title", "OpenCode", "--"]);
    command.arg(cli);
    command.args(["--prompt", prompt]);
    if let Ok(home) = std::env::var("USERPROFILE") {
        command.current_dir(home);
    }

    command
        .spawn()
        .map_err(|err| format!("启动 OpenCode 失败: {err}"))?;
    Ok(())
}

#[cfg(windows)]
fn run_as_admin(path: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let operation: Vec<u16> = "runas\0".encode_utf16().collect();
    let file: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();

    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(operation.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    if result.0 as isize <= 32 {
        Err(format!("提权失败（错误码 {}）", result.0 as isize))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn run_as_admin(_path: &str) -> Result<(), String> {
    Err("仅 Windows 支持".into())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        toggle_window(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            let started = Instant::now();
            let config = Config::load();
            let catalog = catalog::scan();
            let apps = catalog.items;
            let app_scan_ms = catalog.scan_ms;
            let history = History::load();
            let actions = actions::load();
            let middle_click = config.middle_click;

            let files = Arc::new(RwLock::new(FileIndex::default()));
            let scanning = Arc::new(AtomicBool::new(false));

            let mut cache_loaded = false;
            if let Some((entries, scanned_at)) = fileindex::load_cache(&config.roots) {
                let count = entries.len();
                *files.write().unwrap() = FileIndex { entries };
                cache_loaded = true;
                let age = history::now_secs().saturating_sub(scanned_at);
                eprintln!("[gsh] 载入索引缓存 {count} 项（{age}s 前）");
                if age > 1800 {
                    spawn_scan(
                        app.handle().clone(),
                        files.clone(),
                        scanning.clone(),
                        config.roots.clone(),
                        config.max_files,
                    );
                }
            }
            if !cache_loaded {
                spawn_scan(
                    app.handle().clone(),
                    files.clone(),
                    scanning.clone(),
                    config.roots.clone(),
                    config.max_files,
                );
            }

            if config.autostart {
                if let Err(err) = config::set_autostart(true) {
                    eprintln!("[gsh] 开机自启写入失败：{err}");
                }
            }

            let hotkey = register_hotkey(app.handle());
            MIDDLE_ENABLED.store(middle_click, Ordering::SeqCst);
            install_middle_click_hook(app.handle());

            app.manage(AppState {
                apps,
                actions,
                files: files.clone(),
                history: Mutex::new(history),
                config: Mutex::new(config),
                hotkey: Mutex::new(hotkey.clone()),
                game_mode: AtomicBool::new(false),
                scanning,
                shown: AtomicBool::new(false),
                shown_at: Mutex::new(None),
                focus_retries: AtomicU8::new(0),
                started,
                tasks: Mutex::new(Vec::new()),
            });


            let state = app.state::<AppState>();
            eprintln!(
                "[gsh] {} 应用（{}ms），{} 索引目录，热键 {hotkey}，初始化 {}ms",
                state.apps.len(),
                app_scan_ms,
                state.config.lock().unwrap().roots.len(),
                started.elapsed().as_millis()
            );

            if let Some(icon) = app.default_window_icon().cloned() {
                let open = MenuItem::with_id(app, "open", "打开 gsh", true, None::<&str>)?;
                let quit = MenuItem::with_id(app, "quit", "退出 gsh", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&open, &quit])?;
                TrayIconBuilder::new()
                    .icon(icon)
                    .tooltip("gsh — quick launcher")
                    .menu(&menu)
                    .show_menu_on_left_click(false)
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "open" => toggle_window(app),
                        "quit" => app.exit(0),
                        _ => {}
                    })
                    .build(app)?;
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(true) => {
                if let Some(state) = window.try_state::<AppState>() {
                    eprintln!(
                        "[gsh +{}ms] focus=true fg={}",
                        state.started.elapsed().as_millis(),
                        foreground_info()
                    );
                }
            }
            // 失焦：永不自动隐藏。显示后 1.5s 内可抢回焦点，抵消激活抖动。
            WindowEvent::Focused(false) => {
        let Some(state) = window.try_state::<AppState>() else {
            return;
        };
        eprintln!(
            "[gsh +{}ms] focus=false fg={}",
            state.started.elapsed().as_millis(),
            foreground_info()
        );

        // 显示后 1.5s 内的失焦是激活抖动：抢回焦点，不隐藏；
        // 之后点击 gsh 之外再失焦就隐藏。
        let within_launch = state
            .shown_at
            .lock()
            .ok()
            .and_then(|at| *at)
            .map(|at| at.elapsed() < Duration::from_millis(1500))
            .unwrap_or(false);

        if within_launch {
            if state.focus_retries.fetch_add(1, Ordering::SeqCst) < 1 {
                eprintln!("[gsh +{}ms] refocus within launch", state.started.elapsed().as_millis());
                #[cfg(windows)]
                if let Ok(hwnd) = window.hwnd() {
                    activate(hwnd);
                }
            }
        }
        // 失焦不隐藏：窗口保持置顶，方便从别处复制内容再粘贴回来。
        // 收起只靠 Esc / Alt+Space / 中键 / 动作执行完。
    }
            WindowEvent::CloseRequested { api, .. } => {
                eprintln!("[gsh] close requested");
                api.prevent_close();
                hide_main(window.app_handle());
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            search_items,
            stats,
            open_hit,
            preview_item,
            run_shell,
            run_action,
            run_action_values,
            action_form,
            preview_action,
            run_terminal,
            list_images,
            image_data,
            task_list,
            task_stop,
            task_forget,
            task_attach,
            task_reply,
            agent_start,
            music_play,
            music_add,
            clips_list,
            clip_add,
            clip_current,
            clip_copy,
            clip_preview,
            clip_remove,
            clip_set_category,
            gsh_command,
            toggle_pin,
            hide_window
        ])
        .run(tauri::generate_context!())
        .expect("error while running gsh");
}
