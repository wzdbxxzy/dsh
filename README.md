# dsh (gsh)

> Windows 11 上的轻量快速启动器。`Alt+Space` 唤起，搜应用、文件、动作，回车即用。

这是一个用 **Tauri 2 + Rust + TypeScript** 写的启动器，目标是「比 Quicker 更轻、比 PowerToys Run 更顺手」：
常驻内存约 40MB，空闲 CPU 几乎为 0；常用功能不写代码，用 TOML 拼动作就够了。

---

## 一、它现在能做什么

| 能力 | 说明 |
| --- | --- |
| 唤起 | `Alt+Space` 全局热键；鼠标中键在光标处唤起；顶栏可拖动窗口 |
| 搜索 | 应用 + 文件混合模糊匹配，`.exe` 优先于同名文件夹，中文/路径均可 |
| 学习 | 空查询只列**用过的**应用和动作，按频率 + 近度排序，不从 A 开始罗列 |
| 动作 | TOML 可拼装动作；带参数的弹表单，实时生成完整命令，也能直接改命令 |
| 后台任务 | `ai <任务>` 无头跑 OpenCode；`:tasks` 看状态 / 日志 / 接管会话 / 停止 |
| 快速粘贴 | `clip` 打开密码、电话、token、简历等长文本库，回车复制 |
| 网页直达 | 输入 `github.com` 自动给出「打开」选项 |
| 音乐 | `addmusic <url> <名字>` 收藏，`music` 列表，回车用 yt-dlp + ffplay 后台播放 |
| PDF | 搜索到 `.pdf` 回车固定用 Edge 打开，不受系统默认阅读器影响 |

---

## 二、系统架构

### 2.1 整体形态

```
        ┌──────────────────────────────────────────────┐
        │  WebView2（前端：TypeScript + Vite，无框架）   │
        │  src/main.ts      列表 / 表单 / 任务中心 / 预览 │
        │  src/styles.css   深色透明圆角窗口              │
        └───────────────▲───────────────┬──────────────┘
                        │ IPC (invoke)  │ 事件 (emit/listen)
        ┌───────────────┴───────────────▼──────────────┐
        │  Rust 后端（Tauri 2）    src-tauri/src/*.rs    │
        │                                                │
        │  lib.rs        窗口 / 热键 / 中键钩子 / 命令调度 │
        │  search.rs     应用+文件+动作 混合排序          │
        │  actions.rs    动作引擎：TOML → 模板 → 步骤      │
        │  fileindex.rs  文件索引（BFS + 配额 + 磁盘缓存）│
        │  catalog.rs    开始菜单 / 桌面 应用扫描          │
        │  history.rs    使用历史 + frecency              │
        │  clips.rs      快速粘贴库                       │
        │  music.rs      音乐库                           │
        │  config.rs     配置 / 默认根目录 / 开机自启      │
        └───────────────┬────────────────────────────────┘
                        │ Win32 / 进程 / 文件
        ┌───────────────▼────────────────────────────────┐
        │ 系统：RegisterHotKey、WH_MOUSE_LL、PowerShell、  │
        │       Windows Terminal、Edge、OpenCode CLI      │
        └────────────────────────────────────────────────┘
```

为什么选 Tauri 而不是 Electron：窗口本身用系统 WebView2 渲染，Rust 侧可以直接调 Win32
（热键、鼠标钩子、窗口激活），没有 Node 运行时。代价是界面只能用 Web 技术画。

### 2.2 一次「按下 Alt+Space」的完整链路

1. `tauri-plugin-global-shortcut` 在后台线程收到热键（`Alt+Space` 被占用时退到 `Ctrl+Alt+Space`）
2. `toggle_window()` 读状态机 `shown`：已显示就隐藏，否则显示
3. 显示动作通过 `run_on_main_thread` 调度到主线程执行
   （`AttachThreadInput` + `SetForegroundWindow` + `SwitchToThisWindow`，否则焦点会被前台窗口抢回）
4. 窗口显示后前端收到 `gsh://shown` 事件：**保留上次的页面和输入**，只把焦点还给输入框
5. 用户输入 → 前端 `invoke("search_items")` → Rust 返回 `Hit[]` → 渲染列表

隐藏有四个入口，互相兜底：

- `Esc` / 再次 `Alt+Space`
- 点击窗口外部（WebView 失焦事件，启动 1.5 秒内的抖动会被忽略）
- 点击窗口四周 10px 的透明留白（那里点下去不会触发失焦）
- 中键再按一次

### 2.3 搜索与排序

