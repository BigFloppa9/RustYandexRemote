������ **Yandex Station Telegram Control Bot 3.2.0**

Управление станциями из Telegram на архитектуре LUNA — теперь с полноценными **«Мои функции»** и голосовыми триггерами.

✨ **Что нового**
������ Модули из `.sh`: заголовки `# meta` / `# cfg`, конфиг `CFG_*`, карточки в боте, повторная загрузка **сохраняет** настройки.
������ Голосовые триггеры: «Алиса, …» → совпадение фразы запускает включённый модуль (можно глушить ответ колонки).
������ Пример: перезагрузка роутера TP-Link — `examples/scripts/router_reboot.sh`.
������ Rust-рантайм по-прежнему **опционален**; по умолчанию работает Python.

������ **Windows:** [installer.zip](https://github.com/chelaxian/Yandex-Station-Telegram-Control-Bot/releases/download/v3.2.0/stationbot-3.2.0-installer.zip) → **install.cmd**
������ **Linux:** [installer.tar.gz](https://github.com/chelaxian/Yandex-Station-Telegram-Control-Bot/releases/download/v3.2.0/stationbot-3.2.0-installer.tar.gz) → `bash ./install.sh`

������ [Релиз](https://github.com/chelaxian/Yandex-Station-Telegram-Control-Bot/releases/tag/v3.2.0) · [Код](https://github.com/chelaxian/Yandex-Station-Telegram-Control-Bot)

Основа Bot Control 2.7 — @q_cold_city, @mipight. Идеи модулей — сообщество RustYandexRemote.
