@echo off
rem @author ShiSiShu
rem @date 2026/12/08
rem
rem Danqing LogLens performance test (release build).
rem
rem Usage: double-click, or call from any directory (cd's to this folder first).
rem
rem ENCODING: THIS FILE MUST STAY PURE ASCII. cmd.exe parses .bat lines with the system
rem code page (936 here); UTF-8 Chinese in a .bat corrupts line parsing - rem lines get
rem executed as commands (2026-12-08, see tools\run-log-dev.bat).

setlocal
cd /d "%~dp0"

echo ========================================
echo danqing-log performance test (release)
echo ========================================

echo.
echo [1/4] building release...
cargo build --release --bin logbench
if errorlevel 1 (
    echo build failed!
    pause
    exit /b 1
)

echo.
echo [2/4] test: 1GB plain-text log
cargo run --release --bin logbench -- test-data/test-1g.log

echo.
echo [3/4] test: 1GB JSONL
cargo run --release --bin logbench -- test-data/test-1g.jsonl

echo.
echo [4/4] test: 1GB JSONL (with field filter)
cargo run --release --bin logbench -- test-data/test-1g.jsonl --filter "level=ERROR status=500"

echo.
echo ========================================
echo done
echo ========================================
pause