```
用户输入 q
  ├─ q 为空            → 最近使用 + 固定项 + 用过的应用/动作（frecency）
  ├─ "oc:" / "ai "     → 交给 OpenCode
  ├─ "clip" / "music"  → 快速粘贴库 / 音乐库
  ├─ 动作别名命中      → 动作的参数表单或选择列表
  ├─ ">" "??" "$" ":"  → 命令 / 网页搜索 / 设置页 / gsh 命令
  └─ 其它              → url_hit（域名识别）+ fuzzy（应用 + 文件）
```

排序分三部分相加：

| 来源 | 基础分 | 额外加成 |
| --- | --- | --- |
| 应用 | 匹配分 + 20 | 历史 frecency |
| 文件（`.exe`） | 匹配分 | +12，`.bat/.cmd/.ps1/.lnk` +6，文件夹 −12 |
| 文件（其它） | 匹配分 | 历史 frecency |

frecency = `min(次数, 20) × 4 + 近度(0–60)`，最高 120。这样常用的东西稳定靠前，但老项目不会永远霸榜。

### 2.4 文件索引

- 默认根目录：桌面 / 文档 / 下载 / 图片 + 各盘符下的 `Code`、`Projects`、`dev` 之类工作目录
- 广度优先 + 每个根目录独立配额：先把每个根目录的浅层铺满，不会被某个大子树吃光
- 排除 `node_modules`、`.git`、`target`、`AppData` 等
- 结果缓存在 `%LOCALAPPDATA%\gsh\index.bin`，启动直接读；超过 30 分钟在后台重建
- 没有实时监听：新增文件要等缓存过期或手动 `:reindex`

### 2.5 动作引擎

动作 = 一份 TOML 声明，放在 `%APPDATA%\gsh\actions\*.toml`：

```toml
[[actions]]
id = "gen"
title = "生图"
aliases = ["gen", "人像"]
positional = "prompt"          # 裸参数 → {prompt}
[actions.defaults]             # 变量默认值
prompt = "a cat"
steps = "26"
out = 'D:\pics'
[[actions.params]]             # 有 params 就会弹表单
key = "prompt"
label = "提示词"
[[actions.steps]]              # 步骤可以组合、嵌套
type = "run"
shell = true
terminal = true
command = 'python gen.py --prompt "{prompt}" --steps {steps} --out "{out}"'
```

- **变量**：`{args}` `{arg1}` `{rest}` `{clipboard}` `{desktop}` `{home}` `{title}` + defaults 里的任意 key
- **变换**：`{clipboard|domain}`、`{args|trim}`、`{...|basename}`
- **步骤**：`run` / `copy` / `notify` / `open` / `move` / `wait` / `action`（嵌套）
- **表单**：`params` 决定字段；输入时实时渲染完整命令；命令也能直接改，改过就按你改的执行
- **终端**：`terminal = true` 时生成带 BOM 的临时 `.ps1`，用 `powershell -File` 执行
  （避免引号在 `wt → powershell → python` 之间被剥掉），并先回显实际命令

动作可以不写 TOML：写一份 JSON 交给 `scripts/register-action.ps1`，它会生成 TOML、重启 gsh、
检查解析错误：

```powershell
powershell -File scripts\register-action.ps1 -Spec specs\wall.json
powershell -File scripts\register-action.ps1 -List
powershell -File scripts\register-action.ps1 -Remove wall
```

### 2.6 后台任务中心

`ai 把桌面截图按日期归档` 会拼一段前置提示（「一次性任务，不要问我，自行完成」），
然后以 `opencode run --format json --auto` **无头**执行：

```
启动子进程 → 输出重定向到 %APPDATA%\gsh\tasks\<id>.log
   ├─ 从 JSON 流里抓 sessionID
   ├─ 后台线程 wait() → 标记 完成 / 失败
   └─ 前端每 2 秒轮询 :tasks
```

`:tasks` 里可以：看状态和日志尾行、回车打开完整日志、`t` 在新终端里接管同一会话（可以回答它的提问）、
`Del` 停止。日志里的 JSON 会被转成可读文本（错误显示成 `[错误] …`）。

### 2.7 数据存放在哪

| 路径 | 内容 |
| --- | --- |
| `%APPDATA%\gsh\config.json` | 索引目录、开机自启、中键开关 |
| `%APPDATA%\gsh\actions\*.toml` | 动作定义 |
| `%APPDATA%\gsh\recent.json` | 使用历史（frecency） |
| `%APPDATA%\gsh\clips.json` | 快速粘贴条目 |
| `%APPDATA%\gsh\music.json` | 音乐库 |
| `%APPDATA%\gsh\tasks\*.log` | 后台任务输出 |
| `%LOCALAPPDATA%\gsh\index.bin` | 文件索引缓存 |

全部只在本机，不上传任何东西。

---

## 三、使用

### 快捷键

