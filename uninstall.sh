#!/bin/sh
# Удаление бота с колонки (Linux/macOS).
cd "$(dirname "$0")" || exit 1
IP="$1"
if [ -z "$IP" ]; then printf 'Адрес колонки [192.168.0.229]: '; read IP; fi
[ -z "$IP" ] && IP=192.168.0.229
[ $# -gt 0 ] && shift
exec python3 resources/installer/rs_install.py uninstall "$IP" "$@"
