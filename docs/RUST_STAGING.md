# Rust staging (Python default)

Production stays on **Python** until you explicitly opt in. Only **one Telegram poller** may run per bot token.

## Branch and binary

- Branch: main (Rust parity merged; release **v3.4.1**; production default remains **Python**)
- Linux x86_64 bundle: `rust/stationbot-linux-x86_64` (musl static build, runs on Debian 12 / glibc 2.36)
- Build musl release locally:
  ```bash
  cd rust
  export CARGO_TARGET_DIR=/tmp/stationbot-target
  rustup target add x86_64-unknown-linux-musl
  cargo build --locked --release --target x86_64-unknown-linux-musl -p stationbot-luna --bin stationbot
  cp /tmp/stationbot-target/x86_64-unknown-linux-musl/release/stationbot ../rust/stationbot-linux-x86_64
  ```

**Do not** ship a binary built only for glibc 2.39+ onto the mini-PC LXC (glibc 2.36); the process will not start.

## Tests

```bash
cd rust
cargo test --locked --test modules_support --test bot_flow
```

## Opt-in on an existing install

1. Copy the musl binary to `<root>/rust/stationbot-linux-x86_64` and `chmod +x`.
2. Ensure **supervisor** includes `bot_command()` and starts the child with `subprocess.Popen(bot_command(plan, root))`. Older 3.1.0-candidate supervisors always started Python; patch `stationbot/supervisor.py` on the host if needed.
3. Enable runtime:
   ```bash
   python3 deploy/enable-rust-runtime.py --root /path/to/luna-config
   # or
   python3 scripts/patch_install_runtime.py /path/to/luna-config
   ```
4. Restart the bot service **once** (supervisor reads `installation.json` at start).

Rollback:

```bash
python3 deploy/enable-rust-runtime.py --root /path/to/luna-config --disable
# or
python3 scripts/rollback_install_runtime.py /path/to/luna-config
systemctl restart yandex-station-bot
```

## Mini-PC staging (verified 2025-12-16)

| Item | Value |
|------|--------|
| PVE host | `root@10.11.0.209` (hostname `pve8`) |
| LXC | VMID **126**, name `yandex-bot` |
| Install root | `/opt/yandex-station-bot/luna-config` |
| Rust binary | `/opt/yandex-station-bot/luna-config/rust/stationbot-linux-x86_64` |
| Stations | `station2` → `10.11.0.200:5555` port **18200**; `mini3pro` → `10.11.0.46:5555` port **18146** |

SSH alias `minipc` may fail from some clients; use `10.11.0.209` and `pct exec 126 -- …`.

Quick checks inside the container:

```bash
/opt/yandex-station-bot/luna-config/rust/stationbot-linux-x86_64 \
  --config /opt/yandex-station-bot/luna-config/config.toml doctor
curl -sf http://127.0.0.1:18200/api/device
curl -sf http://127.0.0.1:18146/api/device
ps aux | grep -E 'stationbot-linux-x86_64|stationbot.*run'
```

Expected poller: `…/rust/stationbot-linux-x86_64 --config …/config.toml run` (supervisor remains Python).

## Telegram polling (Rust)

Rust logs `telegram_poll_failed kind=transport` or `kind=timeout` on transient network/proxy/long-poll timeouts, then backs off 1–10s and retries (see `rust/src/bot.rs`). One warning after restarts is normal if the bot keeps running.

Check egress in the container:

```bash
systemctl is-active yandex-station-bot yandex-bot-http-proxy yandex-bot-tunnel
journalctl -u yandex-station-bot -n 30 --no-pager | grep -E 'telegram_poll|bot_started'
```

Manual UX check: open **@yandex_station_alice_bot**, send `/menu`, press a few buttons (status, volume, LED). Replies must be HTML cards with inline buttons, not raw JSON.

**Do not merge to `main` or switch production default without owner approval.**


## Verification checklist (staging complete, not production cutover)

Run after staging script or deploy/enable-rust-runtime.py:

1. One poller: supervisor + one stationbot-linux-x86_64 run.
2. doctor: runtime rust, version 3.4.1, stations online.
3. curl local forwarded /api/volume.
4. wheel has supervisor bot_command.
5. pytest + cargo test.
6. Telegram UX human check.

Production default remains Python until owner approves.
## Mini-PC auto-check

From a machine with SSH to PVE:

```bash
cd repo && sed -i 's/\r$//' scripts/verify-rust-staging.sh
scp scripts/verify-rust-staging.sh root@10.11.0.209:/tmp/vrs.sh
ssh root@10.11.0.209 'pct push 126 /tmp/vrs.sh /tmp/vrs.sh && pct exec 126 -- bash /tmp/vrs.sh'
```

Success ends with **STAGING_VERIFY_OK** (one Rust poller, doctor 3.4.1, both stations online, volume tunnels respond).

See [RUST_STAGING_UAT.md](RUST_STAGING_UAT.md) for owner Telegram checklist after STAGING_VERIFY_OK.

Windows quick probe: `scripts/poll-pve-minipc.cmd` (ping + SSH + CT 126 status).

If `ssh root@10.11.0.209` fails with **No route to host** or CT 126 is stopped, restore PVE/CT first; local tests and `main` do not replace live `STAGING_VERIFY_OK`.

## After PVE or CT reboot

From WSL on a machine that can SSH to PVE:

```bash
cd repo && bash scripts/recover-rust-staging-minipc.sh
```

Then complete [RUST_STAGING_UAT.md](RUST_STAGING_UAT.md) in Telegram.


