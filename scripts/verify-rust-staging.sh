#!/bin/bash
# Auto-check Rust staging on bot LXC.
set -euo pipefail
ROOT="${ROOT:-/opt/yandex-station-bot/luna-config}"
BIN="$ROOT/rust/stationbot-linux-x86_64"
echo "== pollers =="
ps aux | grep -E 'stationbot|aiogram' | grep -v grep || true
RUN=$(ps aux | grep 'stationbot-linux-x86_64' | grep ' run' | grep -v grep | wc -l)
if [ "$RUN" -ne 1 ]; then echo "FAIL: expected 1 rust run, got $RUN"; exit 1; fi
echo "== doctor =="
d=$("$BIN" --config "$ROOT/config.toml" doctor)
printf '%s' "$d" | python3 -c "import sys,json; j=json.load(sys.stdin); assert j.get('runtime')=='rust'; assert j.get('version')=='3.2.0'; sts=j.get('stations',{}); assert sts and all(v.get('online') for v in sts.values()); print('doctor ok', j['version'], list(sts.keys()))"
echo "== tunnels =="
for p in 18200 18146; do
  curl -sf --max-time 3 "http://127.0.0.1:$p/api/volume"
  echo
done
echo STAGING_VERIFY_OK
