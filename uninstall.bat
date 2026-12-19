@echo off
chcp 65001 >nul
cd /d "%~dp0"
set "IP=%~1"
if "%IP%"=="" set /p "IP=Адрес колонки [192.168.0.229]: "
if "%IP%"=="" set "IP=192.168.0.229"
where py >nul 2>nul && (set "PY=py -3") || (set "PY=python")
%PY% "resources\installer\rs_install.py" uninstall %IP% %2 %3 %4 %5
echo.
pause
