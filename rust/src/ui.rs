//! User-bound inline controls and short-lived, station-bound text prompts.
use crate::{
    errors::{BotError, BotResult},
    interactions::Interactions,
    presentation::{
        card, module_cfg_lines, module_detail_lines, module_list_lines, result_card, safe,
    },
    service::{Output, Service},
    store::Role,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

const BUTTON_TTL: Duration = Duration::from_secs(1800);
const INPUT_TTL: Duration = Duration::from_secs(600);
const MAX_BUTTONS: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Do,
    Page,
    Nav,
    Input,
    Confirm,
}

#[derive(Debug, Clone)]
pub struct Intent {
    pub user: i64,
    pub station: String,
    pub mode: Mode,
    pub action: String,
    pub args: Vec<String>,
    pub once: bool,
    pub expires: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Btn {
    pub text: String,
    pub data: String,
}

pub type Rows = Vec<Vec<Btn>>;

pub fn btn(text: &str, data: &str) -> Btn {
    Btn {
        text: text.into(),
        data: data.into(),
    }
}

/// Telegram inline keyboard JSON.
pub fn markup(rows: &Rows) -> Value {
    json!({"inline_keyboard": rows.iter().map(|row| row.iter()
        .map(|b| json!({"text": b.text, "callback_data": b.data})).collect::<Vec<_>>()).collect::<Vec<_>>()})
}

#[derive(Default)]
struct Buttons {
    order: VecDeque<String>,
    map: HashMap<String, Intent>,
}

#[derive(Default)]
pub struct Interface {
    buttons: Mutex<Buttons>,
    pending: Mutex<HashMap<i64, Intent>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Interface {
    pub fn button(
        &self,
        user: i64,
        station: &str,
        text: &str,
        action: &str,
        args: &[&str],
        mode: Mode,
    ) -> Btn {
        let once = !matches!(mode, Mode::Page | Mode::Nav);
        let now = Instant::now();
        let mut state = lock(&self.buttons);
        while let Some(front) = state.order.front().cloned() {
            match state.map.get(&front) {
                None => {
                    state.order.pop_front();
                }
                Some(intent) if intent.expires <= now || state.map.len() >= MAX_BUTTONS => {
                    state.order.pop_front();
                    state.map.remove(&front);
                }
                Some(_) => break,
            }
        }
        let token = uuid::Uuid::new_v4().simple().to_string()[..16].to_owned();
        state.map.insert(
            token.clone(),
            Intent {
                user,
                station: station.into(),
                mode,
                action: action.into(),
                args: args.iter().map(|s| (*s).to_owned()).collect(),
                once,
                expires: now + BUTTON_TTL,
            },
        );
        state.order.push_back(token.clone());
        Btn {
            text: text.into(),
            data: format!("u:{token}"),
        }
    }

    pub fn resolve(&self, token: &str, user: i64, station: &str) -> BotResult<Intent> {
        let mut state = lock(&self.buttons);
        let intent = match state.map.get(token) {
            Some(intent) if intent.expires > Instant::now() => intent.clone(),
            _ => {
                return Err(BotError::invalid(
                    "Кнопка устарела. Откройте новое меню: /menu",
                ))
            }
        };
        if intent.user != user {
            return Err(BotError::invalid(
                "Эта кнопка предназначена другому пользователю",
            ));
        }
        if intent.station != station {
            return Err(BotError::invalid(
                "Вы уже выбрали другую станцию. Откройте /menu",
            ));
        }
        if intent.once {
            state.map.remove(token);
        }
        Ok(intent)
    }

    pub fn prompt(&self, intent: &Intent) {
        lock(&self.pending).insert(
            intent.user,
            Intent {
                mode: Mode::Input,
                once: true,
                expires: Instant::now() + INPUT_TTL,
                ..intent.clone()
            },
        );
    }

    pub fn clear_pending(&self, user: i64) {
        lock(&self.pending).remove(&user);
    }

    pub fn take_input(&self, user: i64, station: &str) -> BotResult<Option<Intent>> {
        let intent = lock(&self.pending).remove(&user);
        match intent {
            Some(i) if i.expires <= Instant::now() || i.station != station => {
                Err(BotError::invalid(
                    "Ввод отменён: время истекло или станция изменилась. Выберите действие заново.",
                ))
            }
            other => Ok(other),
        }
    }

    pub fn has_pending(&self, user: i64) -> bool {
        lock(&self.pending).contains_key(&user)
    }
}

struct Kb<'a> {
    ui: &'a Interface,
    user: i64,
    station: &'a str,
    role: Option<Role>,
    rows: Rows,
}

impl Kb<'_> {
    fn make(
        &self,
        label: &str,
        action: &str,
        args: &[&str],
        mode: Mode,
        owner: bool,
    ) -> Option<Btn> {
        let navigation = matches!(mode, Mode::Page | Mode::Nav);
        if !navigation
            && (self.role == Some(Role::Viewer) || (owner && self.role != Some(Role::Owner)))
        {
            return None;
        }
        Some(
            self.ui
                .button(self.user, self.station, label, action, args, mode),
        )
    }
    fn act(&self, label: &str, action: &str, args: &[&str]) -> Option<Btn> {
        self.make(label, action, args, Mode::Do, false)
    }
    fn own(&self, label: &str, action: &str, args: &[&str]) -> Option<Btn> {
        self.make(label, action, args, Mode::Do, true)
    }
    fn page(&self, label: &str, target: &str) -> Option<Btn> {
        self.make(label, target, &[], Mode::Page, false)
    }
    fn ask(&self, label: &str, action: &str, args: &[&str]) -> Option<Btn> {
        self.make(label, action, args, Mode::Input, false)
    }
    fn ask_owner(&self, label: &str, action: &str, args: &[&str]) -> Option<Btn> {
        self.make(label, action, args, Mode::Input, true)
    }
    fn confirm(&self, label: &str, action: &str, args: &[&str]) -> Option<Btn> {
        self.make(label, action, args, Mode::Confirm, true)
    }
    fn confirm_run(&self, label: &str, id: &str, allowed: bool) -> Option<Btn> {
        if allowed {
            Some(self.ui.button(self.user, self.station, label, "module_run", &[id], Mode::Confirm))
        } else {
            self.confirm(label, "module_run", &[id])
        }
    }
    fn row(&mut self, items: Vec<Option<Btn>>) {
        let cells: Vec<Btn> = items.into_iter().flatten().collect();
        if !cells.is_empty() {
            self.rows.push(cells);
        }
    }
}

