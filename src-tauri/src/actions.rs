//! 可拼装动作：`%APPDATA%\gsh\actions\*.toml`
//!
//! 一个动作由若干步骤组成，步骤可以复制、运行命令、打开目标、移动文件、发通知，
//! 也可以嵌套另一个动作。模板支持 `{clipboard}`、`{args}`、`{arg1}`、`{desktop}` 等变量，
//! 以及 `{clipboard|domain}` 这样的变换。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
pub struct Choice {
    pub label: String,
    pub value: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct Scan {
    #[serde(default)]
    pub dirs: Vec<String>,
    #[serde(default)]
    pub depth: Option<usize>,
    #[serde(default)]
    pub exclude: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Param {
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Action {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub description: String,
    /// 位置参数映射到哪个变量（例如 positional = "prompt"）
    #[serde(default)]
    pub positional: Option<String>,
    /// 默认变量，查询里的 --key value 会覆盖它们
    #[serde(default)]
    pub defaults: HashMap<String, String>,
    /// 选择型动作：每个选项显示为一行
    #[serde(default)]
    pub choices: Vec<Choice>,
    /// 扫描目录里的脚本，按名字选择
    #[serde(default)]
    pub scan: Option<Scan>,
    /// 参数提示：输入别名时显示的参数列表
    #[serde(default)]
    pub params: Vec<Param>,
    #[serde(default)]
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Step {
    Copy {
        text: String,
    },
    Run {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default)]
        shell: bool,
        #[serde(default)]
        terminal: bool,
    },
    Open {
        target: String,
    },
    Move {
        from: String,
        to: String,
    },
    Notify {
        text: String,
    },
    Wait {
        ms: u64,
    },
    Action {
        id: String,
    },
}

#[derive(Deserialize)]
struct ActionFile {
    #[serde(default)]
    actions: Vec<Action>,
}

#[derive(Default)]
pub struct Outcome {
    pub output: String,
    pub messages: Vec<String>,
}

struct Ctx {
    args: String,
    arg1: String,
    rest: String,
    clipboard: String,
    title: String,
    vars: HashMap<String, String>,
}

const EXAMPLES: &str = r#"# gsh action examples: copy this file and adapt it.
# Variables: {args} {arg1} {rest} {clipboard} {desktop} {home} {title}
# Transforms: {clipboard|domain} {args|trim} {clipboard|lower} {...|basename}

[[actions]]
id = "hello"
title = "Hello"
aliases = ["hello"]
description = "Minimal example: copy the given text to the clipboard"
positional = "text"
[[actions.params]]
key = "text"
label = "Text"
[[actions.steps]]
type = "copy"
text = "{text}"

[[actions]]
id = "web"
title = "Open URL"
aliases = ["web"]
description = "Open a URL in the default browser"
positional = "url"
[actions.defaults]
url = 'https://github.com'
[[actions.params]]
key = "url"
label = "URL"
[[actions.steps]]
type = "open"
target = "{url}"
"#;

pub fn dir() -> PathBuf {
    crate::config::app_dir().join("actions")
}

pub fn load() -> Vec<Action> {
    let dir = dir();
    let _ = std::fs::create_dir_all(&dir);

    let has_toml = std::fs::read_dir(&dir)
        .map(|entries| {
            entries.flatten().any(|entry| {
                entry.path().extension().and_then(|ext| ext.to_str()) == Some("toml")
            })
        })
        .unwrap_or(false);
    if !has_toml {
        let _ = std::fs::write(dir.join("examples.toml"), EXAMPLES);
    }

    let mut actions: Vec<Action> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            match toml::from_str::<ActionFile>(&text) {
                Ok(file) => {
                    // 同一 id 以文件名排序靠后的为准，方便用户覆盖内置示例
                    for action in file.actions {
                        if let Some(existing) = actions
                            .iter_mut()
                            .find(|item| item.id.eq_ignore_ascii_case(&action.id))
                        {
                            *existing = action;
                        } else {
                            actions.push(action);
                        }
                    }
                }
                Err(err) => eprintln!("[gsh] 动作文件 {} 解析失败: {err}", path.display()),
            }
        }
    }
    actions
}

