#!/bin/bash
# Staging: enable Rust runtime on existing Python install (one poller).
set -euo pipefail
ROOT="${1:-$HOME/.local/share/stationbot}"
REPO="${2:-$(dirname "$0")/..}"
cd "$REPO"
git fetch origin feature/rust-module-parity
git checkout feature/rust-module-parity
git pull --ff-only origin feature/rust-module-parity || true
test -f rust/stationbot-linux-x86_64
chmod +x rust/stationbot-linux-x86_64
python3 deploy/enable-rust-runtime.py --root "$ROOT"
echo "Restart bot service now (docker/systemd). Rollback: python3 deploy/enable-rust-runtime.py --root "$ROOT" --disable"
