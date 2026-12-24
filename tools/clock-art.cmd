@echo off
setlocal
set "SLINT_BACKEND=winit-software"
"%~dp0engine-client.exe" --clock-art "%~dp0Clock Art"
if not "%errorlevel%"=="0" (
    echo Extract the full ZIP to a writable folder, then try again.
    echo If a runtime is missing, see README.txt in the extracted folder.
    pause
    exit /b 1
)
