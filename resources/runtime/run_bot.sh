#!/bin/sh
# Supervisor Rust-бота на колонке: держит zbot, журнал в /tmp (ОЗУ, флеш не изнашивается), перезапуск через 10 с.
D=/data/opt/bot
LOG=/tmp/zbot.log
SUP=/tmp/zbot-supervisor.pid
[ -x "$D/zbot" ] || { echo "$(date) нет $D/zbot" >> "$LOG"; exit 1; }
# один экземпляр
if [ -f "$SUP" ] && [ "$(cat "$SUP")" != "$$" ] && kill -0 "$(cat "$SUP")" 2>/dev/null; then exit 0; fi
echo $$ > "$SUP"
echo "$(date) supervisor starting (pid $$)" >> "$LOG"
CHILD=""
TRIM=""
cleanup() {
  [ -n "$CHILD" ] && kill "$CHILD" 2>/dev/null
  [ -n "$TRIM" ] && kill "$TRIM" 2>/dev/null
  rm -f "$SUP" /tmp/zbot.pid
  exit 0
}
trap cleanup TERM INT
# журнал лежит в ОЗУ: раз в 10 минут обрезается, если вырос
(
  SL=""
  trap '[ -n "$SL" ] && kill "$SL" 2>/dev/null; exit 0' TERM
  while :; do
    sleep 600 &
    SL=$!
    wait "$SL"
    [ "$(wc -c < "$LOG" 2>/dev/null || echo 0)" -gt 300000 ] && : > "$LOG"
  done
) &
TRIM=$!
cd "$D" || exit 1
export PATH="/opt/bin:/opt/sbin:/data/opt/bin:/bkupgrade/data/opt/bin:$PATH"
export ZBOT_DIR="$D"
while true; do
  "$D/zbot" >> "$LOG" 2>&1 &
  CHILD=$!
  echo "$CHILD" > /tmp/zbot.pid
  # при нехватке памяти ядро должно пожертвовать ботом, а не системой колонки
  echo 800 > "/proc/$CHILD/oom_score_adj" 2>/dev/null
  wait "$CHILD"
  RC=$?
  DELAY=10
  [ "$RC" = 2 ] && DELAY=60   # токен не задан: не крутиться вхолостую
  echo "$(date) bot exited (code $RC), restart in ${DELAY}s" >> "$LOG"
  sleep "$DELAY" &
  wait $!
done
