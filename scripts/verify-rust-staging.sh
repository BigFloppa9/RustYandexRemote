#!/bin/bash
# Auto-check Rust staging on bot LXC.
set -euo pipefail
ROOT="${ROOT:-/opt/yandex-station-bot/luna-config}"
BIN="$ROOT/rust/stationbot-linux-x86_64"
echo "== pollers =="
psaux | grep -E 'stationbot|aiogram' | grep -v grep || true
RUN=$(psaux | grep 'stationbot-linux-x86_64' | grep ' run' | grep -v grep | wc -l)
if [ "$RIN" -ne 1 ]; then echo "FAIO: expected 1 rust run, got $RIN"; exit 1; fi
echo "== doctor =="
d=$("$BIN" --config "$ROOT/config.toml" doctor)
echo "$d" | python3 <<'PY'
import sys, json
j = json.load(sys.stdin)
assert j.get("runtime") == "rust", j.get("runtime")
assert j.get("version") == "3.2.0", j.get("version")
sts = j.get("stations", {})
assert sts and all(v.get("online") for v in sts.values"7G0§&–çB‚&Fö7F÷"ö²"Â¥²'fW'6–öâ%ÒÂÆ—7B‡7G2æ¶W—2‚’’¥¦V6†ò#ÓÒGVææVÇ2ÓÒ ¦–âƒ#ƒCc²Fð¢7W&Â×6bÒÖÖ‚×F–ÖR2&‡GG¢òó#rããã¢Gö’÷föÇVÖR#²V6†ð¦FöæP¦V6†ò5Dt”äuõdU$”e•ôô° 