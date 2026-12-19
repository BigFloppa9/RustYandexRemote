# Notice / Уведомление

**English** · [Русский](#русский)

## English

### Origin

This repository is a fork of [chelaxian/Yandex-Station-Telegram-Control-Bot](https://github.com/chelaxian/Yandex-Station-Telegram-Control-Bot). Its `alfa` branch preserves the original Telegram control bot 2.7 by **@q_cold_city** and **@mipight**. The upstream repository states that it gives no permission to relicense third-party code or sound material.

### What is in this repository

- The Rust bot (`resources/source/bot-rs`), the installer, the build wrappers and the charts. The Rust code is written from scratch, but it is a port: the logic, menu texts, button names and file formats follow the Python bot and are checked against fixtures taken from it. That may make it a derivative work, which is one more reason no licence is claimed.

### What is deliberately not here

- **The sound pack.** The sounds come from the original project and include recordings of third parties. They have no licence, so release archives built from this repository leave them out and the installer skips them. Put your own `.wav` files into `resources/sounds` if you want a sound board.
- **Binaries in git.** Binaries are attached to releases, not committed.

### Licence

No licence is set. Until the authors of the original bot answer, adding one here would claim a right nobody has granted. If you are one of the authors and agree to a licence, open an issue.

### Third-party components

- [grammers](https://github.com/Lonami/grammers) (MIT OR Apache-2.0), with `grammers-mtsender` patched in `resources/source/bot-rs/vendor` so that a proxy given as an address does not need `/etc/resolv.conf`.
- The route logic follows [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) (MIT).
- Ideas for the speaker side come from [dimap/yapanel-web](https://github.com/dimap/yapanel-web); no code is copied.
- `adb` in release archives is Google's platform-tools (Apache-2.0).
- The other Rust dependencies are listed in `Cargo.lock` with their own licences.

This notice is not legal advice.

## Русский

### Происхождение

Репозиторий — форк [chelaxian/Yandex-Station-Telegram-Control-Bot](https://github.com/chelaxian/Yandex-Station-Telegram-Control-Bot). В его ветке `alfa` хранится оригинальный бот управления через Telegram 2.7 авторов **@q_cold_city** и **@mipight**. В исходном репозитории сказано, что разрешения перелицензировать чужой код и звуковые материалы нет.

### Что есть в репозитории

- Бот на Rust (`resources/source/bot-rs`), установщик, обёртки для сборки и графики. Код на Rust написан заново, но это перенос: логика, тексты меню, названия кнопок и форматы файлов следуют Python-боту и сверяются с эталонами от него. Это может считаться производным произведением, и это ещё одна причина не заявлять лицензию.

### Чего здесь нет намеренно

- **Пакета звуков.** Звуки взяты из исходного проекта и включают записи третьих лиц. Лицензии у них нет, поэтому архивы релизов из этого репозитория идут без них, а установщик их пропускает. Если нужен саундборд, положите свои `.wav` в `resources/sounds`.
- **Бинарников в git.** Бинарники прикладываются к релизам, в репозиторий не коммитятся.

### Лицензия

Лицензия не задана. Пока авторы оригинального бота не ответили, её добавление означало бы заявить право, которое никто не передавал. Если вы один из авторов и согласны на лицензию, откройте issue.

### Сторонние компоненты

- [grammers](https://github.com/Lonami/grammers) (MIT OR Apache-2.0); `grammers-mtsender` исправлен в `resources/source/bot-rs/vendor`, чтобы прокси, заданный адресом, не требовал `/etc/resolv.conf`.
- Логика путей следует [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) (MIT).
- Идеи по стороне колонки взяты из [dimap/yapanel-web](https://github.com/dimap/yapanel-web); код не копировался.
- `adb` в архивах релизов — platform-tools от Google (Apache-2.0).
- Остальные зависимости Rust перечислены в `Cargo.lock` со своими лицензиями.

Это уведомление не является юридической консультацией.
