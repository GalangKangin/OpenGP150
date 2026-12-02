@echo off
setlocal
echo Launching OpenGP150 Suite with verbose diagnostics...
set RUST_BACKTRACE=1
set RUST_LOG=info
set OPENGP150_LOG_STDERR=1
"%~dp0gp150-suite.exe"
set EXIT_CODE=%ERRORLEVEL%
echo.
echo OpenGP150 Suite exited with code %EXIT_CODE%.
echo Diagnostic log: %LOCALAPPDATA%\OpenGP150\suite.log
if exist "%LOCALAPPDATA%\OpenGP150\suite.log" (
  echo.
  echo --- Last 25 lines of suite.log ---
  powershell -NoProfile -Command "Get-Content -Tail 25 '%LOCALAPPDATA%\OpenGP150\suite.log'"
)
pause
