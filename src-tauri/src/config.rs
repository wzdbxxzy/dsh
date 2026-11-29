use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PinnedItem {
    pub title: String,
    pub target: String,
    pub kind: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    /// 配置结构版本，用来给老用户补新默认值
    #[serde(default)]
    pub version: u32,
    /// 开机自启
    #[serde(default = "default_true")]
    pub autostart: bool,
    /// 建立索引的根目录
    #[serde(default = "default_roots")]
    pub roots: Vec<String>,
    /// 空查询时置顶的项目
    #[serde(default)]
    pub pinned: Vec<PinnedItem>,
    /// 索引条目上限，防止误加整个磁盘把内存吃光
    #[serde(default = "default_max_files")]
    pub max_files: usize,
    /// 鼠标中键在光标处弹出窗口（默认开）
    #[serde(default = "default_true")]
    pub middle_click: bool,
}

fn default_true() -> bool {
    true
}

fn default_max_files() -> usize {
    160_000
}

fn default_version() -> u32 {
    1
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: default_version(),
            autostart: true,
            roots: default_roots(),
            pinned: Vec::new(),
            max_files: default_max_files(),
            middle_click: true,
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            let config = Self::default();
            config.save();
            return config;
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(mut config) => {
                // 旧版本配置（没有 version）升级：只补新的根目录，不碰用户删掉的
                if config.version < 1 {
                    let known: HashSet<String> = ALL_ROOTS
                        .iter()
                        .map(|root| root.to_lowercase())
                        .collect();
                    config.roots.retain(|root| !known.contains(&root.to_lowercase()));
                    config.roots.extend(default_roots());
                    config.version = 1;
                    config.save();
                }
                config
            }
            Err(err) => {
                eprintln!("[gsh] config.json 解析失败（{err}），使用默认配置");
                Self::default()
            }
        }
    }

    pub fn save(&self) {
        let path = config_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text);
        }
    }
}

pub fn app_dir() -> PathBuf {
    base_dir("APPDATA")
}

pub fn local_dir() -> PathBuf {
    base_dir("LOCALAPPDATA")
}

fn base_dir(env: &str) -> PathBuf {
    let root = std::env::var(env).unwrap_or_else(|_| ".".into());
    PathBuf::from(root).join("gsh")
}

fn config_path() -> PathBuf {
    app_dir().join("config.json")
}

/// 所有可能自动加入的根目录（`default_roots` 返回的就是其中的子集），
/// 升级配置时用来区分"系统加的"和"用户自己加的/删掉的"。
const ALL_ROOTS: &[&str] = &[
    "Desktop",
    "Documents",
    "Downloads",
    "Pictures",
    "Music",
    "Videos",
    "Code",
    "code",
    "Projects",
    "projects",
    "Dev",
    "dev",
    "gitpro",
    "Workspace",
    "workspace",
    "src",
    "Work",
    "work",
];

/// 默认根目录：常用文件夹 + 各盘符下像工作区的目录。
/// 刻意不索引整个用户目录和各盘根目录——那是 Everything 的玩法，不适合"轻量"。
pub fn default_roots() -> Vec<String> {
    let mut roots: Vec<String> = Vec::new();

    if let Ok(profile) = std::env::var("USERPROFILE") {
        for sub in ["Desktop", "Documents", "Downloads", "Pictures"] {
            let path = Path::new(&profile).join(sub);
            if path.is_dir() {
                roots.push(path.to_string_lossy().to_string());
            }
        }
    }

    for letter in b'D'..=b'Z' {
        let base = format!("{}:\\", letter as char);
        if !Path::new(&base).is_dir() {
            continue;
        }
        for name in [
            "Code", "code", "Projects", "projects", "Dev", "dev", "gitpro", "Workspace",
            "workspace", "src", "Work", "work", "Desktop", "Downloads", "Documents", "Music",
            "Videos",
        ] {
            let path = format!("{base}{name}");
            if Path::new(&path).is_dir() {
                roots.push(path);
            }
        }
    }

    // 重要目录先扫描，保证配额先给工作区而不是 D:\Downloads。
    // 组 0：用户目录常用文件夹；组 1：各盘的代码目录；组 2：其它。
    let profile_lower = std::env::var("USERPROFILE")
        .map(|p| p.to_lowercase())
        .unwrap_or_default();
    let priority = |path: &str| -> u8 {
        if !profile_lower.is_empty() && path.to_lowercase().starts_with(&profile_lower) {
            return 0;
        }
        let name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        match name.as_str() {
            "code" | "projects" | "dev" | "gitpro" | "workspace" | "src" | "work" => 1,
            _ => 2,
        }
    };

    roots.sort_by_key(|root| (priority(root), root.to_lowercase()));

    // Windows 路径大小写不敏感：L:\Code 和 L:\code 是同一个目录，必须按小写去重
    let mut seen = HashSet::new();
    roots.retain(|root| seen.insert(root.to_lowercase()));
    roots
}

#[cfg(windows)]
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
        .map_err(|e| e.to_string())?;

    if enabled {
        let value = format!("\"{}\"", exe.display());
        key.set_value("gsh", &value).map_err(|e| e.to_string())?;
    } else {
        let _ = key.delete_value("gsh");
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_autostart(_enabled: bool) -> Result<(), String> {
    Ok(())
}
