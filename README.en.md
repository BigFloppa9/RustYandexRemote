<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-dark.en.svg">
    <img alt="Rust Yandex Remote: Telegram control for the Yandex Station Mini 2, one static binary that runs on the speaker" src="docs/assets/hero-light.en.svg">
  </picture>
</p>

**English** · [Русский](README.md)

> The Python version of this bot needs about 44 MB of flash and 60–75 MB of RAM on a speaker that has 15.9 MB of free flash and about 115 MB of free RAM.
> This port is one static `aarch64` binary of 3.97 MB, so the bot lives on the speaker and the computer can stay off.

**[Changelog](CHANGELOG.en.md)** · **[Benchmark](docs/en/BENCHMARK.md)** · **[Writing modules](docs/en/MODULES.md)** · **[Notice](NOTICE.md)**

## Real numbers

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/bench-device-dark.en.svg">
  <img alt="Flash and RAM of the Python bot stack against the Rust binary on a Yandex Station Mini 2" src="docs/assets/bench-device-light.en.svg">
</picture>

Flash and RAM figures were recorded on a real Mini 2 during the migration. The Rust RAM figure comes from v0.5.0 and has not been repeated on the current release; [BENCHMARK](docs/en/BENCHMARK.md) says exactly what was measured, where and how.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/bench-startup-dark.en.svg">
  <img alt="Process start time of zbot against Python with the Telegram stack, log scale" src="docs/assets/bench-startup-light.en.svg">
</picture>

The start-time chart comes from an x86_64 sandbox, not from the speaker. It shows the cost of loading the Telegram stack, not the Telegram login. Reproduce it with `python3 scripts/bench.py`.

## What it does

One panel per user: the bot edits a single message instead of flooding the chat, and removes the commands you type.

- **Sound:** volume, sound board and memes, sound themes, text to speech, voice messages to the speaker, room listening, siren, fake ban.
- **Player and music** through text requests to Alice (`maind --cli`).
- **Screen and light:** clock display, RGB backlight, timer and alarm.
- **System:** hardware diagnostics, memory and disk, network check, cache cleaning, reboot, a terminal and script upload.
- **Dialog history** parsed from the speaker logs.
- **My functions:** your own scripts as modules with a name, version, voice words, per-module config and per-module rights. A voice phrase after "Alice, …" can start a module. See [Writing modules](docs/en/MODULES.md).
- **Access:** owner, admins and users, each with a switchable set of rights; invitations by `@username` or ID.
- **Telegram routes:** direct, your proxy, Cloudflare Worker, or WebSocket, behind a local SOCKS5 bridge with automatic fallback and recovery.

## Quick start

