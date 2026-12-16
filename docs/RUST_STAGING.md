# Rust staging (Python default)

Prod: Python. Opt-in: deploy/enable-rust-runtime.py. One poller per token.

Branch: feature/rust-module-parity
Binary: rust/stationbot-linux-x86_64

Tests: cd rust && cargo test --locked --test modules_support --test bot_flow

Mini-PC: python3 deploy/enable-rust-runtime.py; rollback --disable
Blocker: SSH minipc:22 refused
