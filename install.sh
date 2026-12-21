#!/bin/sh
# Установка бота на колонку (Linux/macOS). Нужны python3 и adb (в PATH или resources/adb).
# Без аргументов колонки ищутся в сети сами; можно передать адрес: ./install.sh 192.168.0.229
cd "$(dirname "$0")" || exit 1
exec python3 resources/installer/rs_install.py "$@"
