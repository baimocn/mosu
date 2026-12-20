@echo off
if not defined MOSU_HOME set "MOSU_HOME=%~dp0preview-data"
if not exist "%MOSU_HOME%" mkdir "%MOSU_HOME%"
start "Mosu" "%~dp0mosu-gui.exe"
