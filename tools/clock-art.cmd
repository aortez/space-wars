@echo off
setlocal
set "SLINT_BACKEND=winit-software"
"%~dp0engine-client.exe" --clock-art "%~dp0Clock Art"
if errorlevel 1 (
    echo Extract the full ZIP to a writable folder, then try again.
    pause
    exit /b 1
)
