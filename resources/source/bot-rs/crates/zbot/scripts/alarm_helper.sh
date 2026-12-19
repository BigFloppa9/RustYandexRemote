#!/bin/sh
PIDFILE="/var/run/alarm_helper.pid"
MODE=${1:-start}

# Determine script base dir dynamically
if [ -d "/bkupgrade/data/opt" ]; then
    OPT_DIR="/bkupgrade/data/opt"
elif [ -d "/data/opt" ]; then
    OPT_DIR="/data/opt"
else
    OPT_DIR="$(dirname "$0")"
fi

# Останавливается только проигрыватель сирены (по pid). `killall aplay` обрывал бы весь звук колонки.
PLAYPID="/tmp/zb_siren_play.pid"
kill_player() {
    if [ -f "$PLAYPID" ]; then
        kill -TERM "$(cat "$PLAYPID")" 2>/dev/null
        rm -f "$PLAYPID"
    fi
}

# Один проигрыш файла в фоне, чтобы знать pid и остановить именно его.
play_one() {
    aplay -q "$1" 2>/dev/null &
    P=$!
    echo $P > "$PLAYPID"
    wait $P 2>/dev/null
    RC=$?
    # код 1-127: aplay не смог (нет устройства), пробуем tinyplay; 143 = остановлен нами
    if [ $RC -ne 0 ] && [ $RC -lt 128 ] && [ -f "$PIDFILE" ]; then
        tinyplay "$1" 2>/dev/null
    fi
}

if [ "$MODE" = "stop" ]; then
    if [ -f "$PIDFILE" ]; then
        PID=$(cat "$PIDFILE")
        if [ -n "$PID" ]; then
            kill -9 "$PID" 2>/dev/null
        fi
        rm -f "$PIDFILE"
    fi
    kill_player
    rm -f /tmp/tcb_alarm_active /tmp/tcb_alarm_loop.pid /tmp/tcb_alarm_player.pid 2>/dev/null
    [ -f "$OPT_DIR/rgb_effects.sh" ] && sh "$OPT_DIR/rgb_effects.sh" stop >/dev/null 2>&1
    [ "$2" != "nodisplay" ] && [ -f "$OPT_DIR/led_helper.sh" ] && sh "$OPT_DIR/led_helper.sh" clear >/dev/null 2>&1
    # Turn off leds in sysfs if present
    for l in /sys/class/leds/*red* /sys/class/leds/*blue* /sys/class/leds/*green*; do
        [ -f "$l/brightness" ] && echo 0 > "$l/brightness" 2>/dev/null
    done
    # громкость возвращает бот: он помнит значение до тревоги
    exit 0
fi

# Stop any previous instance
if [ -f "$PIDFILE" ]; then
    PID=$(cat "$PIDFILE")
    if [ -n "$PID" ]; then
        kill -9 "$PID" 2>/dev/null
    fi
    rm -f "$PIDFILE"
fi
kill_player
killall -9 rgb_loop.sh 2>/dev/null

echo $$ > "$PIDFILE"

# Maximum loud volume across all known mixers
amixer -q set Master 100% 2>/dev/null || amixer -q set Master 255 2>/dev/null || amixer -q set Playback 100% 2>/dev/null || amixer -q set 'Line Out' 100% 2>/dev/null || amixer -q set Speaker 100% 2>/dev/null

# Visual alert
if [ -f "$OPT_DIR/rgb_effects.sh" ]; then
    sh "$OPT_DIR/rgb_effects.sh" police 0.04 >/dev/null 2>&1 &
fi
# второй аргумент nodisplay: у колонки нет экрана, надпись HELP не выводится
if [ "$2" != "nodisplay" ] && [ -f "$OPT_DIR/led_helper.sh" ]; then
    sh "$OPT_DIR/led_helper.sh" show B0 C0 E0 F0 G0 A1 D1 E1 F1 G1 D2 E2 F2 A3 B3 E3 F3 G3 >/dev/null 2>&1
fi

SOUNDS_DIR="$OPT_DIR/sounds"
WARN_FILE="$SOUNDS_DIR/police_warning.wav"
ALARM_FILE="$SOUNDS_DIR/alarm_loud.wav"
[ ! -f "$ALARM_FILE" ] && ALARM_FILE="$SOUNDS_DIR/alarm.wav"
[ ! -f "$ALARM_FILE" ] && ALARM_FILE="$SOUNDS_DIR/siren.wav"

if [ "$MODE" != "siren_only" ] && [ -f "$WARN_FILE" ]; then
    play_one "$WARN_FILE"
fi

# Continuous siren loop until stopped!
while [ -f "$PIDFILE" ]; do
    if [ -f "$ALARM_FILE" ]; then
        play_one "$ALARM_FILE"
    else
        # Fallback beep if sound file is missing
        echo -e "\a" > /dev/tty0 2>/dev/null
        sleep 1
    fi
done

rm -f "$PIDFILE"
