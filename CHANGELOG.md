# Changelog

**English** · [Русский](CHANGELOG.ru.md)

Project: Rust Yandex Remote. Entries older than 1.0.0 exist only in Russian, see [CHANGELOG.ru.md](CHANGELOG.ru.md).

## 1.0.2

### Added
- Rights by module for **My functions**: a **Rights by module** button in the rights of each role. Every module has two rights, run and configure (card, config, words, command, deletion). If **My functions** is off for a role, it has no modules. Without a choice by the owner a module can be run and cannot be configured. An admin changes these rights only for users and only the ones the admin has. A deleted module loses its rights.
- A module a person may neither run nor configure is hidden from their list. With the right to run only, there is no settings button; with the right to configure only, the run button is locked.
- Volume: on the volume screen the owner gets a method switch. **Quiet** (as before) sets the value through amixer. **Native** sets the mixer to the speaker's own scale (steps of 5 %, values 49–255), as the yapanel web panel does. The bot reads the mixer back and, if it did not match, sets the volume quietly and says so. The switch is shown only if a check heard a sound: on the first visit after the bot starts, the volume moves one step, the ALSA playback is watched for a sound, and the old value is restored (if something is playing, the check waits). No sound means no button and a quiet volume. Quiet is the default.

### Changed
- One `/start` stays in the chat: the bot remembers it in `start_msgs.json` and removes the others. The earlier search for extras in the chat history did not work. Telegram does not let a bot delete user messages older than 48 hours.
- The module template has no comments; the explanation about the header and config arrives in the chat as a separate message. The template gained an example network request through `wget`.

## 1.0.1

### Added
- **My functions** modules read the header of the uploaded file (`.sh`, `.py`): name, version, author, description, voice words, mute and confirmation. The `# meta …` lines use the same names as Heroku modules; for a Python module `__version__`, `strings["name"]` and the class docstring are read too. The name and version show on the module card and in the preview after the upload.
- Module config, like `.cfg` in Heroku: lines `# cfg KEY | type | default | description` (types `bool`, `int`, `text`, `secret`) become a **Module config** section. Values are changed in the menu, secrets are hidden, and the script receives them as `CFG_<KEY>`.
- Uploading a file with the same name again updates the module and keeps its enabled state, words, mute, confirmation and config values.
- The upload prompt has a link: the bot sends the module template `module_example.sh` to the chat. The same button sits under the prompt.

### Changed
- Heroku modules are added switched off with a note: they cannot run on the speaker, only the name, version and description are read.
- The archive name is written with dots (`RustYandexRemote-1.0.1`).

## 1.0.0

The port of the Python version's features is complete. Left out are only things the Station Mini 2 does not have or the owner excluded (WARP, camera, calls, firmware, some screen effects).

### Fixed
- Installer in `cmd.exe`: the choice window printed visible colour codes. Console colour support is enabled before the first output and switched off if the console lacks it; the colours are bright so they read in the `cmd.exe` palette.

### Added
- A second install mode, as in the original: **PC link**. The bot runs on a computer (Windows x64 or Linux x64) and controls the speaker over adb; scripts and sounds stay on the speaker. The installer asks where the bot runs: 1 on the speaker (the speaker is searched for in the network, and the address is typed by hand if not found) or 2 PC link. The bot on the computer reconnects to the speaker after a reboot or a network change. In this mode the walkie-talkie and **Add sound** transcode audio on the computer, so `ffmpeg` is needed there (next to the bot or in `PATH`). The installer creates `start`/`stop` that restart the bot and, if you want, autostart at login.
- `ChangeBotToken` changes the token and the owner for the PC bot too (`--pc`).
- In PC link mode the installer stops the bot on the speaker (with your consent) so that two bots do not use one token.
