@echo off
rem @author ShiSiShu
rem @date 2026/12/08
rem
rem Danqing LogLens competitive benchmark.
rem
rem Usage: double-click, or call from any directory (cd's to this folder first).
rem
rem ENCODING: THIS FILE MUST STAY PURE ASCII. cmd.exe parses .bat lines with the system
rem code page (936 here); UTF-8 Chinese in a .bat corrupts line parsing - rem lines get
rem executed as commands (2026-12-08, see tools\run-log-dev.bat).

setlocal
cd /d "%~dp0"

echo ========================================
echo Danqing LogLens competitive benchmark
echo ========================================

echo.
echo [1/5] building release...
cargo build --release --bin logbench
if errorlevel 1 (
    echo build failed!
    pause
    exit /b 1
)

echo.
echo [2/5] 1GB plain-text log (cold start)...
echo ----------------------------------------
cargo run --release --bin logbench -- test-data/test-1g.log

echo.
echo [3/5] 1GB plain-text log (warm start)...
echo ----------------------------------------
cargo run --release --bin logbench -- test-data/test-1g.log

echo.
echo [4/5] 1GB JSONL (cold start)...
echo ----------------------------------------
cargo run --release --bin logbench -- test-data/test-1g.jsonl

echo.
echo [5/5] 1GB JSONL (warm start + field filter)...
echo ----------------------------------------
cargo run --release --bin logbench -- test-data/test-1g.jsonl --filter "level=ERROR status=500"

echo.
echo ========================================
echo done
echo ========================================
echo.
echo Notes:
echo - cold start: first open, dominated by disk I/O
echo - warm start: file already in cache, stable numbers
echo - field filter: JSONL-only feature
echo.
pause