pub const PROMPTS: [(&str, &str); 23] = [
    ("volume", "🔉 Отправьте число от 0 до 100."),
    ("led", "🎨 Отправьте цвет в формате #RRGGBB, например #00AAFF."),
    ("clock", "🕒 На какое время установить часы? Например: 12:34."),
    ("screen", "✏️ Отправьте текст для экрана. Сегментные экраны поддерживают до четырёх символов ограниченного алфавита."),
    ("record", "🎙 Сколько секунд записать? Отправьте число от 1 до 30."),
    ("tts", "🗣 Что произнести? Отправьте текст следующим сообщением."),
    ("timer", "⏱ Через сколько секунд напомнить? Например: 300."),
    ("alarm", "⏰ Отправьте время 07:30 или длительность 10m / 30s / 1h."),
    ("shell", "⌨️ Отправьте команду для терминала выбранной станции."),
    ("ask", "💬 Напишите свой вопрос следующим сообщением."),
    ("sound_add", "🎵 Отправьте MP3/WAV как файл. Он будет сохранён под именем вложения. Можно указать имя подписью: /sound_add name.wav."),
    ("sound_delete", "🗑 Отправьте точное имя звука, который нужно удалить."),
    ("upload_script", "📥 Отправьте текстовый файл .sh с простым латинским именем."),
    ("restore", "📥 Отправьте ZIP-бэкап этого бота. Текущие файлы будут сохранены для отката."),
    ("restore_legacy", "📥 Отправьте ZIP-бэкап прежнего бота 2.7."),
    ("firmware", "📦 Отправьте файл .img или .bin. Образ будет сохранён с SHA-256, без прошивки."),
    ("discover", "🔎 Отправьте частную подсеть /24, например 192.168.1.0/24."),
    ("suggest", "💡 Напишите ваше предложение следующим сообщением."),
    ("grant", "👥 Отправьте @username и роль: viewer (просмотр) или operator (управление). Например: @friend operator."),
    ("custom_add", "✨ Отправьте имя .sh и команду: demo.sh echo hello"),
    ("module_voice_set", "🎙 Отправьте слова-триггеры через запятую."),
    ("module_cmd_set", "✏️ Отправьте shell-команду модуля."),
    ("module_cfg_set", "✏️ Отправьте значение параметра конфига."),
];

