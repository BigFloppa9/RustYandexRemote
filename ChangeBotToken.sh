#!/bin/sh
# Заменить токен бота и владельца (ID или @username) на колонке. Остальные настройки, доступы и звуки не трогаются.
# Без аргументов колонка ищется в сети сама; можно передать адрес: ./ChangeBotToken.sh 192.168.0.229
cd "$(dirname "$0")" || exit 1
exec python3 resources/installer/rs_install.py ChangeBotToken "$@"
