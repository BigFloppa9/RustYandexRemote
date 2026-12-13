# Rust LUNA adapter — experimental

This crate is an incomplete migration slice. It is not a Telegram bot, installer,
or production replacement. It provides bounded JSON responses, model and
capability checks, volume reads/writes, ring/logo LED operations, clocks, and
an initial audio job client and bounded PCM recording. Plum playback applies
software volume scaling and blocks at zero; only mock tests have checked it. The
current tests use a local mock server; no station actions were performed.

The SQLite module is an experimental partial port of access, action tracking,
station selection and timer state. Tests use temporary databases only. Do not
open the live bot database concurrently with this module.

On 2026-12-13 the standalone `luna-readonly-check` was run in CT126
against the existing LUNA tunnels. It read model, feature count and volume
on Mini 3 Pro and Station 2; no device settings were changed. The running
Python bot remained active. This does not qualify audio, LED, Telegram or
the Rust adapter as a production replacement.

Run `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings`.
The development environment used rustc/cargo 1.99.1 on WSL x86_64.

Remaining before deployment: hardware validation of Plum playback, complete audio integration, recording parity,
owner APIs, state and migration, roles, Telegram interface, installers, fault
tests, real-station acceptance, and rollback qualification. Refer to
`../docs/RUST_MIGRATION_ASSESSMENT.md`.
