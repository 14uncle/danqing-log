@echo off
rem @author ShiSiShu
rem @date 2026/12/08
rem
rem Danqing LogLens launcher - replaces RustRover's debug run.
rem
rem Usage (double-click, or call from any cmd directory):
rem     tools\run-log-dev.bat                      build debug, launch (empty state)
rem     tools\run-log-dev.bat release              build release, launch
rem     tools\run-log-dev.bat D:\logs\a.log        launch with a file (relative paths resolve
rem                                               against the caller's directory)
rem     tools\run-log-dev.bat release D:\logs\a.log
rem
rem Why this script exists:
rem   1) cargo resolves Cargo.toml from the current directory upward; running from the farm
rem      root fails outright;
rem   2) the rustup override and .cargo\config.toml (when the patch is enabled) apply per
rem      working directory - cd to the repo root here;
rem   3) start detaches, so the terminal is free immediately.
rem
rem ENCODING: THIS FILE MUST STAY PURE ASCII. cmd.exe parses .bat lines with the system
rem code page (936 here); UTF-8 Chinese in a .bat corrupts line parsing - rem lines get
rem executed as commands (2026-12-08). chcp 65001 inside the file does NOT help.
rem
rem Note: windows_subsystem = "windows" means no console - logs go to
rem       target\<profile>\logs\ (framework init_log writes next to the exe).

setlocal

rem Args: "release" is a switch; anything else is the file to open.
set "RAW_ARG=%~1"
if /i "%~1"=="release" set "RAW_ARG=%~2"
if /i "%~1"=="debug" set "RAW_ARG=%~2"
rem Resolve the file to an absolute path BEFORE cd (relative paths would drift).
set "LOG_ARG="
if not "%RAW_ARG%"=="" for %%F in ("%RAW_ARG%") do set "LOG_ARG=%%~fF"

set "TARGET=debug"
set "BUILD_ARGS="
if /i "%~1"=="release" (
    set "TARGET=release"
    set "BUILD_ARGS=--release"
)

rem Switch to the repo root (this script lives in tools\).
cd /d "%~dp0.."

echo [run-dev] cargo build %BUILD_ARGS%
cargo build %BUILD_ARGS%
if errorlevel 1 (
    echo.
    echo [run-dev] build failed, not launched.
    pause
    exit /b 1
)

set "EXE=%CD%\target\%TARGET%\danqing-log.exe"
if not exist "%EXE%" (
    echo [run-dev] executable not found: %EXE%
    pause
    exit /b 1
)

echo [run-dev] launching %EXE%
echo [run-dev] log dir %CD%\target\%TARGET%\logs\
if defined LOG_ARG (
    echo [run-dev] opening %LOG_ARG%
    start "" "%EXE%" "%LOG_ARG%"
) else (
    start "" "%EXE%"
)
