@echo off
REM Build gsh release. Loads VS environment first so link.exe is found.
setlocal
set "VCVARS=C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat"
if exist "%VCVARS%" call "%VCVARS%" >nul
cargo build --release --features tauri/custom-protocol
exit /b %ERRORLEVEL%
