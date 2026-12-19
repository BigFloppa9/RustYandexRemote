//! Telegram HTML cards. Device responses stay data and never become raw JSON in chat.
use chrono::TimeZone;
use serde_json::Value;

pub fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Python-compatible display of a JSON value used inside a card.
pub fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        other => other.to_string(),
    }
}

pub fn safe(value: &str, limit: usize) -> String {
    let mut chars = value.chars();
    let head: String = chars.by_ref().take(limit).collect();
    let truncated = chars.next().is_some();
    escape(&(head + if truncated { "…" } else { "" }))
}

pub fn safe_value(value: &Value, limit: usize) -> String {
    safe(&text_of(value), limit)
}

pub fn card(title: &str, lines: &[String], station: Option<&str>) -> String {
    let mut result = vec![format!("<b>{}</b>", safe(title, 300))];
    if let Some(station) = station {
        result.push(format!("📍 {}", safe(station, 300)));
    }
    result.push(String::new());
    for line in lines {
        let used: usize = result.iter().map(|s| s.chars().count() + 1).sum();
        if used + line.chars().count() > 3800 {
            result.push("… Показаны первые записи.".into());
            break;
        }
        result.push(line.clone());
    }
    result.join("\n")
}

pub fn date(value: &Value, timezone: &str) -> String {
    let seconds = match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    };
    let (Some(seconds), Ok(zone)) = (seconds, timezone.parse::<chrono_tz::Tz>()) else {
        return "—".into();
    };
    if !seconds.is_finite() {
        return "—".into();
    }
    match zone.timestamp_opt(seconds.floor() as i64, 0).single() {
        Some(dt) => dt.format("%d.%m · %H:%M").to_string(),
        None => "—".into(),
    }
}

pub fn size(value: &Value) -> String {
    let number = match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    };
    match number {
        Some(n) if n >= 1_048_576.0 => format!("{:.1} МиБ", n / 1_048_576.0),
        Some(n) => format!("{:.1} КиБ", n / 1024.0),
        None => "—".into(),
    }
}

fn title_of(action: &str) -> Option<&'static str> {
    Some(match action {
        "status" => "📡 Статус станции",
        "volume" | "volume_get" => "🔉 Громкость",
        "health" => "🩺 Диагностика",
        "system" | "fastfetch" => "⚙️ Система",
        "network" => "🌐 Проверка связи",
        "plugins" => "📦 Пакеты",
        "media" | "media_get" => "🎵 Плеер",
        "sounds" => "🎛 Саундборд",
        "scripts" => "💻 Скрипты",
        "custom" => "✨ Мои функции",
        "modules" => "✨ Мои функции",
        "module_get" => "⚙️ Модуль",
        "module_run" => "▶️ Запуск модуля",
        "module_example" => "📝 Пример модуля",
        "voice_triggers" => "🎙 Голосовые триггеры",
        "firmware" => "📦 Образы",
        "history" => "📜 История действий",
        "dialogs" => "💬 Диалоги",
        "suggestions" => "💡 Предложения",
        "timers" => "⏰ Ваши таймеры",
        "microphones" => "🎙 Микрофоны",
        "audio_jobs" => "🎧 Воспроизведение",
        "capabilities" => "🔎 Возможности станции",
        "clock" | "clock_get" => "🕒 Часы",
        "screen" => "🖥 Экран",
        "led" => "🌈 Подсветка",
        "theme" => "🔔 Звуковая тема",
        "theme_flags" => "🔔 Настройки темы",
        "stop" => "⏹ Остановка звука",
        "cleanup" => "🧹 Очистка",
        "discover" => "🔎 Поиск станций",
        "shell" => "💻 Терминал",
        "run_script" => "💻 Выполнение скрипта",
        "restore" => "📥 Восстановление",
        "restore_legacy" => "📥 Импорт бэкапа 2.7",
        "sound_add" => "🎵 Звук сохранён",
        "upload_script" => "📥 Скрипт загружен",
        "sound_delete" => "🗑 Удаление звука",
        "script_delete" => "🗑 Удаление скрипта",
        "custom_add" => "✨ Функция сохранена",
        "timer" => "⏱ Таймер установлен",
        "alarm" => "⏰ Будильник установлен",
        "cancel_timer" => "⏹ Отмена таймера",
        "ask" => "💬 Ответ помощника",
        "suggest" => "💡 Предложение",
        "legacy_history" => "🗂 Прежняя история",
        _ => return None,
    })
}

