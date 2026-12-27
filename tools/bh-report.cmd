@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0bh-report.ps1" -Open %*
exit /b %ERRORLEVEL%