pub fn find<'a>(actions: &'a [Action], query: &str) -> Option<(&'a Action, String)> {
    let lower = query.to_lowercase();
    for action in actions {
        let mut keys: Vec<&str> = vec![action.id.as_str()];
        keys.extend(action.aliases.iter().map(String::as_str));
        for key in keys {
            if key.is_empty() {
                continue;
            }
            let key_lower = key.to_lowercase();
            if lower == key_lower {
                return Some((action, String::new()));
            }
            if lower.starts_with(&key_lower) {
                let rest = &query[key.len()..];
                if rest.starts_with(' ') || rest.starts_with(':') || rest.starts_with('：') {
                    let args = rest
                        .trim_start_matches([' ', ':', '：'])
                        .trim()
                        .to_string();
                    return Some((action, args));
                }
            }
        }
    }
    None
}

fn build_ctx(action: &Action, args: &str, values: Option<&HashMap<String, String>>) -> Ctx {
    let clipboard = read_clipboard();
    let (arg1, rest) = split_args(args);
    let (overrides, positional) = parse_args(args);

    let mut vars = action.defaults.clone();
    if let Some(key) = &action.positional {
        let value = if action.scan.is_some() {
            positional.first().cloned().unwrap_or_default()
        } else {
            positional.join(" ")
        };
        if !value.is_empty() {
            vars.insert(key.clone(), value);
        }
    }
    vars.extend(overrides);
    if let Some(values) = values {
        for (key, value) in values {
            vars.insert(key.clone(), value.clone());
        }
    }

    Ctx {
        args: args.to_string(),
        arg1,
        rest,
        clipboard,
        title: action.title.clone(),
        vars,
    }
}

pub fn run(action: &Action, args: &str, all: &[Action]) -> Result<Outcome, String> {
    let ctx = build_ctx(action, args, None);
    let mut outcome = Outcome::default();
    run_steps(&action.steps, &ctx, all, &mut outcome, 0)?;
    Ok(outcome)
}

/// GUI 表单入口：直接传入参数值，不经过 `--key value` 的字符串解析。
pub fn run_values(
    action: &Action,
    values: &HashMap<String, String>,
    all: &[Action],
) -> Result<Outcome, String> {
    let ctx = build_ctx(action, "", Some(values));
    let mut outcome = Outcome::default();
    run_steps(&action.steps, &ctx, all, &mut outcome, 0)?;
    Ok(outcome)
}

/// 表单里的命令预览：按默认值 + 当前输入渲染每一步。
pub fn preview(action: &Action, values: &HashMap<String, String>) -> Vec<String> {
    let ctx = build_ctx(action, "", Some(values));
    let mut lines = Vec::new();
    for step in &action.steps {
        match step {
            Step::Run {
                command,
                args,
                shell,
                ..
            } => {
                if *shell {
                    lines.push(render(command, &ctx));
                } else {
                    let program = render(command, &ctx);
                    let rendered: Vec<String> =
                        args.iter().map(|arg| render(arg, &ctx)).collect();
                    lines.push(build_ps_command(&program, &rendered));
                }
            }
            Step::Copy { text } => lines.push(format!("# 复制: {}", render(text, &ctx))),
            Step::Notify { text } => lines.push(format!("# 提示: {}", render(text, &ctx))),
            Step::Open { target } => lines.push(format!("# 打开: {}", render(target, &ctx))),
            Step::Move { from, to } => lines.push(format!(
                "# 移动: {} -> {}",
                render(from, &ctx),
                render(to, &ctx)
            )),
            Step::Wait { ms } => lines.push(format!("# 等待 {ms}ms")),
            Step::Action { id } => lines.push(format!("# 调用动作: {id}")),
        }
    }
    lines
}