fn state_label(key: &str) -> Option<&'static str> {
    Some(match key {
        "ok" => "✅ Готово",
        "accepted" => "⏳ Принято, ожидаем результат",
        "queued" => "⏳ В очереди",
        "playing" => "▶️ Воспроизводится",
        "succeeded" => "✅ Завершено",
        "failed" => "❌ Ошибка",
        "cancelled" => "⏹ Отменено",
        "interrupted" => "⚠️ Прервано",
        "unknown" => "❔ Результат неизвестен",
        "pending" => "⏳ Ожидает",
        "sent" => "✅ Доставлено",
        "complete" => "✅ Удалён",
        _ => return None,
    })
}

fn state(value: Option<&Value>, fallback: &str) -> String {
    value
        .and_then(Value::as_str)
        .and_then(state_label)
        .unwrap_or(fallback)
        .to_owned()
}

fn number_text(value: &Value) -> String {
    match value.as_f64() {
        Some(n) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{}", n as i64),
        Some(n) => format!("{n}"),
        None => text_of(value),
    }
}

fn module_title(entry: &Value) -> String {
    let title = entry
        .get("title")
        .and_then(Value::as_str)
        .or_else(|| entry.get("id").and_then(Value::as_str))
        .unwrap_or("Модуль");
    let version = entry
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if version.is_empty() {
        title.into()
    } else {
        format!("{title} v{version}")
    }
}

pub fn module_list_lines(value: &Value) -> Vec<String> {
    let voice = if value.get("voice_enabled").and_then(Value::as_bool) == Some(true) {
        "ВКЛЮЧЕНЫ"
    } else {
        "ВЫКЛЮЧЕНЫ"
    };
    let mut lines = vec![
        format!("🎙 <b>Голосовые триггеры:</b> {voice}"),
        String::new(),
        "Модулю можно назначить слово: после «Алиса, …» колонка записывает распознанную фразу, и если она целиком совпала со словом, включённый модуль запускается сам. По умолчанию выключено.".into(),
    ];
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if items.is_empty() {
        lines.push(String::new());
        lines.push("Пользовательских модулей пока нет. Загрузите .sh с метаданными # meta и # cfg.".into());
        return lines;
    }
    lines.push(String::new());
    lines.push("<b>Модули</b>".into());
    for entry in items.into_iter().take(15) {
        let status = if entry.get("enabled").and_then(Value::as_bool) == Some(true) {
            "🟢"
        } else {
            "⚪"
        };
        let title = safe(&module_title(&entry), 300);
        let words = entry
            .get("voice")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "—".into());
        lines.push(format!("{status} <b>{title}</b> · 🎙 {}", safe(&words, 120)));
    }
    lines
}

