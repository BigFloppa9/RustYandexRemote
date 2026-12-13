# Rust LUNA adapter — experimental

This crate is an incomplete migration slice. It is not a Telegram bot, installer,
or production replacement. It provides bounded JSON responses, model and
capability checks, volume reads/writes, ring/logo LED operations, clocks, and
an initial audio job client and bounded PCM recording. Plum playback is deliberately unavailable until
the existing software volume mitigation is ported. The
current tests use a local mock server; no station actions were performed.

Run `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings`.
The development environment used rustc/cargo 1.99.1 on WSL x86_64.

Remaining before deployment: Plum playback, complete audio integration, recording parity,
owner APIs, state and migration, roles, Telegram interface, installers, fault
tests, real-station acceptance, and rollback qualification. Refer to
`../docs/RUST_MIGRATION_ASSESSMENT.md`.
