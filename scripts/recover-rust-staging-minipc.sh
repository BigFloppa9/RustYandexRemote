#!/bin/bash
# After PVE/CT reboot: start CT if needed, redeploy Rust binary + supervisor, verify.
set -euo pipefail
PVE=${PVE_HOST:-root@10.11.0.209}
VMID=${VMID:-126}
REPO=${1:-$(cd "$(dirname "$0")/.." && pwd)}
echo "== PVE reachability =="
ssh -o BatchMode=yes -o ConnectTimeout=15 "$PVE" hostname
STAT=$(ssh -o BatchMode=yes "$PVE" pct status "$VMID" 2>/dev/null || true)
echo "$STAT"
if echo "$STAT" | grep -q stopped; then
  echo "Starting CT $VMID..."
  ssh "$PVE" pct start "$VMID"
  sleep 8
fi
bash "$REPO/scripts/staging-enable-rust-minipc.sh"
scp -o StrictHostKeyChecking=no "$REPO/scripts/verify-rust-staging.sh" "$PVE:/tmp/vrs.sh"
ssh "$PVE" "pct push $VMID /tmp/vrs.sh /tmp/vrs.sh && pct exec $VMID -- bash /tmp/vrs.sh"
echo "Recovery done. Run Telegram UAT: docs/RUST_STAGING_UAT.md"
