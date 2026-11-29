use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct FileEntry {
    pub path: String,
    pub name_lower: String,
    pub is_dir: bool,
}

#[derive(Default)]
pub struct FileIndex {
    pub entries: Vec<FileEntry>,
}

const MAGIC: &[u8; 8] = b"GSHIDX01";
const MAX_ENTRIES: usize = 2_000_000;

pub fn cache_path() -> PathBuf {
    crate::config::local_dir().join("index.bin")
}

fn is_excluded_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "node_modules"
            | ".git"
            | "target"
            | "appdata"
            | ".cargo"
            | ".rustup"
            | "scoop"
            | ".venv"
            | "venv"
            | "__pycache__"
            | ".next"
            | ".nuxt"
            | ".cache"
            | ".conda"
            | ".gradle"
            | ".m2"
            | ".ollama"
            | ".modelscope"
            | ".pnpm-store"
            | "$recycle.bin"
            | "system volume information"
    )
}

/// 广度优先扫描：每个根目录有独立配额，先铺满浅层再往下走。
/// 这样不会因为某个大子树（比如 evidence/、runs/）把全局预算吃光，
/// 导致其它项目目录完全搜不到。
pub fn scan(roots: &[String], max: usize) -> Vec<FileEntry> {
    if roots.is_empty() {
        return Vec::new();
    }
    let quota = (max / roots.len()).max(2_000);
    let mut out = Vec::with_capacity(quota.saturating_mul(roots.len()).min(max));
    for root in roots {
        scan_root(Path::new(root), quota, &mut out);
    }
    out
}

fn scan_root(root: &Path, quota: usize, out: &mut Vec<FileEntry>) {
    if !root.is_dir() {
        return;
    }

    let mut queue: VecDeque<PathBuf> = VecDeque::new();
    queue.push_back(root.to_path_buf());
    let mut taken = 0usize;

    while let Some(dir) = queue.pop_front() {
        if taken >= quota {
            break;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if taken >= quota {
                break;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().to_string();
            if name.is_empty() {
                continue;
            }
            let path = entry.path();

            if file_type.is_dir() {
                if is_excluded_name(&name) {
                    continue;
                }
                queue.push_back(path.clone());
            } else if !file_type.is_file() {
                continue;
            }

            out.push(FileEntry {
                path: path.to_string_lossy().to_string(),
                name_lower: name.to_lowercase(),
                is_dir: file_type.is_dir(),
            });
            taken += 1;
        }
    }
}

pub fn save_cache(roots: &[String], entries: &[FileEntry], scanned_at: u64) {
    let path = cache_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(file) = fs::File::create(&path) else {
        return;
    };
    let mut writer = std::io::BufWriter::new(file);

    let _ = writer.write_all(MAGIC);
    let _ = writer.write_all(&scanned_at.to_le_bytes());
    let _ = writer.write_all(&(roots.len() as u32).to_le_bytes());
    for root in roots {
        let _ = writer.write_all(&(root.len() as u32).to_le_bytes());
        let _ = writer.write_all(root.as_bytes());
    }
    let _ = writer.write_all(&(entries.len() as u32).to_le_bytes());
    for entry in entries {
        let _ = writer.write_all(&(entry.path.len() as u32).to_le_bytes());
        let _ = writer.write_all(entry.path.as_bytes());
        let _ = writer.write_all(&[entry.is_dir as u8]);
    }
    let _ = writer.flush();
}

pub fn load_cache(roots: &[String]) -> Option<(Vec<FileEntry>, u64)> {
    use std::io::Read;

    let file = fs::File::open(cache_path()).ok()?;
    let mut reader = std::io::BufReader::new(file);

    let mut magic = [0u8; 8];
    reader.read_exact(&mut magic).ok()?;
    if &magic != MAGIC {
        return None;
    }

    let mut buf8 = [0u8; 8];
    reader.read_exact(&mut buf8).ok()?;
    let scanned_at = u64::from_le_bytes(buf8);

    let mut buf4 = [0u8; 4];
    reader.read_exact(&mut buf4).ok()?;
    let root_count = u32::from_le_bytes(buf4);
    if root_count > 1_000 {
        return None;
    }

    let mut cached_roots = Vec::with_capacity(root_count as usize);
    for _ in 0..root_count {
        reader.read_exact(&mut buf4).ok()?;
        let len = u32::from_le_bytes(buf4) as usize;
        if len > 4096 {
            return None;
        }
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf).ok()?;
        cached_roots.push(String::from_utf8(buf).ok()?);
    }
    if cached_roots != roots {
        return None;
    }

    reader.read_exact(&mut buf4).ok()?;
    let count = u32::from_le_bytes(buf4) as usize;
    if count > MAX_ENTRIES {
        return None;
    }

    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        reader.read_exact(&mut buf4).ok()?;
        let len = u32::from_le_bytes(buf4) as usize;
        if len > 32_768 {
            return None;
        }
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf).ok()?;
        let path = String::from_utf8(buf).ok()?;

        let mut dir_flag = [0u8; 1];
        reader.read_exact(&mut dir_flag).ok()?;

        let name = path.rsplit(['\\', '/']).next().unwrap_or("").to_string();
        entries.push(FileEntry {
            name_lower: name.to_lowercase(),
            path,
            is_dir: dir_flag[0] != 0,
        });
    }

    Some((entries, scanned_at))
}
