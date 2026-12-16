#!/bin/bash
# Staging: enable Rust runtime on mini-PC LXC (VMID 126). One poller.
set -euo pipefail
PVE=${PVE_HOST:-root@10.11.0.209}
VMID=${VMID:-126}
ROOT_IN_CT=${1:-/opt/yandex-station-bot/luna-config}
REPO=${2:-$(cd "$(dirname "$0")/.." && pwd)}
BIN=${REPO}/rust/stationbot-linux-x86_64
test -f "$BIN"
scp -o StrictHostKeyChecking=no "$BIN" "$PVE:/tmp/stationbot-linux-x86_64-musl"
ssh -o StrictHostKeyChecking=no "$PVE" pct push "$VMID" /tmp/stationbot-linux-x86_64-musl /tmp/stationbot-linux-x86_64-musl
ssh -o StrictHostKeyChecking=no "$PVE" pct exec "$VMID" -- install -m 755 /tmp/stationbot-linux-x86_64-musl "$ROOT_IN_CT/rust/stationbot-linux-x86_64"
scp -o StrictHostKeyChecking=no "$REPO/scripts/patch_install_runtime.py" "$PVE:/tmp/patch_install_runtime.py"
scp -o StrictHostKeyChecking=no "$REPO/src/stationbot/supervisor.py" "$PVE:/tmp/supervisor_rust.py"
ssh -o StrictHostKeyChecking=no "$PVE" pct push "$VMID" /tmp/patch_install_runtime.py /tmp/patch_install_runtime.py
ssh -o StrictHostKeyChecking=no "$PVE" pct push "$VMID" /tmp/supervisor_rust.py /tmp/supervisor_rust.py
SUP=$(ssh -o StrictHostKeyChecking=no "$PVE" pct exec "$VMID" -- find /opt/yandex-station-bot/luna-releases -path '*/stationbot/supervisor.py' | head -1)
ssh -o StrictHostKeyChecking=no "$PVE" pct exec "$VMID" -- cp /tmp/supervisor_rust.py "$SUP"
ssh -o StrictHostKeyChecking=no "$PVE" pct exec "$VMID" -- python3 /tmp/patch_install_runtime.py "$ROOT_IN_CT"
ssh -o StrictHostKeyChecking=no "$PVE" pct exec "$VMID" -- systemctl restart yandex-station-bot
echo "Rust staging enabled. Rollback: scripts/rollback_install_runtime.py + restart"