/// 把用户编辑过的命令行直接丢进终端执行。
pub fn open_terminal(command: &str) -> Result<(), String> {
    run_terminal_script("gsh", &home_dir(), command)
}

fn run_steps(
    steps: &[Step],
    ctx: &Ctx,
    all: &[Action],
    out: &mut Outcome,
    depth: usize,
) -> Result<(), String> {
    if depth > 8 {
        return Err("动作嵌套超过 8 层".into());
    }

    for step in steps {
        match step {
            Step::Copy { text } => {
                copy_to_clipboard(&render(text, ctx))?;
                out.messages.push("已复制到剪贴板".into());
            }
            Step::Notify { text } => out.messages.push(render(text, ctx)),
            Step::Open { target } => open_target(&render(target, ctx))?,
            Step::Move { from, to } => {
                let from = render(from, ctx);
                let to = render(to, ctx);
                move_file(&from, &to)?;
                out.messages.push(format!("已移动：{to}"));
            }
            Step::Wait { ms } => std::thread::sleep(std::time::Duration::from_millis(*ms)),
            Step::Action { id } => {
                let nested = all
                    .iter()
                    .find(|action| action.id.eq_ignore_ascii_case(id))
                    .ok_or_else(|| format!("找不到嵌套动作：{id}"))?;
                run_steps(&nested.steps, ctx, all, out, depth + 1)?;
            }
            Step::Run {
                command,
                args,
                cwd,
                shell,
                terminal,
            } => {
                let cwd_rendered = render(cwd.as_deref().unwrap_or(""), ctx);
                let workdir = if cwd_rendered.is_empty() {
                    home_dir()
                } else {
                    PathBuf::from(cwd_rendered)
                };
                if !workdir.is_dir() {
                    return Err(format!("工作目录不存在：{}", workdir.display()));
                }

                if *shell {
                    let line = render(command, ctx);
                    if *terminal {
                        run_terminal_script(&ctx.title, &workdir, &line)?;
                        out.messages.push(format!("已在终端启动：{}", ctx.title));
                    } else {
                        let output = base_command("powershell")
                            .args(["-NoProfile", "-Command", &line])
                            .current_dir(&workdir)
                            .output()
                            .map_err(|err| err.to_string())?;
                        append_output(out, output)?;
                    }
                } else {
                    let program = render(command, ctx);
                    let rendered: Vec<String> =
                        args.iter().map(|arg| render(arg, ctx)).collect();
                    if *terminal {
                        let body = build_ps_command(&program, &rendered);
                        run_terminal_script(&ctx.title, &workdir, &body)?;
                        out.messages.push(format!("已在终端启动：{}", ctx.title));
                    } else {
                        let output = base_command(&program)
                            .args(&rendered)
                            .current_dir(&workdir)
                            .output()
                            .map_err(|err| err.to_string())?;
                        append_output(out, output)?;
                    }
                }
            }
        }
    }

    Ok(())
}

fn base_command(program: &str) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

fn run_terminal_script(title: &str, cwd: &Path, body: &str) -> Result<(), String> {
    // A command that starts with a quoted path needs the call operator in PowerShell.
    let trimmed = body.trim_start();
    let body = if trimmed.starts_with('"') || trimmed.starts_with('\'') {
        format!("& {body}")
    } else {
        body.to_string()
    };

    let dir = std::env::temp_dir().join("gsh-actions");
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!("action-{stamp}.ps1"));

    let mut content = String::from("$ErrorActionPreference = 'Continue'\n");
    // Echo the exact command so the terminal scrollback keeps what was run.
    content.push_str("$gshCommand = ");
    content.push_str(&ps_quote(&body));
    content.push('\n');
    content.push_str("Write-Host ''\n");
    content.push_str("Write-Host 'gsh 执行的命令:' -ForegroundColor DarkGray\n");
    content.push_str("Write-Host ('  ' + $gshCommand) -ForegroundColor Cyan\n");
    content.push_str("Write-Host ''\n");
    content.push_str(&body);
    content.push('\n');

    // PowerShell 5.1 needs a BOM to read UTF-8 (Chinese arguments) correctly.
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(content.as_bytes());
    std::fs::write(&path, bytes).map_err(|err| err.to_string())?;

    let mut command = Command::new("wt.exe");
    command.args([
        "-w", "0", "new-tab", "--title", title, "--", "powershell", "-NoProfile", "-NoExit",
        "-File",
    ]);
    command.arg(&path);
    command.current_dir(cwd);
    command
        .spawn()
        .map_err(|err| format!("failed to start terminal: {err}"))?;
    Ok(())
}

fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn build_ps_command(program: &str, args: &[String]) -> String {
    let mut line = format!("& {}", ps_quote(program));
    for arg in args {
        line.push(' ');
        line.push_str(&ps_quote(arg));
    }
    line
}

fn append_output(out: &mut Outcome, output: std::process::Output) -> Result<(), String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stdout.trim().is_empty() {
        out.output.push_str(stdout.trim_end());
        out.output.push('\n');
    }
    if !stderr.trim().is_empty() {
        out.output.push_str(stderr.trim_end());
        out.output.push('\n');
    }
    if !output.status.success() {
        return Err(format!(
            "命令退出码 {:?}\n{}",
            output.status.code(),
            out.output
        ));
    }
    Ok(())
}

fn move_file(from: &str, to: &str) -> Result<(), String> {
    let from_path = Path::new(from);
    let to_path = Path::new(to);
    if !from_path.exists() {
        return Err(format!("源文件不存在：{from}"));
    }
    if let Some(parent) = to_path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    if std::fs::rename(from_path, to_path).is_err() {
        std::fs::copy(from_path, to_path).map_err(|err| err.to_string())?;
        let _ = std::fs::remove_file(from_path);
    }
    Ok(())
}

fn open_target(target: &str) -> Result<(), String> {
    base_command("cmd")
        .args(["/C", "start", "", target])
        .spawn()
        .map_err(|err| err.to_string())?;
    Ok(())
}

fn read_clipboard() -> String {
    arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.get_text())
        .unwrap_or_default()
}

fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|err| err.to_string())?;
    clipboard.set_text(text).map_err(|err| err.to_string())
}

