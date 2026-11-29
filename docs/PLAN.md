# gsh — 方案与进度

> graphical shell。一个输入框：搜应用、搜文件、跑命令。

## 已锁定

| 项 | 决定 |
| --- | --- |
| 平台 | Windows 11 |
| UI | Tauri 2 + WebView2（core 与 UI 通过 IPC 解耦，后续可换原生渲染） |
| 终端能力 | 透传 PowerShell，不做终端仿真 |
| 核心 | Rust |

## 已实现（2026-11-27）

| 能力 | 说明 |
| --- | --- |
| 热键 | `Alt+Space`（`RegisterHotKey`）；`Ctrl+Space` 是输入法切换键，仅作最后兜底 |
| 聚焦 | show 后 `set_focus` + `AttachThreadInput` 强制前台，120ms 后补一次 |
| 自启 | 写入 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`，每次启动自愈路径 |
| 应用搜索 | 开始菜单 / 桌面 / 内置；匹配显示名 **和可执行文件名**（`notepad` 能搜到「记事本」） |
| 文件搜索 | 用户常用目录 + 各盘工作目录；BFS + 每目录配额；排除 `node_modules/.git/target/AppData` 等 |
| 索引缓存 | `%LOCALAPPDATA%\gsh\index.bin`，启动直接载入；缓存超过 30 分钟才后台重建 |
| 最近 / 固定 | 空查询显示最近使用 + 固定项 + 应用 |
| 记忆排序 | frecency：`次数(封顶20)×4 + 新近度(0–60)`，最高 +120；越常用越靠前 |
| 预览 | `Tab` / `F1`，目录列内容、文本文件显示前 16KB |
| 动作 | `Ctrl+K`：打开 / 所在目录 / 复制路径 / 提权 / 固定 |
| 命令 | `>` PowerShell、`??` 网页、`$` 设置、`:` gsh 命令 |
| OpenCode | `oc: 任务` 打开 OpenCode 并发送，终端里可继续补充指令 |
| 动作引擎 | `%APPDATA%\gsh\actions\*.toml`：别名、默认参数、`--key` 覆盖、步骤组合、嵌套动作 |
| 参数表单 | 动作带 `params` 时回车打开 GUI：字段输入 → 实时命令预览（可编辑）→ 运行；有 `out`/`dir` 参数时自动轮询并显示输出图片 |
| 动作注册 | `scripts\register-action.ps1`：JSON spec → `custom-<id>.toml`，自动重启校验；配套 `gsh-action` skill |
| 网页直达 | 输入域名/URL 自动给出「打开 …」选项 |
| 后台任务 | `ai <任务>` 无头跑 OpenCode；`:tasks` 看状态/日志/停止；任务中心在 gsh 进程内 |
| 音乐库 | `addmusic <url> <名字>` 存 `music.json`；`music` 列表，回车 `yt-dlp + ffplay` 后台播放 |
| 退出 | 托盘菜单或 `:quit` |

## 十个设计：落地情况

| # | 设计 | 状态 |
| --- | --- | --- |
| 1 | `>` / `??` / `$` 前缀 | ✅ |
| 2 | `Ctrl+Enter` 目录、`Ctrl+Shift+Enter` 提权、`Ctrl+K` 动作 | ✅ |
| 3 | 预览面板 | ✅ |
| 4 | 来源优先级 | ✅（应用 +20，压过弱文件匹配但不淹没精确结果） |
| 5 | 空查询 pinned + recent | ✅ |
| 6 | 声明式 channel（TOML） | ⏳ 需要 provider 协议稳定后再做 |
| 7 | 双层权限校验 | ⏳ 依赖插件运行时 |
| 8 | WASM 插件 + 管道 | ⏳ 同上 |
| 9 | Game Mode | ✅ `:game on|off` |
| 10 | 性能基准 | ✅ `scripts/bench.ps1` |

## 实测（this machine, debug build）

| 指标 | 数值 |
| --- | --- |
| 文件索引 | 72,357 条 / 6.6MB 缓存 |
| 索引耗时 | 冷启动约 6s，热缓存约 1.1s |
| 热键 → 可见 | p50 34ms / p95 55ms |
| 唤起后 0.9s 仍可见 | ✅（无闪烁） |
| 空闲 CPU | 0.26% |
| 内存（全进程组 working set） | 452MB（WebView2 ~410MB，gsh ~40MB） |
| 应用扫描 | 271 项 / 93ms |

## 已知问题

1. **内存主要被 WebView2 吃掉**：gsh 本体约 40MB，其余 5 个 WebView2 进程约 410MB。要真正做到“轻”，下一步是把 UI 换成原生渲染（core 已通过 IPC 解耦）。
2. 没有文件系统实时监听：新建文件要等缓存过期（30 分钟）或 `:reindex`。
3. 排名还在调：应用加权、路径命中、frecency 需要更多真实 query 校准。
4. 没有图标提取，用首字母色块。

## 关键修复（启动闪烁）

根因：`tauri-plugin-global-shortcut` 的回调运行在后台线程，而 `AttachThreadInput` / `SetForegroundWindow`
必须由拥有窗口的主线程执行。错误线程上的激活会让窗口拿到瞬时焦点又被前台窗口抢回，
再叠加「失焦即隐藏」，就表现为闪一下。

修复：

- 激活逻辑通过 `app.run_on_main_thread` 调度到主线程，执行 `AttachThreadInput` + `SetForegroundWindow` + `SwitchToThisWindow`；
- **失焦隐藏只放在启动窗口期之后**：显示后 1.5 秒内失焦最多抢回 3 次焦点，不隐藏；1.5 秒后再失焦才隐藏（点击窗口外部就会收起），既避免闪烁又符合直觉；
- 移除窗口创建时的 `focus: true`，避免启动阶段的焦点抖动。

## 热键选择：Alt+Space（不是 Ctrl+Space）

`Ctrl+Space` 是中文输入法的中英文切换键。gsh 获得焦点后，输入法会先一步消费这个组合键，
导致「第二次按下关不掉」。低级键盘钩子也会被系统/输入法干扰，最终放弃。

现在用 `RegisterHotKey` 注册 `Alt+Space`（PowerToys Run 同款），失败时退到 `Ctrl+Alt+Space`。
状态栏右下角显示当前实际生效的键。

## 构建注意：必须带 custom-protocol

不要直接 `cargo build --release`。Tauri 用 `tauri` crate 的 `custom-protocol` feature 判断是否为生产构建：

- 没有这个 feature → 编译进 `dev` cfg → 窗口加载 `devUrl`（`http://localhost:1420`）→ 显示「无法访问此页面 / ERR_CONNECTION_REFUSED」
- 正确命令：`cargo build --release --features tauri/custom-protocol`
- 或者直接用 `scripts\rebuild.ps1`：先停旧进程，再按正确参数编译并重启

另外 `lto = true` + `codegen-units = 1` 时 rustc 单进程吃内存较多，机器上跑着一堆 python 任务时可能 `rustc-LLVM ERROR: out of memory`；重试或临时换 thin LTO 即可。

## 下一步

- P0：文件索引改为「缓存 + 增量监听」（`notify` + 500ms 合并）
- P1：provider 协议 + TOML channel
- P1：图标提取（Shell API）与主题
- P2：WASM 插件、管道
- P2：release 安装包与自动更新