pub fn prompt_text(action: &str) -> &'static str {
    PROMPTS
        .iter()
        .find(|(name, _)| *name == action)
        .map_or("Отправьте значение следующим сообщением.", |(_, text)| text)
}

fn array(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn name_of(entry: &Value) -> Option<&str> {
    entry
        .get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
}

fn clip(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

impl Interface {
    /// Page controls. Viewers never see mutating buttons and non-owners never see owner buttons.
    pub async fn keyboard(
        &self,
        svc: &Service,
        inter: &Interactions,
        user: i64,
        station: &str,
        page: &str,
        value: Option<&Value>,
    ) -> BotResult<Rows> {
        let role = svc.role(user)?;
        let mut kb = Kb {
            ui: self,
            user,
            station,
            role,
            rows: Vec::new(),
        };
        match page {
            "volume" | "volume_get" => {
                let a = ["0", "10", "25", "50"].map(|n| kb.act(&format!("{n}%"), "volume", &[n]));
                kb.row(a.into());
                let b = ["60", "75", "90", "100"].map(|n| kb.act(&format!("{n}%"), "volume", &[n]));
                kb.row(b.into());
                let row = vec![
                    kb.ask("🎚 Другая громкость", "volume", &[]),
                    kb.page("🔄 Обновить", "volume"),
                ];
                kb.row(row);
            }
            "led" => {
                let rt = svc
                    .station(station)
                    .ok_or_else(|| BotError::invalid("Неизвестная станция"))?;
                let device = rt.client.device().await?;
                let (ring_count, logo_count) = device
                    .led
                    .as_ref()
                    .map_or((0, 0), |t| (t.ring_count, t.logo_count));
                let ring = device.features.contains("led.ring.rgb") && ring_count > 0;
                let logo = device.features.contains("led.logo") && logo_count > 0;
                let zone = if ring {
                    Some("ring")
                } else if logo {
                    Some("logo")
                } else {
                    None
                };
                if let Some(zone) = zone {
                    let row = vec![
                        kb.act("🔴 Красный", "led", &[zone, "#FF0000"]),
                        kb.act("🔵 Синий", "led", &[zone, "#0088FF"]),
                        kb.act("🟢 Зелёный", "led", &[zone, "#00FF44"]),
                    ];
                    kb.row(row);
                    let row = vec![
                        kb.act("🟣 Фиолетовый", "led", &[zone, "#AA00FF"]),
                        kb.act("⚪ Белый", "led", &[zone, "#FFFFFF"]),
                    ];
                    kb.row(row);
                }
                if ring {
                    let row = vec![
                        kb.act("🌈 Радуга", "led_effect", &["rainbow"]),
                        kb.act("💓 Пульс", "led_effect", &["pulse"]),
                        kb.act("🚓 Мигалка", "led_effect", &["police"]),
                    ];
                    kb.row(row);
                    let row = vec![
                        kb.ask("🎨 Свой цвет кольца", "led", &["ring"]),
                        kb.act("🔅 Штатная подсветка", "led_effect", &["off"]),
                    ];
                    kb.row(row);
                } else if logo {
                    let row = vec![
                        kb.ask("🎨 Свой цвет", "led", &["logo"]),
                        kb.act("🔅 Штатная подсветка", "led", &["logo", "off"]),
                    ];
                    kb.row(row);
                }
                if ring && logo {
                    let row = vec![
                        kb.ask("✨ Цвет логотипа", "led", &["logo"]),
                        kb.act("✨ Штатный логотип", "led", &["logo", "off"]),
                    ];
                    kb.row(row);
                }
            }
            "clock" | "screen" | "clock_get" => {
                let row = vec![
                    kb.act("1337", "screen", &["1337"]),
                    kb.act("😎 COOL", "screen", &["cool"]),
                    kb.act("🆘 HELP", "screen", &["help"]),
                ];
                kb.row(row);
                let row = vec![
                    kb.act("🐱 Кот", "screen", &["cat"]),
                    kb.act("😊 UwU", "screen", &["uwu"]),
                    kb.act("🌙 Ночной", "screen", &["night"]),
                ];
                kb.row(row);
                let row = vec![
                    kb.ask("🕒 Установить время", "clock", &[]),
                    kb.ask("✏️ Свой текст", "screen", &[]),
                ];
                kb.row(row);
                let row = [10u32, 50, 100]
                    .iter()
                    .map(|n| {
                        let level = (f64::from(*n) * 255.0 / 100.0).round() as u32;
                        kb.act(
                            &format!("☀️ {n}%"),
                            "screen",
                            &["brightness", &level.to_string()],
                        )
                    })
                    .collect();
                kb.row(row);
                let row = vec![kb.act("↩️ Вернуть часы Алисе", "clock", &["off"])];
                kb.row(row);
            }
            "record" | "microphones" => {
                let row = [5, 10, 30]
                    .iter()
                    .map(|n| kb.act(&format!("🎙 {n} сек"), "record", &[&n.to_string()]))
                    .collect();
                kb.row(row);
                let row = vec![
                    kb.ask("⏱ Другая длительность", "record", &[]),
                    kb.page("🎚 Микрофоны", "microphones"),
                ];
                kb.row(row);
            }
            "call" => {
                if inter.has_call(station) {
                    let row = vec![
                        kb.act("✅ Принять", "answer", &[]),
                        kb.act("📴 Завершить", "hangup", &[]),
                    ];
                    kb.row(row);
                } else {
                    let row = vec![kb.act("📞 Позвонить на станцию", "call", &[])];
                    kb.row(row);
                }
            }
            "theme" | "theme_flags" => {
                for pair in [
                    [("🪟 Windows", "windows"), ("🌃 Cyberpunk", "cyberpunk")],
                    [("🌀 Portal", "portal"), ("🍄 Mario", "mario")],
                    [("🟣 Яндекс", "yandex"), ("🔕 Выключить", "off")],
                ] {
                    let row = pair
                        .iter()
                        .map(|(label, name)| kb.act(label, "theme", &[name]))
                        .collect();
                    kb.row(row);
                }
                let settings = svc.theme_settings(station);
                let row = vec![kb.act("▶️ Прослушать", "theme_test", &[])];
                kb.row(row);
                let flag = |on: bool| if on { "✅" } else { "⚪" };
                let row = vec![
                    kb.act(
                        &format!("{} Начало вопроса", flag(settings.ask)),
                        "theme_flags",
                        &["ask", if settings.ask { "off" } else { "on" }],
                    ),
                    kb.act(
                        &format!("{} Начало ответа", flag(settings.reply)),
                        "theme_flags",
                        &["reply", if settings.reply { "off" } else { "on" }],
                    ),
                ];
                kb.row(row);
            }
            "tts" => {
                let row = vec![
                    kb.ask("✏️ Написать текст", "tts", &[]),
                    kb.act("⏹ Остановить", "stop", &[]),
                ];
                kb.row(row);
            }
            "sounds" | "soundboard" => {
                for entry in array(value).iter().take(15) {
                    if let Some(name) = name_of(entry) {
                        let row = vec![kb.act(&format!("▶️ {}", clip(name, 40)), "play", &[name])];
                        kb.row(row);
                    }
                }
                let row = vec![
                    kb.ask("➕ Добавить звук", "sound_add", &[]),
                    kb.act("⏹ Остановить", "stop", &[]),
                ];
                kb.row(row);
                let row = vec![
                    kb.ask_owner("🗑 Удалить звук", "sound_delete", &[]),
                    kb.page("🔄 Обновить", "sounds"),
                ];
                kb.row(row);
            }
            "siren" => {
                let row = [3, 10, 30]
                    .iter()
                    .map(|n| kb.act(&format!("🚨 {n} сек"), "siren", &[&n.to_string()]))
                    .collect();
                kb.row(row);
                let row = vec![
                    kb.act("🚫 Фейковый бан", "ban", &[]),
                    kb.act("⏹ Остановить", "stop", &[]),
                ];
                kb.row(row);
            }
            "timer" | "timers" | "alarm" => {
                let row = [("1 мин", "60"), ("5 мин", "300"), ("10 мин", "600")]
                    .iter()
                    .map(|(label, n)| kb.act(&format!("⏳ {label}"), "timer", &[n]))
                    .collect();
                kb.row(row);
                let row = vec![
                    kb.ask("⏱ Свой таймер", "timer", &[]),
                    kb.ask("⏰ Будильник", "alarm", &[]),
                ];
                kb.row(row);
                let row = vec![kb.page("📋 Активные таймеры", "timers")];
                kb.row(row);
                for entry in array(value).iter().take(10) {
                    if let Some(id) = entry
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|i| !i.is_empty())
                    {
                        let row = vec![kb.act("❌ Отменить таймер", "cancel_timer", &[id])];
                        kb.row(row);
                    }
                }
            }
            "backup" | "firmware" => {
                let row = vec![
                    kb.own("📤 Скачать бэкап", "backup", &[]),
                    kb.ask_owner("📥 Восстановить ZIP", "restore", &[]),
                ];
                kb.row(row);
                let row = vec![
                    kb.page("📦 Сохранённые образы", "firmware"),
                    kb.ask_owner("➕ Загрузить образ", "firmware", &[]),
                ];
                kb.row(row);
                let row = vec![kb.ask_owner("📥 Импорт бэкапа 2.7", "restore_legacy", &[])];
                kb.row(row);
            }
            "modules" => {
                let payload = value.cloned().unwrap_or_else(|| json!({}));
                let voice_on = payload.get("voice_enabled").and_then(Value::as_bool) == Some(true);
                kb.row(vec![kb.own(
                    if voice_on {
                        "🔴 Выключить голосовые триггеры"
                    } else {
                        "🟢 Включить голосовые триггеры"
                    },
                    "voice_triggers",
                    &[if voice_on { "off" } else { "on" }],
                )]);
                if let Some(items) = payload.get("items").and_then(Value::as_array) {
                    for entry in items.iter().take(12) {
                        let Some(id) = entry.get("id").and_then(Value::as_str) else {
                            continue;
                        };
                        let title = entry.get("title").and_then(Value::as_str).unwrap_or(id);
                        let label = clip(title, 34);
                        kb.row(vec![
                            kb.confirm_run(
                                &format!("▶️ {label}"),
                                id,
                                entry.get("can_run").and_then(Value::as_bool) == Some(true),
                            ),
                            kb.page("⚙️", &format!("module:{id}")),
                        ]);
                    }
                }
                kb.row(vec![
                    kb.ask_owner("➕ Добавить функцию", "custom_add", &[]),
                    kb.ask_owner("📤 Загрузить скрипт", "upload_script", &[]),
                ]);
                kb.row(vec![
                    kb.own("📝 Пример модуля", "module_example", &[]),
                    kb.page("💻 Терминал", "terminal"),
                ]);
            }
            page if page.starts_with("module:") => {
                let module_id = page.split(':').nth(1).unwrap_or("");
                let module = value.cloned().unwrap_or_else(|| json!({}));
                if module.get("enabled").and_then(Value::as_bool) == Some(true) {
                    kb.row(vec![kb.own(
                        "🔴 Выключить модуль",
                        "module_enable",
                        &[module_id, "off"],
                    )]);
                } else {
                    kb.row(vec![kb.own(
                        "🟢 Включить модуль",
                        "module_enable",
                        &[module_id, "on"],
                    )]);
                }
                if module.get("cfg").and_then(Value::as_array).is_some_and(|a| !a.is_empty()) {
                    kb.row(vec![kb.page(
                        "🧩 Конфиг модуля",
                        &format!("module_cfg:{module_id}"),
                    )]);
                }
                kb.row(vec![
                    kb.confirm("▶️ Запустить", "module_run", &[module_id]),
                    kb.confirm("🗑️ Удалить", "module_delete", &[module_id]),
                ]);
                let on = |key: &str| if module.get(key).and_then(Value::as_bool) == Some(true) { "вкл" } else { "выкл" };
                kb.row(vec![
                    kb.own(&format!("👁 Просмотр: {}", on("run_viewer")), "module_perm_toggle", &[module_id, "viewer"]),
                    kb.own(&format!("🎛 Оператор: {}", on("run_operator")), "module_perm_toggle", &[module_id, "operator"]),
                ]);
                kb.row(vec![
                    kb.ask_owner("🎙️ Слова-триггеры", "module_voice_set", &[module_id]),
                    kb.ask_owner("✏️ Команда", "module_cmd_set", &[module_id]),
                ]);
                let silence = if module.get("silence").and_then(Value::as_bool) == Some(true) {
                    "вкл"
                } else {
                    "выкл"
                };
                let confirm = if module.get("confirm").and_then(Value::as_bool) == Some(true) {
                    "вкл"
                } else {
                    "выкл"
                };
                kb.row(vec![
                    kb.own(&format!("🔇 Глушение: {silence}"), "module_silence_toggle", &[module_id]),
                    kb.own(&format!("❓ Вопрос: {confirm}"), "module_confirm_toggle", &[module_id]),
                ]);
                kb.row(vec![
                    kb.page("⬅️ Назад", "modules"),
                    kb.page("🏠 В главное меню", "menu"),
                ]);
            }
            page if page.starts_with("module_cfg:") => {
                let module_id = page.split(':').nth(1).unwrap_or("");
                let module = value.cloned().unwrap_or_else(|| json!({}));
                if let Some(cfg) = module.get("cfg").and_then(Value::as_array) {
                    for (idx, item) in cfg.iter().enumerate().take(10) {
                        let key = item.get("key").and_then(Value::as_str).unwrap_or("?");
                        let shown = item.get("shown").and_then(Value::as_str).unwrap_or("");
                        kb.row(vec![kb.ask_owner(
                            &format!("✏️ {key}: {shown}"),
                            "module_cfg_set",
                            &[module_id, &idx.to_string()],
                        )]);
                    }
                    if !cfg.is_empty() {
                        kb.row(vec![
                            kb.confirm("♻️ Сбросить всё", "module_cfg_reset", &[module_id]),
                            kb.page("⚙️ К модулю", &format!("module:{module_id}")),
                        ]);
                    }
                }
                kb.row(vec![
                    kb.page("↩️ Назад", &format!("module:{module_id}")),
                    kb.page("🏠 В главное меню", "menu"),
                ]);
            }
            "terminal" | "scripts" | "custom" | "run_script" | "shell" => {
                let row = vec![
                    kb.ask_owner("⌨️ Выполнить команду", "shell", &[]),
                    kb.ask_owner("📥 Загрузить .sh", "upload_script", &[]),
                ];
                kb.row(row);
                let row = vec![kb.page("✨ Мои функции", "modules")];
                kb.row(row);
                for entry in array(value).iter().take(12) {
                    if let Some(name) = name_of(entry) {
                        let row = vec![kb.confirm(
                            &format!("▶️ {}", clip(name, 35)),
                            "run_script",
                            &[name],
                        )];
                        kb.row(row);
                    }
                }
            }
            "camera" | "guard" | "photo" | "video" => {
                let row = vec![
                    kb.act("📸 Фото", "photo", &[]),
                    kb.act("🎥 Видео 5 сек", "video", &["5"]),
                ];
                kb.row(row);
                let row = vec![
                    kb.act("🛡 Включить охрану", "guard", &["on"]),
                    kb.act("🔓 Выключить охрану", "guard", &["off"]),
                ];
                kb.row(row);
            }
            "ask" | "dialogs" | "legacy_history" => {
                let row = vec![
                    kb.ask("💬 Задать вопрос", "ask", &[]),
                    kb.page("📜 Диалоги", "dialogs"),
                ];
                kb.row(row);
                let row = vec![kb.page("🗂 Прежняя история", "legacy_history")];
                kb.row(row);
            }
            "system" | "health" | "network" | "cleanup" | "discover" => {
                let row = vec![
                    kb.page("🩺 Датчики", "health"),
                    kb.page("🌐 Проверить связь", "network"),
                ];
                kb.row(row);
                let row = vec![
                    kb.page("⚙️ Система", "system"),
                    kb.own("🧹 Очистить временные файлы", "cleanup", &[]),
                ];
                kb.row(row);
                let row = vec![
                    kb.ask_owner("🔎 Поиск в подсети", "discover", &[]),
                    kb.page("📜 История действий", "history"),
                ];
                kb.row(row);
                let row = vec![
                    kb.ask("💡 Предложить улучшение", "suggest", &[]),
                    kb.page("📬 Предложения", "suggestions"),
                ];
                kb.row(row);
            }
            "media" | "media_get" => {
                if value
                    .and_then(|v| v.get("providers"))
                    .is_some_and(|p| !p.is_null() && p != &json!([]) && p != &json!({}))
                {
                    let row = vec![
                        kb.act("⏮", "media", &["previous"]),
                        kb.act("⏸ Пауза", "media", &["pause"]),
                        kb.act("▶️ Продолжить", "media", &["resume"]),
                        kb.act("⏭", "media", &["next"]),
                    ];
                    kb.row(row);
                }
                let row = vec![
                    kb.page("🎛 Саундборд", "sounds"),
                    kb.page("🔄 Обновить", "media_get"),
                ];
                kb.row(row);
            }
            "plugins" => {
                for entry in array(value).iter().take(15) {
                    let usable = entry.get("enabled") == Some(&json!(true))
                        && entry.get("compatible") == Some(&json!(true));
                    if let (Some(id), true) = (
                        entry
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|i| !i.is_empty()),
                        usable,
                    ) {
                        let row =
                            vec![kb.confirm(&format!("▶️ {}", clip(id, 35)), "invoke", &[id])];
                        kb.row(row);
                    }
                }
            }
            _ => {}
        }
        let nav = vec![
            Some(self.button(user, station, "🏠 Главное меню", "menu", &[], Mode::Nav)),
            Some(self.button(user, station, "🔀 Станции", "stations", &[], Mode::Nav)),
        ];
        kb.row(nav);
        Ok(kb.rows)
    }

    /// Render a page: either a live data card or a static description with controls.
    pub async fn panel(
        &self,
        svc: &Service,
        inter: &Interactions,
        user: i64,
        station: &str,
        page: &str,
        request: &str,
    ) -> BotResult<(String, Rows)> {
        let rt = svc
            .station(station)
            .ok_or_else(|| BotError::invalid("Неизвестная станция"))?
            .clone();
        let action = match page {
            "volume" => "volume_get",
            "soundboard" => "sounds",
            "clock" => "clock_get",
            other => other,
        };
        if page.starts_with("module:") {
            let module_id = page.split(':').nth(1).unwrap_or("");
            let Output::Json(value) = svc
                .run(user, station, "module_get", &[module_id.to_owned()], request, None)
                .await?
            else {
                return Err(BotError::Internal);
            };
            let title = value
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or(module_id);
            let text = card(
                &format!("⚙️ {title}"),
                &module_detail_lines(&value),
                Some(&rt.label),
            );
            let rows = self
                .keyboard(svc, inter, user, station, page, Some(&value))
                .await?;
            return Ok((text, rows));
        }
        if page.starts_with("module_cfg:") {
            let module_id = page.split(':').nth(1).unwrap_or("");
            let Output::Json(value) = svc
                .run(user, station, "module_get", &[module_id.to_owned()], request, None)
                .await?
            else {
                return Err(BotError::Internal);
            };
            let title = value
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or(module_id);
            let text = card(
                &format!("🧩 Конфиг: {title}"),
                &module_cfg_lines(&value),
                Some(&rt.label),
            );
            let rows = self
                .keyboard(svc, inter, user, station, page, Some(&value))
                .await?;
            return Ok((text, rows));
        }
        if page == "modules" {
            let Output::Json(value) = svc
                .run(user, station, "modules", &[], request, None)
                .await?
            else {
                return Err(BotError::Internal);
            };
            let text = card(
                "✨ Мои функции",
                &module_list_lines(&value),
                Some(&rt.label),
            );
            let rows = self
                .keyboard(svc, inter, user, station, page, Some(&value))
                .await?;
            return Ok((text, rows));
        }
        let live = [
            "status",
            "volume_get",
            "health",
            "system",
            "network",
            "plugins",
            "media_get",
            "sounds",
            "scripts",
            "firmware",
            "clock_get",
            "microphones",
            "audio_jobs",
            "capabilities",
            "module_get",
        ];
        let (text, value) = if live.contains(&action) {
            let Output::Json(value) = svc.run(user, station, action, &[], request, None).await?
            else {
                return Err(BotError::Internal);
            };
            (
                result_card(action, &value, Some(&rt.label), &svc.config.bot.timezone),
                Some(value),
            )
        } else {
            let camera = if rt.camera_input.is_empty() {
                "Камера пока не подключена. Для фото, видео и охраны владелец должен настроить источник камеры хоста."
            } else {
                "Снимок, короткое видео и обнаружение изменений изображения."
            };
            let (title, description) = match page {
                "led" => ("🌈 Подсветка", "Выберите цвет или эффект. Кнопка штатной подсветки вернёт управление Алисе."),
                "record" => ("🎙 Запись комнаты", "Выберите длительность. Запись начнётся после нажатия и придёт файлом в этот чат."),
                "call" => ("📞 Интерком", "Позвоните на станцию. После приёма звук комнаты приходит фрагментами, а ваши голосовые звучат на колонке."),
                "theme" => ("🔔 Звуковые темы", "Выберите оформление звуков начала вопроса и ответа Алисы."),
                "tts" => ("🎙 Голосовое и текст", "Отправьте голосовое сообщение или нажмите «Написать текст» — станция произнесёт его."),
                "siren" => ("🚨 Сирена и эффекты", "Выберите длительность сирены или звуковой розыгрыш. Звук можно остановить кнопкой."),
                "timer" => ("⏰ Таймер и будильник", "Выберите быстрый таймер или задайте своё время. По завершении придёт уведомление и прозвучит сигнал."),
                "backup" => ("📦 Бэкап и образы", "Скачайте резервную копию или восстановите ZIP. Образы сохраняются с контрольной суммой; разделы не прошиваются."),
                "terminal" => ("💻 Терминал и скрипты", "Выполняйте команды на выбранной станции и запускайте свои .sh-функции. Раздел доступен владельцу."),
                "modules" => ("✨ Мои функции", "Загружайте .sh-модули, назначайте голосовые триггеры и запускайте свои сценарии."),
                "camera" => ("📸 Камера и охрана", camera),
                "ask" => ("💬 Помощник и диалоги", "Задайте вопрос локальному помощнику или откройте историю. Это отдельный помощник бота."),
                _ => ("📋 Раздел", "Выберите действие кнопками ниже."),
            };
            let mut description = safe(description, 1500);
            if page == "theme" {
                let name = match svc.theme_settings(station).theme.as_str() {
                    "off" => "выключена",
                    "windows" => "Windows",
                    "cyberpunk" => "Cyberpunk",
                    "portal" => "Portal",
                    "mario" => "Mario",
                    _ => "Яндекс",
                };
                description += &format!("\n\nТекущая тема: {name}");
            }
            if page == "call" {
                description += &format!(
                    "\n\nСтатус: {}",
                    if inter.has_call(station) {
                        "идёт вызов"
                    } else {
                        "выключен"
                    }
                );
            }
            (card(title, &[description], Some(&rt.label)), None)
        };
        let rows = self
            .keyboard(svc, inter, user, station, page, value.as_ref())
            .await?;
        Ok((text, rows))
    }
}