pub fn module_detail_lines(entry: &Value) -> Vec<String> {
    let status = if entry.get("enabled").and_then(Value::as_bool) == Some(true) {
        "🟢 Модуль включён"
    } else {
        "⚪ Модуль выключен"
    };
    let mut lines = vec![
        status.into(),
        String::new(),
        "💻 <b>Команда:</b>".into(),
        format!(
            "<pre>{}</pre>",
            safe(entry.get("cmd").map(text_of).unwrap_or_else(|| "—".into()).as_str(), 500)
        ),
    ];
    let words = entry
        .get("voice")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "(не заданы)".into());
    lines.push(format!("🎙 <b>Слова-триггеры:</b> <code>{}</code>", safe(&words, 300)));
    let silence = entry.get("silence").and_then(Value::as_bool) == Some(true);
    lines.push(format!(
        "🔇 <b>Глушить колонку при голосовом запуске:</b> {}",
        if silence {
            "да (ответ Алисы не прозвучит)"
        } else {
            "нет"
        }
    ));
    let confirm = entry.get("confirm").and_then(Value::as_bool) == Some(true);
    lines.push(format!(
        "❓ <b>Спрашивать перед запуском кнопкой:</b> {}",
        if confirm { "да" } else { "нет" }
    ));
    let mark = |key: &str| if entry.get(key).and_then(Value::as_bool) == Some(true) { "✅" } else { "⛔" };
    lines.push(format!(
        "🔐 <b>Запуск разрешён:</b> владелец, оператор {}, просмотр {}",
        mark("run_operator"),
        mark("run_viewer")
    ));
    if let Some(desc) = entry.get("desc").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        lines.push(String::new());
        lines.push(safe(desc, 400));
    }
    if let Some(cfg) = entry.get("cfg").and_then(Value::as_array).filter(|a| !a.is_empty()) {
        let names = cfg
            .iter()
            .filter_map(|item| item.get("key").and_then(Value::as_str))
            .map(|k| format!("<code>{}</code>", safe(k, 80)))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("🧩 <b>Конфиг:</b> {names}"));
    }
    lines
}

pub fn module_cfg_lines(entry: &Value) -> Vec<String> {
    let mut lines = vec![
        "Нажмите на параметр, чтобы изменить. Скрипт получает значения переменных <code>CFG_&lt;ИМЯ&gt;</code>; bool приходит как 1 или 0.".into(),
        String::new(),
    ];
    let cfg = entry
        .get("cfg")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for item in cfg {
        let key = item.get("key").and_then(Value::as_str).unwrap_or("?");
        let shown = item
            .get("shown")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("пусто");
        let default = item.get("default").and_then(Value::as_str).unwrap_or("");
        let doc = item
            .get("doc")
            .and_then(Value::as_str)
            .or_else(|| item.get("key").and_then(Value::as_str))
            .unwrap_or("?");
        lines.push(format!("☐ <code>{}</code> · {}", safe(key, 80), safe(doc, 120)));
        if shown == "пусто" && !default.is_empty() {
            lines.push(format!("Сейчас: <code>{}</code> (по умолчанию)", safe(default, 120)));
        } else {
            lines.push(format!("Сейчас: <code>{}</code>", safe(shown, 120)));
        }
        lines.push(String::new());
    }
    if lines.len() <= 3 {
        lines.push("У этого модуля нет настраиваемых параметров.".into());
    }
    lines
}