You need a bot token from [@BotFather](https://t.me/BotFather), your numeric Telegram ID, and a Station Mini 2 that already allows adb over the network (port 5555, root). The installer does not unlock or flash the speaker.

1. Download the archive from [Releases](https://github.com/bigfloppa9/RustYandexRemote/releases) and unpack it.
2. Run `install.bat` (Windows) or `./install.sh` (Linux and macOS, needs `python3` and `adb`).
3. Choose how the bot runs:
   - **1, on the speaker.** The speaker is found in the network, one binary is copied, the computer is not needed afterwards.
   - **2, through a PC.** The bot runs on Windows or Linux x64 and controls the speaker over adb. Voice messages and "add sound" need `ffmpeg` on that computer.
4. The installer offers to reboot the speaker, waits for it, and prints `Ready: Bot online as @…`.

`ChangeBotToken` replaces the token and the owner. `uninstall` removes the bot. If the speaker still runs the old Python bot, the installer can migrate its settings.

The release archive on this page does not contain the sound pack: the sounds come from the original project and have no licence, see [NOTICE](NOTICE.md). The installer skips sounds that are not there.

## Modules in one file

A script becomes a module by adding a header. The bot reads it when you upload the file.

```sh
#!/bin/sh
# meta name: Router reboot
# meta version: 1.0.0
# meta developer: @you
# meta words: reboot the router
# cfg ROUTER_IP | text | 192.168.0.1 | Router address
# cfg FAST | bool | no | Skip the confirmation
```

The name and version appear on the module card, the words become voice triggers, and every `# cfg` line becomes a setting you change in the menu. The script receives it as `CFG_ROUTER_IP`. The bot sends a ready template when you press the link in the upload prompt. Python modules written for Heroku are read for name, version and description only, they cannot run on the speaker.

## How it differs from the upstream project

The upstream repository, [chelaxian/Yandex-Station-Telegram-Control-Bot](https://github.com/chelaxian/Yandex-Station-Telegram-Control-Bot), keeps the original bot 2.7 in the `alfa` branch and ships a different design in `main`. This repository is a fork with a separate Rust bot.

| | **Rust Yandex Remote** | Upstream `main` (LUNA remake) |
| --- | --- | --- |
| Where the bot runs | The speaker, or a PC over adb | A PC or server that must stay on |
| Runtime on that machine | None, one static binary | Python 3.10+, ADB, ffmpeg, espeak-ng |
| Telegram library | grammers (Rust MTProto) | aiogram |
| Speaker models checked | Station Mini 2 | Mini 3 Pro, Station 2, Lite 2 (experimental) |
| Licence file | Not set yet | None in the repository root |

The second column is taken from the upstream README at the time of writing. It describes a different product with a different goal, not a competitor.

## Under the hood

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/arch-dark.en.svg">
  <img alt="Telegram, the ztg bridge, the zbot panel, zstation helpers and the speaker, with zstate holding the settings" src="docs/assets/arch-light.en.svg">
</picture>

- **Four crates in one Cargo workspace:** `zstate` (config, access, roles, modules), `zstation` (shell, audio, LED, system), `ztg` (MTProto bridge), `zbot` (the binary).
- **No `unsafe` in our code** (`#![forbid(unsafe_code)]`), one `tokio` thread, release profile `opt-level = "z"`, fat LTO, `panic = "abort"`, stripped.
- **Menus are data.** The tests compare rendered menus and file formats with fixtures taken from the Python version, so the two stay byte-compatible where it matters.
- **191 tests**, run by `cargo test --workspace`. Clippy runs clean.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/size-history-dark.en.svg">
  <img alt="Size of the aarch64 release binary by version against the 8 MB budget" src="docs/assets/size-history-light.en.svg">
</picture>

### Build from source

```sh
cd resources/source/bot-rs
cargo test --workspace
cargo build --release -p zbot -Zbuild-std=std,panic_abort --target aarch64-unknown-linux-musl
```

The cross build needs `rust-src`, `RUSTC_BOOTSTRAP=1` for `-Zbuild-std`, and zig as the linker; the wrappers are in `resources/source/build` and the full steps in [RECIPE-rust-build.md](resources/source/build/RECIPE-rust-build.md) (in Russian). Put the binary at `resources/bot/zbot-aarch64` to run the installer from a checkout.

## Status

Developed and checked on one Station Mini 2. Other models are untested. In 1.0.2 the volume method switch and the per-module rights are tested in code but not yet confirmed on the speaker.

## Star History

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=bigfloppa9/RustYandexRemote&type=Date&theme=dark">
  <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=bigfloppa9/RustYandexRemote&type=Date">
</picture>

## Credits and licence

This repository is a fork of [chelaxian/Yandex-Station-Telegram-Control-Bot](https://github.com/chelaxian/Yandex-Station-Telegram-Control-Bot), whose `alfa` branch preserves the original bot 2.7 by **@q_cold_city** and **@mipight**. The Rust code here is a port of that bot, written from scratch. The Telegram route logic follows [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) (MIT).

**No licence is set yet.** The original author has not given permission to relicense, so this repository does not claim one. [NOTICE](NOTICE.md) has the details.
