<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-dark.svg">
    <img alt="Rust Yandex Remote: управление Яндекс Станцией Мини 2 через Telegram, один статический бинарник, который работает на самой колонке" src="docs/assets/hero-light.svg">
  </picture>
</p>

[English](README.md) · **Русский**

> Python-версии этого бота нужно около 44 МБ флеша и 60–75 МБ ОЗУ, а на колонке свободно 15,9 МБ флеша и около 115 МБ ОЗУ.
> Этот перенос — один статический бинарник `aarch64` на 3,97 МБ: бот живёт на самой колонке, компьютер можно выключить.

**[Журнал изменений](CHANGELOG.ru.md)** · **[Замеры](docs/ru/BENCHMARK.md)** · **[Свои модули](docs/ru/MODULES.md)** · **[Уведомление](NOTICE.md)**

## Реальные цифры

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/bench-device-dark.svg">
  <img alt="Флеш и ОЗУ Python-стека бота и бинарника Rust на Яндекс Станции Мини 2" src="docs/assets/bench-device-light.svg">
</picture>

Цифры флеша и ОЗУ записаны на настоящей Мини 2 во время переноса. Расход ОЗУ у Rust взят с версии 0.5.0 и на текущем релизе не повторялся. В [замерах](docs/ru/BENCHMARK.md) написано, что именно измерено, где и как. Подписи на самих графиках английские: они общие для обоих README.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/bench-startup-dark.svg">
  <img alt="Время запуска zbot и Python со стеком Telegram, логарифмическая шкала" src="docs/assets/bench-startup-light.svg">
</picture>

График запуска снят на x86_64 в песочнице, а не на колонке. Он показывает цену загрузки стека Telegram, а не вход в Telegram. Повторить: `python3 scripts/bench.py`.

## Что умеет

Одна панель на пользователя: бот правит одно сообщение, а не засыпает чат, и убирает набранные вами команды.

- **Звук:** громкость, саундборд и мемы, звуковые темы, «Сказать вслух», голосовые на колонку, прослушка комнаты, сирена, фейковый бан.
- **Плеер и музыка** текстовыми запросами к Алисе (`maind --cli`).
- **Экран и свет:** часы на дисплее, RGB-подсветка, таймер и будильник.
- **Система:** диагностика железа, память и диск, проверка сети, очистка кэша, перезагрузка, терминал и загрузка скриптов.
- **История диалогов** из журналов колонки.
- **Мои функции:** ваши скрипты как модули с названием, версией, словами для голоса, конфигом и правами на каждый модуль. Фраза после «Алиса, …» может запускать модуль. См. [Свои модули](docs/ru/MODULES.md).
- **Доступ:** владелец, админы и пользователи с переключаемыми правами; приглашение по `@username` или ID.
- **Пути в Telegram:** напрямую, через ваш прокси, Cloudflare Worker или WebSocket, за локальным SOCKS5-мостом с автоматическим переключением и восстановлением.

## Быстрый старт

