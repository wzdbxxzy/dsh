# 重新编译并重启 gsh（务必带 custom-protocol，否则会变成连 localhost 的 dev 构建）
# 用法: powershell -ExecutionPolicy Bypass -File scripts\rebuild.ps1
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root "src-tauri\target\release\gsh.exe"
$log = Join-Path $root ".smoke\gsh.err.log"

$running = Get-Process gsh -ErrorAction SilentlyContinue
if ($running) {
    $running | Stop-Process -Force
    Start-Sleep -Milliseconds 700
    Write-Host "已停止旧的 gsh" -ForegroundColor DarkGray
}

Push-Location (Join-Path $root "src-tauri")
try {
    # custom-protocol = 生产构建；缺了它 Tauri 会去连 devUrl(localhost:1420)
    # build.bat 会先加载 VS 环境（link.exe 不在 PATH 时也能编）
    cmd /c "`"$PSScriptRoot\build.bat`""
    if ($LASTEXITCODE -ne 0) { throw "cargo build 失败" }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force -Path (Split-Path $log) | Out-Null
if (Test-Path $log) { Remove-Item $log -Force }
$outLog = Join-Path (Split-Path $log) "gsh.out.log"
if (Test-Path $outLog) { Remove-Item $outLog -Force }

# WMI 启动，进程完全脱离当前控制台，脚本不会被 gsh 拖住
$cmdline = 'cmd /c ""' + $exe + '" > "' + $outLog + '" 2> "' + $log + '""'
$si = ([wmiclass]'Win32_ProcessStartup').CreateInstance()
$si.ShowWindow = 0
$result = ([wmiclass]'Win32_Process').Create($cmdline, $null, $si)
if ($result.ReturnValue -ne 0) { throw "启动 gsh 失败：$($result.ReturnValue)" }
Start-Sleep -Seconds 3
if (-not (Get-Process gsh -ErrorAction SilentlyContinue)) { throw "gsh 启动后立即退出，查看 $log" }
Write-Host "已启动 gsh" -ForegroundColor Green
Get-Content $log -Encoding UTF8 -ErrorAction SilentlyContinue | Select-Object -First 3