pub fn result_card(action: &str, value: &Value, station: Option<&str>, timezone: &str) -> String {
    let title = title_of(action).unwrap_or("✅ Результат действия");
    let mut lines: Vec<String> = Vec::new();
    match value {
        Value::String(_) if matches!(action, "theme" | "theme_flags") => {
            lines = vec![
                "✅ Настройки звуковой темы сохранены.".into(),
                "Выберите тему, прослушайте её или измените переключатели ниже.".into(),
            ];
        }
        Value::Object(_) if action == "modules" => {
            return card(
                title_of(action).unwrap_or("✨ Мои функции"),
                &module_list_lines(value),
                station,
            );
        }
        Value::Object(_) if action == "module_get" => {
            return card(
                &format!("⚙️ {}", module_title(value)),
                &module_detail_lines(value),
                station,
            );
        }
        Value::String(text) if matches!(
            action,
            "module_run"
                | "module_perm_toggle"
                | "module_enable"
                | "module_cfg_reset"
                | "module_cfg_set"
                | "module_cfg_toggle"
                | "module_voice_set"
                | "module_cmd_set"
                | "module_silence_toggle"
                | "module_confirm_toggle"
                | "voice_triggers"
                | "module_delete"
        ) => {
            lines = vec![safe(text, 2000)];
        }
        Value::Object(_) if matches!(
            action,
            "module_run"
                | "module_perm_toggle"
                | "module_enable"
                | "module_cfg_reset"
                | "module_cfg_set"
                | "module_cfg_toggle"
                | "module_voice_set"
                | "module_cmd_set"
                | "module_silence_toggle"
                | "module_confirm_toggle"
        ) => {
            return card(
                &format!("⚙️ {}", module_title(value)),
                &module_detail_lines(value),
                station,
            );
        }
        Value::String(text) => lines = vec![safe(text, 2000)],
        Value::Object(map) if matches!(action, "volume" | "volume_get") => {
            match map.get("percent").and_then(Value::as_f64) {
                Some(percent) if (0.0..=100.0).contains(&percent) => {
                    let filled = (percent / 10.0).round() as usize;
                    lines = vec![
                        format!("<b>{}%</b>", number_text(&Value::from(percent))),
                        format!("{}{}", "🟦".repeat(filled), "▫️".repeat(10 - filled)),
                        "Выберите комфортную громкость кнопками ниже.".into(),
                    ];
                }
                _ => lines = vec!["⚠️ Станция не сообщила текущую громкость.".into()],
            }
        }
        Value::Object(map) if action == "status" => {
            let online = map.get("online").and_then(Value::as_bool).unwrap_or(false);
            lines = vec![
                if online {
                    "🟢 На связи".into()
                } else {
                    "🔴 Не отвечает".into()
                },
                format!(
                    "Управление доступно через LUNA · runtime <b>{}</b>",
                    map.get("runtime_version")
                        .map(|v| safe_value(v, 300))
                        .unwrap_or_else(|| "неизвестен".into())
                ),
            ];
        }
        Value::Object(map) if matches!(action, "health" | "system" | "fastfetch") => {
            if let Some(sensors) = map.get("sensors").and_then(Value::as_array) {
                for sensor in sensors {
                    let kind = sensor.get("kind").and_then(Value::as_str).unwrap_or("");
                    let label = match kind {
                        "temperature" => "🌡 Температура",
                        "ambient_light" => "💡 Освещённость",
                        _ => "📊 Датчик",
                    };
                    let raw_unit = sensor.get("unit").and_then(Value::as_str).unwrap_or("");
                    let unit = match raw_unit {
                        "celsius" => "°C",
                        "lux" => "лк",
                        other => other,
                    };
                    let number = match sensor.get("value") {
                        Some(Value::Null) | None => "нет данных".to_owned(),
                        Some(v) => text_of(v),
                    };
                    lines.push(format!(
                        "{label}: <b>{} {}</b>",
                        safe(&number, 300),
                        safe(unit, 300)
                    ));
                }
            }
            if let Some(uptime) = map.get("uptime").and_then(Value::as_str) {
                if let Some(seconds) = uptime
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<f64>().ok())
                {
                    let s = seconds as i64;
                    lines.push(format!(
                        "⏱ Работает: <b>{} дн. {} ч. {} мин.</b>",
                        s / 86400,
                        s / 3600 % 24,
                        s / 60 % 60
                    ));
                }
            }
            if let Some(memory) = map.get("memory").and_then(Value::as_str) {
                let field = |name: &str| {
                    memory.lines().find_map(|l| {
                        let rest = l.strip_prefix(name)?.strip_prefix(':')?;
                        rest.split_whitespace().next()?.parse::<i64>().ok()
                    })
                };
                let total = field("MemTotal").unwrap_or(0);
                if total > 0 {
                    let free = field("MemAvailable")
                        .or_else(|| field("MemFree"))
                        .unwrap_or(0);
                    lines.push(format!(
                        "🧠 RAM: <b>{:.0} / {:.0} МиБ</b>",
                        (total - free) as f64 / 1024.0,
                        total as f64 / 1024.0
                    ));
                }
            }
            for (key, label) in [
                ("uptime_seconds", "⏱ Время работы, с"),
                ("load", "⚡ Нагрузка CPU (1/5/15 мин)"),
                ("loadavg", "⚡ Нагрузка CPU"),
                ("wireless", "📶 Wi-Fi"),
            ] {
                if let Some(item) = map.get(key) {
                    let rendered = match item {
                        Value::Object(o) => o
                            .iter()
                            .take(6)
                            .map(|(k, v)| format!("{k}: {}", text_of(v)))
                            .collect::<Vec<_>>()
                            .join(" · "),
                        Value::String(s) if key == "load" => {
                            s.split_whitespace().take(3).collect::<Vec<_>>().join(" / ")
                        }
                        other => text_of(other),
                    };
                    lines.push(format!("{label}: {}", safe(&rendered, 450)));
                }
            }
            if let Some(network) = map.get("network").and_then(Value::as_str) {
                if let Some(fields) = network
                    .lines()
                    .filter(|l| l.contains(':'))
                    .map(|l| l.split_whitespace().collect::<Vec<_>>())
                    .next()
                {
                    if fields.len() >= 4 {
                        lines.push(format!(
                            "📶 Wi-Fi: <b>{} dBm</b>",
                            safe(fields[3].trim_end_matches('.'), 300)
                        ));
                    }
                }
            }
        }
        Value::Object(map) if action == "network" => {
            lines = vec![
                "🟢 Связь со станцией установлена".into(),
                format!(
                    "⚡ Задержка: <b>{} мс</b>",
                    map.get("luna_rtt_ms")
                        .map(|v| safe_value(v, 300))
                        .unwrap_or_else(|| "—".into())
                ),
            ];
        }
        Value::Object(map) if matches!(action, "media" | "media_get") => {
            let providers = map.get("providers").is_some_and(|p| {
                !matches!(p, Value::Null | Value::Bool(false))
                    && p.as_array().is_none_or(|a| !a.is_empty())
            });
            lines = if providers {
                vec![
                    "🎵 Музыкальный провайдер подключён".into(),
                    format!(
                        "Выбран: {}",
                        map.get("selected")
                            .filter(|v| !v.is_null() && v.as_str() != Some(""))
                            .map(|v| safe_value(v, 300))
                            .unwrap_or_else(|| "не выбран".into())
                    ),
                ]
            } else {
                vec![
                    "Плеер пока не подключён.".into(),
                    "Для управления музыкой нужен настроенный медиапровайдер LUNA.".into(),
                    "Звуки и голосовые доступны в разделе «Саундборд».".into(),
                ]
            };
            if map.get("status").and_then(Value::as_str) == Some("accepted") {
                lines = vec!["⏳ Команда передана плееру. Выполнение ещё не подтверждено.".into()];
            }
        }
        Value::Object(map)
            if matches!(action, "shell" | "run_script" | "custom")
                && map.contains_key("exit_code") =>
        {
            let code = &map["exit_code"];
            let ok = code.as_i64() == Some(0);
            lines.push(format!(
                "{} Код завершения: <b>{}</b>",
                if ok { "✅" } else { "⚠️" },
                safe_value(code, 300)
            ));
            if map
                .get("timed_out")
                .is_some_and(|v| v.as_bool().unwrap_or(!v.is_null()))
            {
                lines.push("⌛ Превышено время выполнения".into());
            }
            for (key, label) in [("stdout", "Вывод"), ("stderr", "Ошибки")] {
                if let Some(text) = map
                    .get(key)
                    .filter(|v| !v.is_null() && v.as_str() != Some(""))
                {
                    lines.push(format!(
                        "<b>{label}</b>\n<pre>{}</pre>",
                        safe_value(text, 650)
                    ));
                }
            }
        }
        Value::Array(entries) => {
            if entries.is_empty() {
                lines.push(
                    match action {
                        "plugins" => "Пакеты пока не установлены.",
                        "sounds" => "Звуков пока нет. Добавьте первый аудиофайл кнопкой ниже.",
                        "scripts" => "Скриптов пока нет. Загрузите файл .sh.",
                        "custom" => "Пользовательских функций пока нет.",
                        "firmware" => "Сохранённых образов пока нет.",
                        "history" => "Вы ещё не выполняли действий.",
                        "dialogs" => "Диалогов пока нет. Задайте первый вопрос.",
                        "timers" => "Активных таймеров нет.",
                        "suggestions" => "Предложений пока нет.",
                        "audio_jobs" => "Аудиозаданий пока нет.",
                        _ => "Записей пока нет.",
                    }
                    .to_owned(),
                );
            }
            for entry in entries.iter().take(15) {
                let Some(entry) = entry.as_object() else {
                    lines.push(format!("• {}", safe_value(entry, 300)));
                    continue;
                };
                let get = |key: &str| entry.get(key).unwrap_or(&Value::Null);
                lines.push(match action {
                    "sounds" | "scripts" | "firmware" | "custom" => format!(
                        "{} <b>{}</b> · {}",
                        if action == "sounds" { "🎵" } else { "📄" },
                        entry
                            .get("name")
                            .map(|v| safe_value(v, 300))
                            .unwrap_or_else(|| "Файл".into()),
                        size(entry.get("bytes").unwrap_or(&Value::from(0)))
                    ),
                    "plugins" => format!(
                        "{} <b>{}</b> · {}",
                        if get("running").as_bool() == Some(true) {
                            "🟢"
                        } else {
                            "⚪"
                        },
                        entry
                            .get("id")
                            .map(|v| safe_value(v, 300))
                            .unwrap_or_else(|| "Пакет".into()),
                        if get("enabled").as_bool() == Some(true) {
                            "включён"
                        } else {
                            "выключен"
                        }
                    ),
                    "history" => {
                        let key = get("action").as_str().unwrap_or("");
                        let name = title_of(key).map(str::to_owned).unwrap_or_else(|| {
                            if key.is_empty() {
                                "Действие".into()
                            } else {
                                key.to_owned()
                            }
                        });
                        format!(
                            "{} · {}\n<i>{}</i>",
                            safe(&name, 300),
                            state(entry.get("status"), "❔"),
                            date(get("created"), timezone)
                        )
                    }
                    "dialogs" => format!(
                        "💬 <b>{}</b>\n{}\n<i>{}</i>",
                        safe_value(get("question"), 180),
                        safe_value(get("answer"), 500),
                        date(get("created"), timezone)
                    ),
                    "suggestions" => format!(
                        "💡 {}\n<i>{}</i>",
                        safe_value(get("text"), 400),
                        date(get("created"), timezone)
                    ),
                    "timers" => format!(
                        "⏰ <b>{}</b> · {}",
                        date(get("due"), timezone),
                        state(entry.get("status"), "❔")
                    ),
                    "audio_jobs" => format!(
                        "{} · временный файл: {}",
                        state(entry.get("state"), "❔"),
                        state(entry.get("cleanup"), "ожидает очистки")
                    ),
                    _ => format!(
                        "• {}",
                        entry
                            .get("name")
                            .filter(|v| !v.is_null() && v.as_str() != Some(""))
                            .or_else(|| entry
                                .get("id")
                                .filter(|v| !v.is_null() && v.as_str() != Some("")))
                            .map(|v| safe_value(v, 300))
                            .unwrap_or_else(|| "Запись".into())
                    ),
                });
            }
        }
        Value::Object(map) => {
            if let Some(sha) = map.get("sha256") {
                lines = vec![
                    format!(
                        "📄 <b>{}</b>",
                        map.get("name")
                            .map(|v| safe_value(v, 300))
                            .unwrap_or_else(|| "Файл".into())
                    ),
                    format!(
                        "Размер: {}",
                        size(
                            map.get("bytes")
                                .or_else(|| map.get("size"))
                                .unwrap_or(&Value::from(0))
                        )
                    ),
                    format!("🔐 SHA-256\n<code>{}</code>", safe_value(sha, 300)),
                ];
            } else if let Some(job_state) = map.get("state") {
                lines = vec![state(Some(job_state), "⏳ Результат уточняется")];
                if let Some(station_volume) = map
                    .get("station_volume_percent")
                    .filter(|v| v.is_i64() || v.is_u64())
                {
                    lines.push(format!(
                        "🔉 Громкость станции: <b>{}%</b>",
                        number_text(station_volume)
                    ));
                    lines.push(format!(
                        "🎚 Уровень файла: <b>{}%</b>",
                        number_text(
                            map.get("playback_volume_percent")
                                .unwrap_or(&Value::from(0))
                        )
                    ));
                }
            } else if matches!(action, "clock" | "clock_get") {
                lines = vec![
                    if map.get("available").and_then(Value::as_bool) == Some(true) {
                        "🕒 Экран доступен".into()
                    } else {
                        "У станции нет доступного экрана.".into()
                    },
                    "Выберите пресет, яркость или введите своё время.".into(),
                ];
            } else if action == "capabilities" {
                lines = vec![
                    "Возможности определяются подключённой станцией.".into(),
                    format!(
                        "📍 Модель: <code>{}</code>",
                        map.get("model")
                            .map(|v| safe_value(v, 300))
                            .unwrap_or_else(|| "None".into())
                    ),
                    format!(
                        "🌈 Светодиоды: кольцо {}, логотип {}",
                        map.get("ring_count")
                            .map(|v| safe_value(v, 300))
                            .unwrap_or_else(|| "0".into()),
                        map.get("logo_count")
                            .map(|v| safe_value(v, 300))
                            .unwrap_or_else(|| "0".into())
                    ),
                ];
            } else if action == "discover" {
                let candidates = map
                    .get("adb_candidates")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                lines = vec![format!(
                    "🔎 Найдено кандидатов: <b>{}</b>",
                    candidates.len()
                )];
                lines.extend(
                    candidates
                        .iter()
                        .take(10)
                        .map(|x| format!("• {}", safe_value(x, 300))),
                );
                lines.push("Подключение и модель нужно проверить перед добавлением.".into());
            } else if action == "stop" {
                lines = vec!["⏹ Запрос остановки отправлен. Текущий результат доступен в списке воспроизведения.".into()];
            } else if action == "cleanup" {
                lines = vec![
                    format!(
                        "🧹 Удалено временных файлов: <b>{}</b>",
                        map.get("temporary_files_removed")
                            .map(|v| safe_value(v, 300))
                            .unwrap_or_else(|| "0".into())
                    ),
                    "Ваши звуки, скрипты и настройки сохранены.".into(),
                ];
            } else if action == "upload_script"
                && map.get("installed").and_then(Value::as_bool) == Some(true)
            {
                lines = vec!["✅ Скрипт загружен и зарегистрирован как модуль.".into()];
                if let Some(v) = map.get("updated_from").and_then(Value::as_str) {
                    lines.push(format!("Предыдущая версия: <code>{}</code>", safe(v, 120)));
                }
                if let Some(v) = map.get("module_id").and_then(Value::as_str) {
                    lines.push(format!("ID модуля: <code>{}</code>", safe(v, 120)));
                }
            } else {
                lines = vec!["✅ Запрос обработан.".into()];
            }
        }
        _ => lines = vec!["✅ Готово.".into()],
    }
    if lines.is_empty() {
        lines.push("Данные пока недоступны.".into());
    }
    card(title, &lines, station)
}
