@echo off
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0update-windows-local.ps1"
set "yapfast_update_exit=%errorlevel%"
echo.
pause
exit /b %yapfast_update_exit%
