@echo off
setlocal
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Ergon-Setup.ps1" %*
exit /b %ERRORLEVEL%