| 键 | 动作 |
| --- | --- |
| `Alt+Space` | 唤起 / 隐藏 |
| 鼠标中键 | 光标处唤起（`:middle off` 关闭） |
| 拖动顶栏 | 移动窗口 |
| `↑` `↓` / `PageUp` `PageDown` | 选择（也支持鼠标点选） |
| `Enter` | 打开 |
| `Ctrl+Enter` | 打开所在目录 |
| `Ctrl+Shift+Enter` | 以管理员身份运行 |
| `Ctrl+K` | 操作菜单 |
| `Tab` / `F1` | 预览 |
| `Esc` | 返回 / 隐藏 |

### 前缀

| 前缀 | 作用 | 例子 |
| --- | --- | --- |
| 无 | 搜应用 / 文件 / 动作 | `chrome`、`v2ray` |
| `>` | 透传 PowerShell，输出显示在窗口里 | `> git status` |
| `??` | 网页搜索 | `?? rust async` |
| `$` | Windows 设置页 | `$ display` |
| `oc:` | 交给 OpenCode，在终端里继续对话 | `oc: 清理C盘临时文件` |
| `ai ` | 交给 OpenCode 后台无头执行 | `ai 把桌面截图按日期归档` |
| `:` | gsh 命令 | `:autostart off` |
| `clip` | 快速粘贴列表 | `clip` |
| `music` | 音乐库 | `music 英文` |
| `addclip` | 新增快速粘贴 | `addclip 邮箱密码 \| 密码 \| xxxxx` |
| `addmusic` | 收藏音乐 | `addmusic https://b23.tv/x 轻音乐` |

### `:` 命令

```
:tasks                查看后台任务（回车看日志，t 接管，Del 停止）
:autostart on|off     开机自启 gsh
:middle on|off        鼠标中键唤起
:reindex              重建文件索引
:addroot D:\Projects  追加索引目录
:game on|off          暂停 / 恢复全局热键
:quit                 退出
```

---

## 四、目录结构

```
.
├─ src/                    前端（TypeScript + Vite，无框架）
│  ├─ main.ts              搜索、列表、表单、任务中心、快速粘贴、拖拽
│  └─ styles.css           界面样式
├─ src-tauri/              Rust 后端
│  ├─ src/lib.rs           窗口 / 热键 / 中键钩子 / IPC 命令 / 任务调度
│  ├─ src/search.rs        混合排序
│  ├─ src/actions.rs       动作引擎
│  ├─ src/fileindex.rs     文件索引与缓存
│  ├─ src/catalog.rs       应用扫描
│  ├─ src/history.rs       使用历史
│  ├─ src/clips.rs         快速粘贴库
│  ├─ src/music.rs         音乐库
│  └─ src/config.rs        配置 / 自启
├─ scripts/                构建与运维脚本（注册动作、构建、换壁纸、自启管理）
├─ specs/                  可注册的动作示例（JSON）
├─ tasks/                  交给 Agent 的任务说明
├─ docs/                   动作语法、构建发布、设计笔记
└─ .github/workflows/      CI 与 Release
```

技术选型：

| 层 | 选型 | 原因 |
| --- | --- | --- |
| 窗口 / 系统 | Tauri 2 + WebView2 | 比 Electron 省内存，能够直接调用 Win32 |
| 搜索 | `nucleo-matcher` | 与 Helix 同一套模糊匹配，快且支持打分 |
| 前端 | TypeScript + Vite，无框架 | 界面简单，省掉框架运行时 |
| 动作 | TOML + 模板变量 | 用户可读可改，不需要写代码 |
| 索引 | BFS + 配额 + 缓存 | 启动秒开，后台重建 |

---

## 五、构建

```powershell
pnpm install
pnpm tauri build                      # 打包 NSIS 安装包
powershell -File scripts\rebuild.ps1  # 只重编 exe 并重启（开发用）
```

依赖：Windows 11、Node 20+、pnpm、Rust（MSVC）、Visual Studio Build Tools（C++ 桌面开发）。

> 不要直接 `cargo build --release`：缺少 `tauri/custom-protocol` 时 Tauri 会把窗口指向
> `localhost:1420`，运行时显示「无法访问此页面」。单独构建请用 `scripts\build.bat`。

---

## 六、已知边界

- **仅 Windows 11**：热键、鼠标钩子、窗口激活、索引路径、`wt.exe`、`msedge.exe` 都依赖 Win32；
  Linux / macOS 需要重写这几块，不在当前规划内
- 文件索引没有实时监听
- 没有图标提取，列表用首字母色块
- 后台任务记录保存在进程内存，重启 gsh 会清空
- 快速粘贴目前通过命令增删，还没有「一键存当前剪贴板」
- `ai` 任务默认 `--auto`，会让 OpenCode 自动批准非明确禁止的操作，不要用它跑来源不明的指令

## 七、许可

[MIT](LICENSE)
