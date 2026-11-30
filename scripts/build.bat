@echo off
REM gsh release ????
REM ???scripts\build.bat?????????
setlocal
cd /d "%~dp0..\src-tauri" || exit /b 1
set "VCVARS=C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat"
if exist "%VCVARS%" call "%VCVARS%" >nul
cargo build --release --features tauri/custom-protocol
exit /b %ERRORLEVEL%
