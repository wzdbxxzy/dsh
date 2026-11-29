@echo off
REM Build gsh release. Loads VS environment first so link.exe is found.
REM 在任意目录调用都可以：自动切换到 src-tauri。
setlocal
cd /d "%~dp0..\src-tauri" || exit /b 1
set "VCVARS=C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat"
if exist "%VCVARS%" call "%VCVARS%" >nul
cargo build --release --features tauri/custom-protocol
exit /b %ERRORLEVEL%
