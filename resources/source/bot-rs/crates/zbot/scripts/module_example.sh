#!/bin/sh
# meta name: Шаблон модуля
# meta version: 1.0.0
# meta developer: @ваш_ник
# meta description: Пример модуля: шапка, слова для голоса, конфиг и запрос в сеть
# meta words: пример модуля
# meta silence: no
# meta confirm: no
# cfg GREETING | text | Привет, колонка | Фраза, которую выводит модуль
# cfg REPEAT | int | 1 | Сколько раз её повторить (от 1 до 20)
# cfg EXCLAIM | bool | no | Добавлять восклицательный знак
# cfg TOKEN | secret | | Пример скрытого значения
# cfg CHECK_URL | text | | Адрес для проверки сети (пусто: не проверять)

GREETING=${CFG_GREETING:-Привет, колонка}
REPEAT=${CFG_REPEAT:-1}
EXCLAIM=${CFG_EXCLAIM:-0}
TOKEN=${CFG_TOKEN:-}
CHECK_URL=${CFG_CHECK_URL:-}

case $REPEAT in ''|*[!0-9]*) REPEAT=1 ;; esac
[ "$REPEAT" -lt 1 ] && REPEAT=1
[ "$REPEAT" -gt 20 ] && REPEAT=20
[ "$EXCLAIM" = 1 ] && GREETING="$GREETING!"

i=0
while [ "$i" -lt "$REPEAT" ]; do
    echo "$GREETING"
    i=$((i + 1))
done

if [ -n "$TOKEN" ]; then
    echo "Токен задан (${#TOKEN} симв.)"
else
    echo "Токен не задан"
fi

if [ -n "$CHECK_URL" ]; then
    if wget -q -T 5 -O /dev/null "$CHECK_URL"; then
        echo "Сеть работает"
    else
        echo "Сети нет"
    fi
fi
