@echo off
setlocal
set PVE=10.11.0.209
ping -n 2 -w 2000 %PVE% | findstr /i "TTL Reply" >nul
if errorlevel 1 (
  echo PVE %PVE% unreachable - check host power and LAN route
  exit /b 1
)
ssh -o ConnectTimeout=10 -o BatchMode=yes root@%PVE% "hostname; pct status 126"
if errorlevel 1 exit /b 1
echo OK - from WSL run: bash scripts/recover-rust-staging-minipc.sh
exit /b 0
