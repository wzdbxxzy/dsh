<p align="center">
  <img src="docs/assets/icon.png" width="88" alt="dsh icon">
</p>

# dsh

[![CI](https://github.com/wzdbxxzy/dsh/actions/workflows/ci.yml/badge.svg)](https://github.com/wzdbxxzy/dsh/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/wzdbxxzy/dsh?display_name=tag)](https://github.com/wzdbxxzy/dsh/releases)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows%2011-0078D4)

Windows 11 上的快速启动器，按 `Alt+Space` 弹出，输入即搜应用和文件，回车打开。
Rust + Tauri 2 + WebView2，常驻内存约 40MB。

除了搜索，其它功能都是你自己写的 TOML 动作。

```powershell
# 下载 Releases 里的安装包，或者：
git clone https://github.com/wzdbxxzy/dsh.git
cd dsh; pnpm install; pnpm tauri build
```

---

## 截图

> TODO: 放 1–2 张真实截图（`docs/assets/search.png`、`docs/assets/form.png`）。
> 截图要求：窗口完整、背景用一张普通桌面，不要加箭头和文字标注。

## 功能

- `Alt+Space` 唤起，`Esc` / 再按一次 / 点窗口外收起
- 应用 + 文件模糊搜索，`.exe` 排在同名文件夹前面，中文和路径都能搜
- 输入为空时只列用过的应用和动作，按使用频率排序
- 动作：TOML 声明，带参数时弹表单，实时显示要执行的命令，也能直接改
- `>` 跑 PowerShell 并显示输出，`??` 网页搜索，`$` 打开系统设置
- 打开 PDF 固定用 Edge
- 中键在光标处唤起（`:middle off` 关闭）

## 安装

从 [Releases](../../releases) 下载 `gsh_x.y.z_x64-setup.exe`。

需要 Windows 11，WebView2 系统自带。首次启动会生成配置和开机自启项（`:autostart off` 关闭）。

### 从源码构建

```powershell
pnpm install
pnpm tauri build        # 产物在 src-tauri/target/release/bundle/nsis/
```

需要 Node 20+、pnpm、Rust（MSVC）、Visual Studio 的 C++ 桌面开发组件。

开发时用 `pnpm tauri dev`；只重编后端用 `scripts\build.bat`（会先加载 VS 环境）。

> 不要直接 `cargo build --release`，缺少 `tauri/custom-protocol` 会编成连 `localhost:1420` 的版本。

## 使用

| 输入 | 结果 |
| --- | --- |
| `chrome` | 搜应用 |
| `报告` | 搜文件 |
| `> git status` | 跑 PowerShell，输出显示在窗口里 |
| `?? rust async` | 浏览器搜索 |
| `github.com` | 直接给出打开链接 |
| `:autostart off` | 关闭开机自启 |

快捷键：`↑↓` 选择、`Enter` 打开、`Ctrl+Enter` 打开所在目录、`Ctrl+Shift+Enter` 管理员运行、
`Ctrl+K` 操作菜单、`Tab` 预览、`Esc` 返回。

`:tasks` `:autostart` `:middle` `:reindex` `:addroot` `:game` `:quit` 是内置命令。

## 动作

动作写在 `%APPDATA%\gsh\actions\` 下的 TOML 文件里：

```toml
[[actions]]
id = "web"
title = "打开网址"
aliases = ["web"]
positional = "url"
[actions.defaults]
url = 'https://github.com'
[[actions.params]]
key = "url"
label = "网址"
[[actions.steps]]
type = "open"
target = "{url}"
```

- 变量：`{args}` `{arg1}` `{rest}` `{clipboard}` `{desktop}` `{home}` 和 `defaults` 里的 key
- 变换：`{clipboard|domain}`、`{args|trim}`
- 步骤：`run`（整行 PowerShell 或直接启动程序，可开新终端）、`copy`、`notify`、`open`、`move`、`wait`、`action`

字段和写法见 [docs/ACTION.md](docs/ACTION.md)。也可以用 JSON 注册：

```powershell
powershell -File scripts\register-action.ps1 -Spec my-action.json
powershell -File scripts\register-action.ps1 -List
powershell -File scripts\register-action.ps1 -Remove web
```

## 配置
`%APPDATA%\gsh\config.json`，首次启动自动生成：

```json
{
  "version": 1,
  "autostart": true,
  "middle_click": true,
  "roots": ["C:\\Users\\me\\Desktop", "D:\\Code"],
  "max_files": 160000
}
```

| 字段 | 说明 |
| --- | --- |
| `autostart` | 开机自启，等同于 `:autostart on/off` |
| `middle_click` | 鼠标中键唤起，等同于 `:middle on/off` |
| `roots` | 建立文件索引的目录。默认是桌面、文档、下载、图片加上各盘的 `Code`、`Projects` 等工作目录 |
| `max_files` | 索引条目上限，默认 16 万 |
| `version` | 配置结构版本，升级时用来补新的默认值 |

其它数据文件都在 `%APPDATA%\gsh\`：`recent.json`（使用历史）、索引缓存在
`%LOCALAPPDATA%\gsh\index.bin`。全部只在本机。

## 它是怎么实现的

```
WebView2（TypeScript，无框架）
  src/main.ts        列表、表单、预览
        │ invoke / 事件
Rust（Tauri 2）
  lib.rs             窗口、热键、中键钩子
  search.rs          应用 + 文件 + 动作 混合排序
  actions.rs         TOML → 变量 → 步骤
  fileindex.rs       索引（BFS + 每目录配额）
  catalog.rs         开始菜单应用扫描
  history.rs         使用历史（frecency）
  config.rs          配置、开机自启
```

热键回调跑在后台线程，显示窗口时要切到主线程执行 `AttachThreadInput` + `SetForegroundWindow`，
否则焦点会被原来的前台窗口抢回去。

输入为空时按使用频率列出用过的应用和动作；输入像域名时先给一条「打开网址」；其余走模糊匹配，
应用、`.exe`、文件夹分别加减分，再叠加历史分数。索引启动时读缓存，超过 30 分钟在后台重建。

## 常见问题

**`Alt+Space` 按了没反应？** 被别的软件（比如千问、PowerToys Run）占用了。dsh 会自动退到
`Ctrl+Alt+Space`，右下角状态栏会显示实际生效的键。

**搜不到刚建的文件夹？** 索引没有实时监听。`Ctrl+K` → 重建索引，或者输入 `:reindex`。

**为什么不用 Electron？** 窗口用系统 WebView2 渲染，Rust 直接调 Win32，不用带一个 Node 运行时。

**支持 Linux / macOS 吗？** 不支持。窗口激活、鼠标钩子、路径处理都要重写。

## 已知限制

- 只支持 Windows 11
- 列表没有图标，用首字母色块
- 中键唤起依赖低级鼠标钩子，个别游戏或全屏程序里可能被吞掉
- 没有自动更新

## 贡献

欢迎 Issue 和 PR。提交前跑一下：

```powershell
pnpm build
cargo test --manifest-path src-tauri/Cargo.toml --release --features tauri/custom-protocol
```

行为准则见 [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)。

## 许可

[MIT](LICENSE)
