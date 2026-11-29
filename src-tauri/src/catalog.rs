//! 应用目录：扫描开始菜单 / 桌面 / 内置系统程序。

use std::collections::HashSet;
use std::path::Path;
use std::time::Instant;

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppItem {
    pub name: String,
    pub target: String,
    pub kind: String,
    pub source: String,
}

pub struct Catalog {
    pub items: Vec<AppItem>,
    pub scan_ms: u64,
}

pub fn scan() -> Catalog {
    let started = Instant::now();
    let mut items: Vec<AppItem> = builtins();

    if let Ok(appdata) = std::env::var("APPDATA") {
        scan_dir(
            &Path::new(&appdata).join(r"Microsoft\Windows\Start Menu\Programs"),
            "startmenu",
            &mut items,
        );
    }
    if let Ok(program_data) = std::env::var("ProgramData") {
        scan_dir(
            &Path::new(&program_data).join(r"Microsoft\Windows\Start Menu\Programs"),
            "startmenu",
            &mut items,
        );
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        scan_dir(&Path::new(&profile).join("Desktop"), "desktop", &mut items);
    }

    let mut seen = HashSet::new();
    items.retain(|item| seen.insert(item.name.to_lowercase()));
    items.sort_by_key(|item| item.name.to_lowercase());

    for item in &items {
        if item.name.to_lowercase().contains("easyconnect") {
            eprintln!("[gsh] catalog easyconnect: {}", item.name);
        }
    }

    Catalog {
        items,
        scan_ms: started.elapsed().as_millis() as u64,
    }
}

fn builtins() -> Vec<AppItem> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let system32 = Path::new(&windir).join("System32");
    let mut out = Vec::new();

    let mut push = |name: &str, path: std::path::PathBuf| {
        if path.exists() {
            out.push(AppItem {
                name: name.to_string(),
                target: path.to_string_lossy().to_string(),
                kind: "app".into(),
                source: "builtin".into(),
            });
        }
    };

    push("终端", system32.join("cmd.exe"));
    push(
        "Windows PowerShell",
        system32.join(r"WindowsPowerShell\v1.0\powershell.exe"),
    );
    push("任务管理器", system32.join("Taskmgr.exe"));
    push("记事本", system32.join("notepad.exe"));
    push("计算器", system32.join("calc.exe"));
    push("画图", system32.join("mspaint.exe"));
    push("控制面板", system32.join("control.exe"));
    push("资源管理器", system32.join("explorer.exe"));

    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let wt = Path::new(&local).join(r"Microsoft\WindowsApps\wt.exe");
        if wt.exists() {
            out.push(AppItem {
                name: "Windows Terminal".into(),
                target: wt.to_string_lossy().to_string(),
                kind: "app".into(),
                source: "builtin".into(),
            });
        }
    }

    out
}

fn scan_dir(root: &Path, source: &str, out: &mut Vec<AppItem>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_dir(&path, source, out);
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "lnk" | "url" | "appref-ms" | "exe" | "bat" | "cmd") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if name.is_empty() || is_junk(&name) {
            continue;
        }
        out.push(AppItem {
            name,
            target: path.to_string_lossy().to_string(),
            kind: "app".into(),
            source: source.into(),
        });
    }
}

fn is_junk(name: &str) -> bool {
    let lower = name.to_lowercase();
    ["uninstall", "readme", "卸载", "帮助文档", "help"]
        .iter()
        .any(|keyword| lower.contains(keyword))
}