Нужны токен бота от [@BotFather](https://t.me/BotFather), ваш числовой ID в Telegram и Станция Мини 2, у которой уже открыт adb по сети (порт 5555, root). Установщик колонку не разблокирует и не прошивает.

1. Скачайте архив из [Releases](https://github.com/bigfloppa9/RustYandexRemote/releases) и распакуйте.
2. Запустите `install.bat` (Windows) или `./install.sh` (Linux и macOS, нужны `python3` и `adb`).
3. Выберите, где работать боту:
   - **1, на колонке.** Колонка находится в сети, копируется один бинарник, после этого компьютер не нужен.
   - **2, связь с ПК.** Бот работает на Windows или Linux x64 и управляет колонкой по adb. Для голосовых и «Добавить звук» на компьютере нужен `ffmpeg`.
4. Установщик предложит перезагрузить колонку, дождётся её и напечатает `Готово: Bot online as @…`.

`ChangeBotToken` меняет токен и владельца, `uninstall` удаляет бота. Если на колонке ещё стоит старый Python-бот, установщик может перенести его настройки.

В архиве релиза на этой странице нет пакета звуков: звуки взяты из исходного проекта и лицензии не имеют, см. [NOTICE](NOTICE.md). Если звуков нет, установщик их пропускает.

## Модуль в одном файле

Скрипт становится модулем, когда у него есть шапка. Бот читает её при загрузке файла.

```sh
#!/bin/sh
# meta name: Перезагрузка роутера
# meta version: 1.0.0
# meta developer: @you
# meta words: перезагрузи роутер
# cfg ROUTER_IP | text | 192.168.0.1 | Адрес роутера
# cfg FAST | bool | no | Без подтверждения
```

Название и версия видны в карточке модуля, слова становятся голосовыми триггерами, а каждая строка `# cfg` превращается в настройку, которую вы меняете в меню. Скрипт получает её как `CFG_ROUTER_IP`. Готовый шаблон бот присылает по ссылке в подсказке загрузки. Модули Heroku на Python читаются только ради названия, версии и описания: на колонке они не запустятся.

## Чем отличается от исходного проекта

Исходный репозиторий, [chelaxian/Yandex-Station-Telegram-Control-Bot](https://github.com/chelaxian/Yandex-Station-Telegram-Control-Bot), хранит оригинальный бот 2.7 в ветке `alfa`, а в `main` лежит другая архитектура. Этот репозиторий — форк с отдельным ботом на Rust.

| | **Rust Yandex Remote** | Исходный `main` (LUNA remake) |
| --- | --- | --- |
| Где работает бот | На колонке или на ПК по adb | На ПК или сервере, который должен быть включён |
| Среда на этой машине | Нет, один статический бинарник | Python 3.10+, ADB, ffmpeg, espeak-ng |
| Библиотека Telegram | grammers (MTProto на Rust) | aiogram |
| Проверенные колонки | Станция Мини 2 | Мини 3 Про, Станция 2, Лайт 2 (экспериментально) |
| Файл лицензии | Пока не задан | В корне репозитория нет |

Правая колонка взята из README исходного проекта на момент написания. Это другой продукт с другой целью, а не соперник.

## Устройство

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/arch-dark.svg">
  <img alt="Telegram, мост ztg, панель zbot, помощники zstation и колонка; настройки хранит zstate" src="docs/assets/arch-light.svg">
</picture>

- **Четыре крейта в одном Cargo workspace:** `zstate` (конфиг, доступ, роли, модули), `zstation` (оболочка, звук, светодиоды, система), `ztg` (мост MTProto), `zbot` (сам бинарник).
- **Без `unsafe` в нашем коде** (`#![forbid(unsafe_code)]`), один поток `tokio`, профиль релиза `opt-level = "z"`, полный LTO, `panic = "abort"`, strip.
- **Меню описаны данными.** Тесты сверяют готовые меню и форматы файлов с эталонами от Python-версии, поэтому совместимость там, где она важна, держится на проверках.
- **191 тест**, запуск `cargo test --workspace`. Clippy без замечаний.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/size-history-dark.svg">
  <img alt="Размер релизного бинарника aarch64 по версиям и бюджет 8 МБ" src="docs/assets/size-history-light.svg">
</picture>

### Сборка из исходников

```sh
cd resources/source/bot-rs
cargo test --workspace
cargo build --release -p zbot -Zbuild-std=std,panic_abort --target aarch64-unknown-linux-musl
```

Для кросс-сборки нужны `rust-src`, `RUSTC_BOOTSTRAP=1` для `-Zbuild-std` и zig в роли компоновщика; обёртки лежат в `resources/source/build`, полный порядок в [RECIPE-rust-build.md](resources/source/build/RECIPE-rust-build.md). Чтобы запустить установщик из клона, положите бинарник в `resources/bot/zbot-aarch64`.

## Состояние

Разработан и проверен на одной Станции Мини 2, другие модели не проверялись. В 1.0.2 переключатель метода громкости и права по модулям проверены тестами, но на колонке ещё не подтверждены.

## История звёзд

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=bigfloppa9/RustYandexRemote&type=Date&theme=dark">
  <img alt="График звёзд" src="https://api.star-history.com/svg?repos=bigfloppa9/RustYandexRemote&type=Date">
</picture>

## Авторы и лицензия

Репозиторий — форк [chelaxian/Yandex-Station-Telegram-Control-Bot](https://github.com/chelaxian/Yandex-Station-Telegram-Control-Bot), в ветке `alfa` которого хранится оригинальный бот 2.7 авторов **@q_cold_city** и **@mipight**. Код на Rust здесь — перенос этого бота, написанный заново. Логика путей в Telegram следует [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) (MIT).

**Лицензия пока не задана.** Автор оригинала не давал разрешения на перелицензирование, поэтому репозиторий её не объявляет. Подробности в [NOTICE](NOTICE.md).
