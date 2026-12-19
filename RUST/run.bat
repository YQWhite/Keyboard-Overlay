@echo off
cd /d "%~dp0"
if exist "dist\Keyloom.exe" (
    start "" "dist\Keyloom.exe"
) else (
    call build.bat
    if exist "dist\Keyloom.exe" start "" "dist\Keyloom.exe"
)
