# register-action.ps1
# 把一份动作描述(JSON)或现成的 TOML 注册进 gsh，并重启 gsh 校验。
#
# 用法:
#   powershell -ExecutionPolicy Bypass -File scripts\register-action.ps1 -Spec path\action.json
#   powershell -ExecutionPolicy Bypass -File scripts\register-action.ps1 -Spec path\action.toml -NoRestart
#   powershell -ExecutionPolicy Bypass -File scripts\register-action.ps1 -List
#   powershell -ExecutionPolicy Bypass -File scripts\register-action.ps1 -Remove upscale
#
# JSON 结构见 docs\action-spec.example.json；一个文件一个动作。

param(
    [string]$Spec,
    [string]$Remove,
    [switch]$List,
    [switch]$NoRestart
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$actionsDir = Join-Path $env:APPDATA 'gsh\actions'
$exeDefault = Join-Path $root 'src-tauri\target\release\gsh.exe'
$log = Join-Path $root '.smoke\gsh.err.log'
$outLog = Join-Path $root '.smoke\gsh.out.log'

function TomlStr([string]$value) {
    if ($null -eq $value) { return "''" }
    if ($value -match "`r|`n|'") {
        $escaped = $value.Replace('\', '\\').Replace('"', '\"').Replace("`r", '\r').Replace("`n", '\n').Replace("`t", '\t')
        return '"' + $escaped + '"'
    }
    return "'" + $value + "'"
}

function TomlArray($items) {
    if ($null -eq $items) { return '[]' }
    $parts = @()
    foreach ($item in @($items)) { $parts += TomlStr ([string]$item) }
    return '[' + ($parts -join ', ') + ']'
}

function Require-Field($obj, [string]$name, [string]$where) {
    $prop = $obj.PSObject.Properties[$name]
    if ($null -eq $prop -or $null -eq $prop.Value -or ([string]$prop.Value).Trim() -eq '') {
        throw "$where 缺字段: $name"
    }
    return [string]$prop.Value
}

function Convert-SpecToToml($a) {
    $id = Require-Field $a 'id' 'action'
    if ($id -notmatch '^[A-Za-z0-9][A-Za-z0-9_-]*$') {
        throw "id 只能用字母数字和 _ -：$id"
    }
    $title = Require-Field $a 'title' "action $id"
    $steps = @($a.steps)
    if ($steps.Count -eq 0) { throw "action $id 至少要有一个 steps" }

    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add('[[actions]]')
    $lines.Add('id = ' + (TomlStr $id))
    $lines.Add('title = ' + (TomlStr $title))

    if ($a.PSObject.Properties['aliases'] -and @($a.aliases).Count -gt 0) {
        $lines.Add('aliases = ' + (TomlArray $a.aliases))
    }
    if ($a.PSObject.Properties['description'] -and $a.description) {
        $lines.Add('description = ' + (TomlStr ([string]$a.description)))
    }
    if ($a.PSObject.Properties['positional'] -and $a.positional) {
        $lines.Add('positional = ' + (TomlStr ([string]$a.positional)))
    }
    if ($a.PSObject.Properties['defaults']) {
        $props = @($a.defaults.PSObject.Properties)
        if ($props.Count -gt 0) {
            $lines.Add('[actions.defaults]')
            foreach ($p in $props) {
                $lines.Add($p.Name + ' = ' + (TomlStr ([string]$p.Value)))
            }
        }
    }
    if ($a.PSObject.Properties['scan'] -and $null -ne $a.scan) {
        $scan = 'scan = { dirs = ' + (TomlArray $a.scan.dirs)
        if ($a.scan.PSObject.Properties['depth'] -and $null -ne $a.scan.depth) {
            $scan += ', depth = ' + [int]$a.scan.depth
        }
        if ($a.scan.PSObject.Properties['exclude'] -and @($a.scan.exclude).Count -gt 0) {
            $scan += ', exclude = ' + (TomlArray $a.scan.exclude)
        }
        $scan += ' }'
        $lines.Add($scan)
    }
    if ($a.PSObject.Properties['choices']) {
        foreach ($c in @($a.choices)) {
            $lines.Add('')
            $lines.Add('[[actions.choices]]')
            $lines.Add('label = ' + (TomlStr (Require-Field $c 'label' "action $id choice")))
            $lines.Add('value = ' + (TomlStr (Require-Field $c 'value' "action $id choice")))
            if ($c.PSObject.Properties['description'] -and $c.description) {
                $lines.Add('description = ' + (TomlStr ([string]$c.description)))
            }
        }
    }
    if ($a.PSObject.Properties['params']) {
        foreach ($p in @($a.params)) {
            $lines.Add('')
            $lines.Add('[[actions.params]]')
            $lines.Add('key = ' + (TomlStr (Require-Field $p 'key' "action $id param")))
            if ($p.PSObject.Properties['label'] -and $p.label) {
                $lines.Add('label = ' + (TomlStr ([string]$p.label)))
            }
            if ($p.PSObject.Properties['description'] -and $p.description) {
                $lines.Add('description = ' + (TomlStr ([string]$p.description)))
            }
        }
    }

    foreach ($s in $steps) {
        $type = Require-Field $s 'type' "action $id step"
        $lines.Add('')
        $lines.Add('[[actions.steps]]')
        $lines.Add('type = ' + (TomlStr $type))
        switch ($type) {
            'copy' { $lines.Add('text = ' + (TomlStr (Require-Field $s 'text' "action $id copy"))) }
            'notify' { $lines.Add('text = ' + (TomlStr (Require-Field $s 'text' "action $id notify"))) }
            'open' { $lines.Add('target = ' + (TomlStr (Require-Field $s 'target' "action $id open"))) }
            'move' {
                $lines.Add('from = ' + (TomlStr (Require-Field $s 'from' "action $id move")))
                $lines.Add('to = ' + (TomlStr (Require-Field $s 'to' "action $id move")))
            }
            'wait' { $lines.Add('ms = ' + [int](Require-Field $s 'ms' "action $id wait")) }
            'action' { $lines.Add('id = ' + (TomlStr (Require-Field $s 'id' "action $id nested"))) }
            'run' {
                $lines.Add('command = ' + (TomlStr (Require-Field $s 'command' "action $id run")))
                if ($s.PSObject.Properties['args'] -and @($s.args).Count -gt 0) {
                    $lines.Add('args = ' + (TomlArray $s.args))
                }
                if ($s.PSObject.Properties['cwd'] -and $s.cwd) {
                    $lines.Add('cwd = ' + (TomlStr ([string]$s.cwd)))
                }
                if ($s.PSObject.Properties['shell'] -and $s.shell) { $lines.Add('shell = true') }
                if ($s.PSObject.Properties['terminal'] -and $s.terminal) { $lines.Add('terminal = true') }
            }
            default { throw "action $id 有未知步骤类型：$type" }
        }
    }

    return @{ Id = $id; Text = ($lines -join "`n") + "`n" }
}

function Get-TomlId([string]$text) {
    $m = [regex]::Match($text, '(?m)^\s*id\s*=\s*"([^"]+)"')
    if (-not $m.Success) {
        $m = [regex]::Match($text, "(?m)^\s*id\s*=\s*'([^']+)'")
    }
    return $(if ($m.Success) { $m.Groups[1].Value } else { $null })
}

function Start-GshDetached([string]$exe) {
    # 通过 WMI 启动：子进程完全脱离当前控制台，不会继承 stdout 管道，
    # 否则嵌套 powershell 里 Start-Process 会一直等到 gsh 退出才返回。
    $cmdline = 'cmd /c ""' + $exe + '" > "' + $outLog + '" 2> "' + $log + '""'
    $si = ([wmiclass]'Win32_ProcessStartup').CreateInstance()
    $si.ShowWindow = 0
    $result = ([wmiclass]'Win32_Process').Create($cmdline, $null, $si)
    if ($result.ReturnValue -ne 0) {
        throw "启动 gsh 失败：WMI ReturnValue=$($result.ReturnValue)"
    }
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 150
        $found = Get-Process gsh -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($found) { return $found }
    }
    throw "gsh 启动后 6 秒内没有出现进程，见 $log"
}

function Restart-Gsh {
    $proc = Get-Process gsh -ErrorAction SilentlyContinue | Select-Object -First 1
    $exe = if ($proc) { $proc.Path } else { $exeDefault }
    if (-not (Test-Path $exe)) { throw "找不到 gsh.exe：$exe" }

    if ($proc) {
        $proc | Stop-Process -Force
        Start-Sleep -Milliseconds 700
    }
    New-Item -ItemType Directory -Force -Path (Split-Path $log) | Out-Null
    if (Test-Path $log) { Remove-Item $log -Force }
    if (Test-Path $outLog) { Remove-Item $outLog -Force }

    $p = Start-GshDetached $exe
    $deadline = (Get-Date).AddSeconds(12)
    while ((Get-Date) -lt $deadline) {
        if ($p.HasExited) { throw "gsh 启动后退出，退出码 $($p.ExitCode)，见 $log" }
        if (Test-Path $log) {
            $text = Get-Content $log -Raw -Encoding UTF8 -ErrorAction SilentlyContinue
            if ($text -match '初始化|热键') { break }
        }
        Start-Sleep -Milliseconds 300
    }
    return $p
}

# --- main ---

New-Item -ItemType Directory -Force -Path $actionsDir | Out-Null

if ($List) {
    $rows = @()
    foreach ($file in Get-ChildItem $actionsDir -Filter *.toml | Sort-Object Name) {
        $t = Get-Content $file.FullName -Raw -Encoding UTF8
        $ids = [regex]::Matches($t, '(?m)^\s*id\s*=\s*"([^"]+)"')
        $titles = [regex]::Matches($t, '(?m)^\s*title\s*=\s*"([^"]+)"')
        for ($i = 0; $i -lt $ids.Count; $i++) {
            $rows += [pscustomobject]@{
                id    = $ids[$i].Groups[1].Value
                title = $(if ($i -lt $titles.Count) { $titles[$i].Groups[1].Value } else { '' })
                file  = $file.Name
            }
        }
    }
    if ($rows.Count -eq 0) { Write-Host "还没有注册任何动作" } else { $rows | Format-Table -AutoSize }
    exit 0
}

if ($Remove) {
    $target = Join-Path $actionsDir ("custom-$Remove.toml")
    if (-not (Test-Path $target)) { throw "没有 custom-$Remove.toml（只删注册脚本生成的文件）" }
    Remove-Item $target -Force
    Write-Host "已删除 $target" -ForegroundColor Green
    if ($NoRestart) {
        Write-Host "未重启，gsh 下次启动时生效" -ForegroundColor Yellow
    } else {
        $p = Restart-Gsh
        Write-Host "已重启 gsh pid=$($p.Id)" -ForegroundColor Green
    }
    exit 0
}

if (-not $Spec) { throw "用法：-Spec <json|toml> | -Remove <id> | -List" }
if (-not (Test-Path $Spec)) { throw "spec 不存在：$Spec" }
$full = (Resolve-Path $Spec).Path
$ext = [IO.Path]::GetExtension($full).ToLowerInvariant()

if ($ext -eq '.json') {
    $raw = Get-Content $full -Raw -Encoding UTF8
    $json = $raw | ConvertFrom-Json
    $built = Convert-SpecToToml $json
    $id = $built.Id
    $toml = $built.Text
    $target = Join-Path $actionsDir ("custom-$id.toml")
}
elseif ($ext -eq '.toml') {
    $toml = Get-Content $full -Raw -Encoding UTF8
    if ($toml -notmatch '\[\[actions\]\]') { throw "TOML 里没有 [[actions]]" }
    $id = Get-TomlId $toml
    if (-not $id) { throw "TOML 里找不到 id" }
    $target = Join-Path $actionsDir ("custom-$id.toml")
}
else {
    throw "只支持 .json 或 .toml：$full"
}

New-Item -ItemType Directory -Force -Path $actionsDir | Out-Null

# 同名 id 检查（同文件覆盖是允许的，别的文件里重名会静默冲突）
foreach ($file in Get-ChildItem $actionsDir -Filter *.toml) {
    if ($file.FullName -eq $target) { continue }
    $other = Get-TomlId (Get-Content $file.FullName -Raw -Encoding UTF8)
    if ($other -and $other -eq $id) {
        throw "id '$id' 已存在于 $($file.Name)，换个 id 或先删旧文件"
    }
}

# UTF-8 无 BOM，避免 TOML 解析器读到 BOM
[IO.File]::WriteAllText($target, $toml, (New-Object System.Text.UTF8Encoding($false)))
Write-Host "已写入 $target" -ForegroundColor Green

if ($NoRestart) {
    Write-Host "未重启，gsh 下次启动时生效" -ForegroundColor Yellow
    exit 0
}

$p = Restart-Gsh
Start-Sleep -Milliseconds 800
$text = if (Test-Path $log) { Get-Content $log -Raw -Encoding UTF8 -ErrorAction SilentlyContinue } else { '' }
$leaf = Split-Path $target -Leaf
if ($text -match [regex]::Escape($leaf)) {
    Write-Host "动作文件解析失败，gsh 已忽略它：" -ForegroundColor Red
    $line = ($text -split "`n" | Where-Object { $_ -match [regex]::Escape($leaf) }) -join "`n"
    throw $line
}

$hotkeyLine = ($text -split "`n" | Where-Object { $_ -match '热键' } | Select-Object -First 1)
Write-Host "已重启 gsh pid=$($p.Id)" -ForegroundColor Green
if ($hotkeyLine) { Write-Host $hotkeyLine }
Write-Host "在 gsh 里输入触发词试试：$id" -ForegroundColor Green
