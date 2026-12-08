@echo off
rem @author 十四叔
rem @date 2026/12/08
rem
rem 丹青日志 LogLens 本机启动器 —— 替代 RustRover 的 debug 启动。
rem
rem 用法（双击，或在任意目录 cmd 里调用）：
rem     tools\run-log-dev.bat                      debug 构建后拉起（空态开局）
rem     tools\run-log-dev.bat release              release 构建后拉起
rem     tools\run-log-dev.bat D:\logs\a.log        带文件启动（相对路径按调用处解析）
rem     tools\run-log-dev.bat release D:\logs\a.log  同上，release 构建
rem
rem 为什么要有它：
rem   1) cargo 只认「当前目录向上找 Cargo.toml」，从农场根跑会直接报错；
rem   2) rustup 目录 override 与 .cargo\config.toml（若临时开启 patch）都按 CWD 生效
rem      —— 这里统一 cd 到仓库根；
rem   3) start 脱离启动，终端立即可用。
rem
rem 注意：windows_subsystem = "windows"，没有控制台 —— 日志在
rem       target\<profile>\logs\ 下（框架 init_log 落 exe 同级）。

chcp 65001 >nul
setlocal

rem 解析参数：release 是开关，其余任何参数视为要打开的文件
set "RAW_ARG=%~1"
if /i "%~1"=="release" set "RAW_ARG=%~2"
if /i "%~1"=="debug" set "RAW_ARG=%~2"
rem 文件参数在 cd 之前解析成绝对路径（下面会切目录，相对路径会失真）
set "LOG_ARG="
if not "%RAW_ARG%"=="" for %%F in ("%RAW_ARG%") do set "LOG_ARG=%%~fF"

set "TARGET=debug"
set "BUILD_ARGS="
if /i "%~1"=="release" (
    set "TARGET=release"
    set "BUILD_ARGS=--release"
)

rem 切到仓库根（本脚本在 tools\ 下）
cd /d "%~dp0.."

echo [run-dev] cargo build %BUILD_ARGS%
cargo build %BUILD_ARGS%
if errorlevel 1 (
    echo.
    echo [run-dev] 构建失败，未启动。
    pause
    exit /b 1
)

set "EXE=%CD%\target\%TARGET%\danqing-log.exe"
if not exist "%EXE%" (
    echo [run-dev] 找不到 %EXE%
    pause
    exit /b 1
)

echo [run-dev] 启动 %EXE%
echo [run-dev] 日志目录 %CD%\target\%TARGET%\logs\
if defined LOG_ARG (
    echo [run-dev] 打开文件 %LOG_ARG%
    start "" "%EXE%" "%LOG_ARG%"
) else (
    start "" "%EXE%"
)