fn home_dir() -> PathBuf {
    std::env::var("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

fn desktop_dir() -> String {
    home_dir().join("Desktop").to_string_lossy().to_string()
}

fn split_args(args: &str) -> (String, String) {
    let args = args.trim();
    if args.is_empty() {
        return (String::new(), String::new());
    }
    match args.split_once(char::is_whitespace) {
        Some((first, rest)) => (first.to_string(), rest.trim().to_string()),
        None => (args.to_string(), String::new()),
    }
}

/// 解析 `--key value` / `--key=value`，其余作为位置参数。
fn parse_args(args: &str) -> (HashMap<String, String>, Vec<String>) {
    let tokens = tokenize(args);
    let mut map = HashMap::new();
    let mut positional = Vec::new();
    let mut index = 0;

    while index < tokens.len() {
        let token = &tokens[index];
        if let Some(rest) = token.strip_prefix("--") {
            if let Some((key, value)) = rest.split_once('=') {
                map.insert(key.to_string(), value.to_string());
                index += 1;
            } else {
                let key = rest.to_string();
                index += 1;
                let mut values = Vec::new();
                while index < tokens.len() && !tokens[index].starts_with("--") {
                    values.push(tokens[index].clone());
                    index += 1;
                }
                map.insert(
                    key,
                    if values.is_empty() {
                        "true".to_string()
                    } else {
                        values.join(" ")
                    },
                );
            }
        } else {
            positional.push(token.clone());
            index += 1;
        }
    }

    (map, positional)
}

fn tokenize(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if ch == '\\' && q == '"' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    current.push(ch);
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                } else if ch.is_whitespace() {
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                } else {
                    current.push(ch);
                }
            }
        }
    }

    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn render(template: &str, ctx: &Ctx) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('}') {
            out.push_str(&resolve(&after[..end], ctx));
            rest = &after[end + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn resolve(expr: &str, ctx: &Ctx) -> String {
    let mut parts = expr.split('|').map(str::trim);
    let base = parts.next().unwrap_or("").trim();
    let mut value = match base {
        "args" | "query" => ctx.args.clone(),
        "arg1" => ctx.arg1.clone(),
        "rest" => ctx.rest.clone(),
        "clipboard" => ctx.clipboard.trim().to_string(),
        "desktop" => desktop_dir(),
        "home" => home_dir().to_string_lossy().to_string(),
        "title" => ctx.title.clone(),
        "" => String::new(),
        other => ctx
            .vars
            .get(other)
            .cloned()
            .unwrap_or_else(|| format!("{{{other}}}")),
    };

    for transform in parts {
        value = match transform {
            "domain" => normalize_domain(&value),
            "trim" => value.trim().to_string(),
            "lower" => value.to_lowercase(),
            "upper" => value.to_uppercase(),
            "basename" => Path::new(&value)
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or(value),
            _ => value,
        };
    }
    value
}

pub fn scan_files(scan: &Scan) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let depth = scan.depth.unwrap_or(2).min(6);
    for dir in &scan.dirs {
        walk_scripts(Path::new(dir), 0, depth, scan, &mut files);
    }
    files.sort();
    files.dedup();
    files.truncate(200);
    files
}

fn walk_scripts(dir: &Path, level: usize, max: usize, scan: &Scan, out: &mut Vec<PathBuf>) {
    if level > max {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            let skipped = scan
                .exclude
                .iter()
                .any(|ex| ex.eq_ignore_ascii_case(&name))
                || matches!(
                    name.as_str(),
                    "node_modules" | "__pycache__" | "site-packages" | "venv" | ".git"
                );
            if !skipped {
                walk_scripts(&path, level + 1, max, scan, out);
            }
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("py"))
            .unwrap_or(false)
        {
            if name == "__init__.py" {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("");
            if scan
                .exclude
                .iter()
                .any(|ex| ex.eq_ignore_ascii_case(stem))
            {
                continue;
            }
            out.push(path);
        }
    }
}

fn normalize_domain(input: &str) -> String {    let text = input.trim();
    let text = text.split("://").last().unwrap_or(text);
    let text = text
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(text);
    let text = text.split(':').next().unwrap_or(text);
    text.trim_start_matches("www.").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flags_and_positional() {
        let (flags, _) = parse_args("--prompt \"a cat\" --steps 30 --num=4");
        assert_eq!(flags.get("prompt").map(String::as_str), Some("a cat"));
        assert_eq!(flags.get("steps").map(String::as_str), Some("30"));
        assert_eq!(flags.get("num").map(String::as_str), Some("4"));

        let (_, positional) = parse_args("a cute cat");
        assert_eq!(positional, vec!["a", "cute", "cat"]);
    }

    #[test]
    fn renders_variables_and_transforms() {
        let ctx = Ctx {
            args: "--prompt hi".into(),
            arg1: "--prompt".into(),
            rest: "hi".into(),
            clipboard: "https://www.Example.com/a/b".into(),
            title: "t".into(),
            vars: HashMap::from([
                ("prompt".to_string(), "hi".to_string()),
                ("steps".to_string(), "30".to_string()),
            ]),
        };
        assert_eq!(render("{prompt} {steps}", &ctx), "hi 30");
        assert_eq!(render("{clipboard|domain}", &ctx), "example.com");
        assert_eq!(render("{missing}", &ctx), "{missing}");
    }

    #[test]
    fn ps_command_quotes_spaces() {
        let line = build_ps_command("python.exe", &["--prompt".to_string(), "a girl".to_string()]);
        assert_eq!(line, "& 'python.exe' '--prompt' 'a girl'");
    }
}
