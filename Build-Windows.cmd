@echo off
setlocal
pushd "%~dp0" || exit /b 1
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -File "%~dp0scripts\bootstrap-windows.ps1"
set "result=%errorlevel%"
if not "%result%"=="0" echo Build stopped. Check the message above and target\installer\bootstrap.log if available.
popd
pause
exit /b %result%
