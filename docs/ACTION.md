# 动作语法

gsh 的动作就是一个 TOML 声明：什么时候出现、显示什么、带哪些参数、执行哪些步骤。
放在 `%APPDATA%\gsh\actions\*.toml`，一个文件可以写多个 `[[actions]]`。

## 最小例子

```toml
[[actions]]
id = "web"
title = "打开网址"
aliases = ["web"]
description = "用默认浏览器打开地址"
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

输入 `web` 回车会弹出参数表单，填完 URL 再回车就打开。

## 动作字段

| 字段 | 类型 | 必填 | 说明 |
| --- | --- | --- | --- |
| `id` | string | 是 | 触发词，`[A-Za-z0-9_-]`，同名时后加载的覆盖先加载的 |
| `title` | string | 是 | 列表里显示的名字 |
| `aliases` | string[] | 否 | 额外触发词，可以写中文 |
| `description` | string | 否 | 副标题 |
| `positional` | string | 否 | 裸参数映射到哪个变量：`run 脚本.py` → `{script}` |
| `defaults` | table | 否 | 变量默认值，查询里的 `--key value` 或表单会覆盖 |
| `params` | array | 否 | 表单字段。有它，回车就打开表单 |
| `choices` | array | 否 | 选择型动作，一行一个选项 |
| `scan` | table | 否 | 扫描脚本目录，按脚本名选择 |
| `steps` | array | 是 | 要执行的步骤 |

### params

```toml
[[actions.params]]
key = "steps"           # 模板里的 {steps}
label = "步数"          # 表单标签
description = "越大越慢" # 输入框占位提示
```

### choices

```toml
[[actions.choices]]
label = "开发环境"
value = "http://localhost:3000"
description = "本地服务"   # 可选
```

没有 `steps` 的选择型动作，回车会把 `value` 复制到剪贴板。

### scan

```toml
scan = { dirs = ['D:\scripts'], depth = 2, exclude = ['node_modules', 'tests'] }
```

扫描 `.py` 文件列出脚本名；选中后路径写进 `positional` 指定的变量，
`run 脚本名 参数` 里的其它参数会进 `{rest}`。

## 步骤

| type | 字段 | 行为 |
| --- | --- | --- |
| `run` | `command`、`args`、`cwd`、`shell`、`terminal` | 执行命令 |
| `copy` | `text` | 复制到剪贴板 |
| `notify` | `text` | 在 gsh 里显示一条消息 |
| `open` | `target` | 用默认程序 / 浏览器打开 |
| `move` | `from`、`to` | 移动文件 |
| `wait` | `ms` | 等待 |
| `action` | `id` | 调用另一个动作，最多嵌套 8 层 |

`run` 有两种写法：

```toml
# 整行走 PowerShell，可以用管道和分号
[[actions.steps]]
type = "run"
shell = true
terminal = true
cwd = 'D:\work'
command = 'python "{script}" --out "{out}"; Write-Host "完成"'

# 直接启动程序，参数逐个传，不经过 shell
[[actions.steps]]
type = "run"
command = "docker"
args = ["start", "container"]
```

- `terminal = true`：新开 Windows Terminal 标签，脚本先生成带 BOM 的临时 `.ps1`，
  并在终端里回显实际执行的完整命令
- `terminal = false`：后台执行，输出显示在 gsh 面板里
- `cwd` 默认是用户主目录

## 模板变量

| 变量 | 含义 |
| --- | --- |
| `{args}` | 动作名后面的整段参数 |
| `{arg1}` | 第一个参数 |
| `{rest}` | 除第一个参数以外的部分 |
| `{clipboard}` | 当前剪贴板文本 |
| `{desktop}` / `{home}` | 桌面 / 用户主目录 |
| `{title}` | 动作标题 |
| `{任意 key}` | `defaults` 或 `--key` 的值 |

变换用 `|` 串联：

| 写法 | 效果 |
| --- | --- |
| `{clipboard\|domain}` | 取域名，`https://www.a.com/x` → `a.com` |
| `{args\|trim}` | 去首尾空白 |
| `{clipboard\|lower}` / `{...\|upper}` | 大小写 |
| `{...\|basename}` | 只取文件名 |

## 表单里的命令预览

表单下方显示的命令就是这么渲染出来的：

- `shell = true` 的步骤：直接渲染 `command`
- 其它步骤：渲染成 `& '程序' '参数1' '参数2'`

改了预览里的命令再点运行，会直接执行改过的版本，不再走参数渲染。

## 用 JSON 注册

不想手写 TOML 时，写 JSON 交给脚本生成：

```json
{
  "id": "wall",
  "title": "换壁纸",
  "aliases": ["wall"],
  "positional": "path",
  "params": [{ "key": "path", "label": "图片路径", "description": "jpg / png" }],
  "steps": [
    { "type": "run", "shell": true, "command": "powershell -File set-wallpaper.ps1 \"{path}\"" }
  ]
}
```

```powershell
powershell -File scripts\register-action.ps1 -Spec my-action.json
```

- `-List` 列出已注册的动作
- `-Remove <id>` 删除
- `-NoRestart` 只写文件，不重启 gsh
