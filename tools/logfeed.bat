@echo off
rem Append synthetic log lines to a file for LogLens live-tail testing.
rem Usage: drag a .log file onto this .bat, or run:
rem   logfeed.bat [target-file]   (default: live-test.log in current dir)
rem Options (interval/lines/count/format/rotate-every) live in logfeed.py --help.
set "TARGET=%~1"
if "%TARGET%"=="" set "TARGET=live-test.log"
python "%~dp0logfeed.py" "%TARGET%" --interval 0.25
