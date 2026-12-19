//! Telegram front end: access control, menus, commands, attachments, callbacks and timers.
use crate::{
    assistant, audio,
    errors::{BotError, BotResult},
    interactions::Interactions,
    legacy_history, logging,
    presentation::{card, result_card, safe},
    service::{now, Output, Service, OWNER_ONLY},
    store::Role,
    telegram_api::{FileKind, TelegramClient, TelegramError},
    ui::{btn, markup, prompt_text, Interface, Mode, Rows},
};
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

const CONCURRENCY: usize = 16;
const ATTACHMENT_LIMIT: u64 = 20 * 1024 * 1024;
const COMMANDS: [(&str, &str); 33] = [
    ("menu", "Управление станцией"),
    ("stations", "Выбор станции"),
    ("status", "Связь с LUNA"),
    ("volume", "Громкость"),
    ("led", "Подсветка"),
    ("clock", "Часы"),
    ("screen", "Экран и яркость"),
    ("health", "Диагностика"),
    ("record", "Запись по запросу"),
    ("timer", "Таймер со звуком"),
    ("history", "Действия бота"),
    ("legacy_history", "История прежнего бота"),
    ("capabilities", "Возможности станции"),
    ("features", "Статус функций"),
    ("help", "Справка"),
    ("tts", "Текст на колонку"),
    ("sounds", "Саундборд"),
    ("stop", "Остановить звук"),
    ("theme", "Звуковые темы"),
    ("call", "Интерком"),
    ("hangup", "Завершить интерком"),
    ("alarm", "Будильник"),
    ("backup", "Резервная копия"),
    ("shell", "Терминал владельца"),
    ("scripts", "Сохранённые скрипты"),
    ("photo", "Фото камеры хоста"),
    ("video", "Видео камеры хоста"),
    ("guard", "Охрана камеры"),
    ("ask", "Локальный помощник"),
    ("dialogs", "Диалоги помощника"),
    ("network", "Проверить соединение"),
    ("system", "Диагностика системы"),
    ("cleanup", "Очистить временные файлы"),
];

#[derive(Clone)]
struct Attachment {
    file_id: String,
    size: u64,
    name: Option<String>,
}

#[derive(Clone)]
struct Msg {
    chat: i64,
    id: i64,
    user: i64,
    username: String,
    date: i64,
    text: String,
    attachment: Option<Attachment>,
    /// Set for callbacks: the message carrying the pressed button, editable in place.
    callback: Option<String>,
}

fn to_bot(_: TelegramError) -> BotError {
    BotError::Transport("Telegram временно недоступен; повторите позже".into())
}

fn field_str(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}

fn field_int(v: &Value, key: &str) -> i64 {
    v.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn attachment_of(message: &Value) -> Option<Attachment> {
    ["voice", "audio", "document"].iter().find_map(|kind| {
        let item = message.get(kind)?;
        Some(Attachment {
            file_id: item.get("file_id")?.as_str()?.to_owned(),
            size: item.get("file_size").and_then(Value::as_u64).unwrap_or(0),
            name: item
                .get("file_name")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    })
}

fn home_rows() -> Rows {
    vec![vec![btn("🏠 Главное меню", "home")]]
}

pub struct Bot {
    svc: Arc<Service>,
    tg: Arc<TelegramClient>,
    ui: Interface,
    inter: Arc<Interactions>,
}

impl Bot {
    pub fn new(svc: Arc<Service>, tg: Arc<TelegramClient>) -> Arc<Self> {
        let inter = Interactions::new(svc.clone(), tg.clone());
        Arc::new(Self {
            svc,
            tg,
            ui: Interface::default(),
            inter,
        })
    }

    pub fn interactions(&self) -> &Arc<Interactions> {
        &self.inter
    }

    // ---- transport helpers ------------------------------------------------------------------

    async fn answer(&self, m: &Msg, text: &str, rows: &Rows) -> BotResult<()> {
        self.tg
            .send_message(m.chat, text, Some(markup(rows)))
            .await
            .map(|_| ())
            .map_err(to_bot)
    }

    async fn show(&self, m: &Msg, edit: bool, text: &str, rows: &Rows) -> BotResult<()> {
        if edit && m.callback.is_some() {
            match self
                .tg
                .edit_message(m.chat, m.id, text, Some(markup(rows)))
                .await
            {
                Ok(_) | Err(TelegramError::NotModified) => return Ok(()),
                Err(_) => {}
            }
        }
        self.answer(m, text, rows).await
    }

    fn label(&self, station: &str) -> String {
        self.svc
            .station(station)
            .map_or_else(String::new, |s| s.label.clone())
    }

    // ---- update intake ----------------------------------------------------------------------

    /// Long-poll Telegram until cancelled. Each update runs in its own task.
    pub async fn run(self: Arc<Self>, shutdown: CancellationToken) -> BotResult<()> {
        self.tg.delete_webhook().await.map_err(to_bot)?;
        if self
            .tg
            .publish_commands(&COMMANDS, self.svc.config.bot.owner_id)
            .await
            .is_err()
        {
            logging::warn("commands_not_published");
        }
        self.inter.restore_themes().await;
        self.inter.restore_voice_modules().await;
        let timers = tokio::spawn(self.clone().timer_worker(shutdown.clone()));
        let permits = Arc::new(Semaphore::new(CONCURRENCY));
        let mut offset = 0_i64;
        let mut failures = 0_u32;
        let result = loop {
            let updates = tokio::select! {
                () = shutdown.cancelled() => break Ok(()),
                updates = self.tg.updates(offset) => updates,
            };
            match updates {
                Ok(list) => {
                    failures = 0;
                    for update in list {
                        offset = offset
                            .max(update.get("update_id").and_then(Value::as_i64).unwrap_or(0) + 1);
                        let permit = tokio::select! {
                            () = shutdown.cancelled() => break,
                            permit = permits.clone().acquire_owned() => permit,
                        };
                        let Ok(permit) = permit else { break };
                        let bot = self.clone();
                        tokio::spawn(async move {
                            bot.handle_update(update).await;
                            drop(permit);
                        });
                    }
                }
                Err(error) => {
                    failures = failures.saturating_add(1);
                    logging::warn(&format!("telegram_poll_failed kind={}", error.kind()));
                    let pause = Duration::from_secs(u64::from(failures.min(10)));
                    tokio::select! {
                        () = shutdown.cancelled() => break Ok(()),
                        () = tokio::time::sleep(pause) => {}
                    }
                }
            }
        };
        timers.abort();
        let _ = timers.await;
        self.inter.close().await;
        result
    }

    pub async fn handle_update(self: &Arc<Self>, update: Value) {
        let (msg, is_callback) = if let Some(message) = update.get("message") {
            (self.parse_message(message, None), false)
        } else if let Some(query) = update.get("callback_query") {
            (self.parse_callback(query), true)
        } else {
            return;
        };
        let Some(msg) = msg else {
            if is_callback {
                if let Some(id) = update.pointer("/callback_query/id").and_then(Value::as_str) {
                    let _ = self
                        .tg
                        .answer_callback_text(id, Some("Только личный чат"))
                        .await;
                }
            }
            return;
        };
        match self.access(&msg).await {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                self.report(&msg, &error).await;
                return;
            }
        }
        let result = if is_callback {
            self.on_callback(
                &msg,
                update
                    .pointer("/callback_query/data")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
            .await
        } else {
            self.on_message(&msg).await
        };
        if let Err(error) = result {
            self.report(&msg, &error).await;
        }
    }

    fn parse_message(&self, message: &Value, callback: Option<String>) -> Option<Msg> {
        let chat = message.get("chat")?;
        if chat.get("type")?.as_str()? != "private" {
            return None;
        }
        // For a callback the message was sent by the bot; the pressing user is set by the caller.
        let from = message.get("from").cloned().unwrap_or(Value::Null);
        if callback.is_none() && from.is_null() {
            return None;
        }
        Some(Msg {
            chat: field_int(chat, "id"),
            id: field_int(message, "message_id"),
            user: from.get("id").and_then(Value::as_i64).unwrap_or(0),
            username: field_str(&from, "username"),
            date: field_int(message, "date"),
            text: message
                .get("text")
                .or_else(|| message.get("caption"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            attachment: attachment_of(message),
            callback,
        })
    }

    fn parse_callback(&self, query: &Value) -> Option<Msg> {
        let id = query.get("id")?.as_str()?.to_owned();
        let mut msg = self.parse_message(query.get("message")?, Some(id))?;
        // The sender of the callback is the pressing user, not the bot that owns the message.
        msg.user = query.get("from")?.get("id")?.as_i64()?;
        msg.username = field_str(query.get("from")?, "username");
        Some(msg)
    }

    /// Access middleware. Returns whether the update may proceed.
    async fn access(&self, m: &Msg) -> BotResult<bool> {
        // Switching from another poller can expose a backlog; never replay old physical commands.
        if m.callback.is_none() && (m.date as f64) < self.svc.started_at.floor() {
            return Ok(false);
        }
        if self.svc.role(m.user)?.is_some() {
            return Ok(true);
        }
        if let Some(id) = &m.callback {
            let _ = self
                .tg
                .answer_callback_text(id, Some("Доступ не предоставлен"))
                .await;
        } else if m.text.split_whitespace().next() == Some("/start") {
            // Only invited identities may create a claim; usernames never authorise anyone.
            let claimed = self
                .svc
                .db(|s| s.claim(m.user, &m.username, now()))
                .unwrap_or(false);
            let reply = if claimed {
                "Заявка ожидает подтверждения владельцем"
            } else {
                "Доступ не предоставлен"
            };
            let _ = self.tg.send_message(m.chat, &safe(reply, 300), None).await;
        }
        Ok(false)
    }

    async fn report(&self, m: &Msg, error: &BotError) {
        let body = if matches!(error, BotError::Internal) {
            logging::error("handler_failed");
            card(
                "⚠️ Действие не завершено",
                &["Проверьте связь и откройте меню. Результат действия пока неизвестен.".into()],
                None,
            )
        } else {
            card(
                "⚠️ Не удалось выполнить действие",
                &[safe(&error.to_string(), 300)],
                None,
            )
        };
        let _ = self.answer(m, &body, &home_rows()).await;
    }

    // ---- message and callback routing -------------------------------------------------------

    async fn on_message(self: &Arc<Self>, m: &Msg) -> BotResult<()> {
        if m.text.chars().count() > 2048 {
            return Err(BotError::invalid("Слишком длинная команда"));
        }
        let tokens: Vec<String> = m.text.split_whitespace().map(str::to_owned).collect();
        let user = m.user;
        let station = self.svc.station_for(user)?;
        let request = format!("m:{}:{}", m.chat, m.id);
        let is_command = tokens.first().is_some_and(|t| t.starts_with('/'));
        if let Some(attachment) = &m.attachment {
            return self.on_attachment(m, attachment, &tokens, &station).await;
        }
        if tokens.is_empty() {
            return self.answer(m, "Откройте /menu", &Vec::new()).await;
        }
        let (command, args) = if is_command {
            self.ui.clear_pending(user);
            let head = tokens[0]
                .split('@')
                .next()
                .unwrap_or("")
                .trim_start_matches('/')
                .to_owned();
            (head, tokens[1..].to_vec())
        } else {
            let Some(pending) = self.ui.take_input(user, &station)? else {
                return self.show_help(m, &station, false).await;
            };
            let mut args = pending.args.clone();
            args.extend(tokens);
            (pending.action, args)
        };
        self.dispatch(m, &station, &command, &args, &request, false)
            .await
    }

    async fn on_attachment(
        &self,
        m: &Msg,
        attachment: &Attachment,
        tokens: &[String],
        station: &str,
    ) -> BotResult<()> {
        let user = m.user;
        self.svc.require(user, Role::Operator)?;
        let is_command = tokens.first().is_some_and(|t| t.starts_with('/'));
        let pending = if is_command {
            None
        } else {
            self.ui.take_input(user, station)?
        };
        let command = if is_command {
            tokens[0]
                .split('@')
                .next()
                .unwrap_or("")
                .trim_start_matches('/')
                .to_owned()
        } else {
            pending
                .as_ref()
                .map_or_else(|| "play_upload".to_owned(), |p| p.action.clone())
        };
        let mut args: Vec<String> = if is_command {
            tokens[1..].to_vec()
        } else {
            pending.as_ref().map_or_else(Vec::new, |p| p.args.clone())
        };
        if matches!(command.as_str(), "sound_add" | "upload_script" | "firmware") && args.is_empty()
        {
            let raw = attachment.name.as_deref().unwrap_or("sound.wav");
            let name = std::path::Path::new(raw)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("sound.wav");
            args = vec![if command == "sound_add" {
                std::path::Path::new(name)
                    .with_extension("wav")
                    .to_string_lossy()
                    .into_owned()
            } else {
                name.to_owned()
            }];
        }
        if !matches!(
            command.as_str(),
            "play_upload"
                | "sound_add"
                | "restore"
                | "restore_legacy"
                | "firmware"
                | "upload_script"
        ) {
            return Err(BotError::invalid("Подпись: /sound_add name.wav, /upload_script name.sh, /firmware name.bin или /restore"));
        }
        if matches!(
            command.as_str(),
            "restore" | "restore_legacy" | "firmware" | "upload_script"
        ) {
            self.svc.require(user, Role::Owner)?;
        }
        if attachment.size == 0 || attachment.size > ATTACHMENT_LIMIT {
            return Err(BotError::invalid("Вложение не должно превышать 20 МиБ"));
        }
        let data = self
            .tg
            .download_file(&attachment.file_id)
            .await
            .map_err(to_bot)?;
        let request = format!("m:{}:{}", m.chat, m.id);
        let result = self
            .svc
            .run(user, station, &command, &args, &request, Some(data))
            .await?;
        self.send_result(m, &result, &command, station, None).await
    }

    async fn on_callback(self: &Arc<Self>, m: &Msg, data: &str) -> BotResult<()> {
        let (user, id) = (m.user, m.callback.clone().unwrap_or_default());
        let _ = self.tg.answer_callback(&id).await;
        let station = self.svc.station_for(user)?;
        let request = format!("c:{id}");
        if let Some(token) = data.strip_prefix("u:") {
            let intent = self.ui.resolve(token, user, &station)?;
            self.ui.clear_pending(user);
            let label = self.label(&station);
            match intent.mode {
                Mode::Nav => {
                    self.dispatch(m, &station, &intent.action, &[], &request, true)
                        .await?;
                }
                Mode::Page => {
                    self.show_page(m, &station, &intent.action, &request, true)
                        .await?;
                }
                Mode::Input => {
                    let owner =
                        OWNER_ONLY.contains(&intent.action.as_str()) || intent.action == "grant";
                    self.svc
                        .require(user, if owner { Role::Owner } else { Role::Operator })?;
                    self.ui.prompt(&intent);
                    let body = card(
                        "✍️ Жду ваше сообщение",
                        &[
                            safe(prompt_text(&intent.action), 300),
                            String::new(),
                            "Отмена: /cancel или кнопка ниже.".into(),
                        ],
                        Some(&label),
                    );
                    let rows = self
                        .ui
                        .keyboard(&self.svc, &self.inter, user, &station, "input", None)
                        .await?;
                    self.answer(m, &body, &rows).await?;
                }
                Mode::Confirm => {
                    self.svc.require(
                        user,
                        if intent.action == "module_run" { Role::Viewer } else { Role::Owner },
                    )?;
                    let args: Vec<&str> = intent.args.iter().map(String::as_str).collect();
                    let confirm = self.ui.button(
                        user,
                        &station,
                        "✅ Подтвердить",
                        &intent.action,
                        &args,
                        Mode::Do,
                    );
                    let mut rows: Rows = vec![vec![confirm]];
                    rows.extend(
                        self.ui
                            .keyboard(&self.svc, &self.inter, user, &station, "confirm", None)
                            .await?,
                    );
                    let title = match intent.action.as_str() {
                        "run_script" => "💻 Запустить скрипт?",
                        "module_run" => "▶️ Запустить модуль?",
                        "module_delete" => "🗑 Удалить модуль?",
                        "module_cfg_reset" => "♻️ Сбросить конфиг модуля?",
                        "invoke" => "📦 Запустить пакет?",
                        "approve" => "👥 Подтвердить доступ?",
                        "revoke" => "🚫 Отозвать доступ?",
                        _ => "Подтверждение действия",
                    };
                    let body = card(
                        title,
                        &[
                            format!("<b>{}</b>", safe(&intent.args.join(" "), 300)),
                            "Проверьте выбранную станцию и данные перед выполнением.".into(),
                        ],
                        Some(&label),
                    );
                    self.answer(m, &body, &rows).await?;
                }
                Mode::Do => {
                    self.dispatch(m, &station, &intent.action, &intent.args, &request, false)
                        .await?;
                }
            }
        } else if matches!(data, "home" | "stations" | "help" | "features" | "access") {
            self.ui.clear_pending(user);
            let command = if data == "home" { "menu" } else { data };
            self.dispatch(m, &station, command, &[], &request, true)
                .await?;
        } else if let Some(target) = data.strip_prefix("st:") {
            self.dispatch(
                m,
                &station,
                "station",
                &[target.to_owned()],
                &request,
                false,
            )
            .await?;
        } else if data.starts_with("guide:") || data.starts_with("act:") {
            let mut parts = data.splitn(3, ':');
            let (kind, target, action) = (
                parts.next().unwrap_or(""),
                parts.next().unwrap_or(""),
                parts.next().unwrap_or(""),
            );
            if target != station {
                return Err(BotError::invalid(
                    "Это меню другой станции. Откройте /menu заново",
                ));
            }
            if kind == "act"
                && !matches!(
                    action,
                    "status" | "volume_get" | "health" | "plugins" | "media_get"
                )
            {
                return Err(BotError::forbidden("Недопустимая кнопка"));
            }
            self.show_page(m, &station, action, &request, true).await?;
        } else {
            return Err(BotError::invalid("Кнопка устарела; откройте /menu"));
        }
        Ok(())
    }

    // ---- pages ------------------------------------------------------------------------------

    async fn show_page(
        self: &Arc<Self>,
        m: &Msg,
        station: &str,
        page: &str,
        request: &str,
        edit: bool,
    ) -> BotResult<()> {
        if matches!(
            page,
            "timers" | "history" | "dialogs" | "legacy_history" | "suggestions" | "access"
        ) {
            return Box::pin(self.dispatch(m, station, page, &[], request, false)).await;
        }
        if matches!(page, "terminal" | "backup" | "firmware" | "scripts") {
            self.svc.require(m.user, Role::Owner)?;
        }
        if page == "modules"
            || page.starts_with("module:")
            || page.starts_with("module_cfg:")
        {
            self.svc.require(m.user, Role::Owner)?;
        }
        let (text, rows) = self
            .ui
            .panel(&self.svc, &self.inter, m.user, station, page, request)
            .await?;
        self.show(m, edit, &text, &rows).await
    }

    async fn main_menu(&self, user: i64) -> BotResult<(String, Rows)> {
        let station = self.svc.station_for(user)?;
        let rt = self
            .svc
            .station(&station)
            .ok_or_else(|| BotError::invalid("Неизвестная станция"))?
            .clone();
        let mut rows: Rows = vec![vec![
            btn("🔄 Статус", &format!("act:{station}:status")),
            btn("🔀 Станции", "stations"),
        ]];
        let text = match rt.client.device().await {
            Ok(device) => {
                let state = |on: bool, yes: &str| {
                    if on {
                        yes.to_owned()
                    } else {
                        "выкл".to_owned()
                    }
                };
                let text = card(
                    "🏠 Управление станцией",
                    &[
                        "🟢 На связи".into(),
                        format!(
                            "📞 Интерком: {}",
                            state(self.inter.has_call(&station), "включён")
                        ),
                        format!(
                            "🛡 Охрана: {}",
                            state(self.inter.has_guard(&station), "включена")
                        ),
                        String::new(),
                        "Выберите раздел ниже 👇".into(),
                    ],
                    Some(&rt.label),
                );
                if device.features.contains("audio.volume.alsa")
                    || device.features.contains("audio.volume.android")
                {
                    rows.push(vec![btn(
                        "🔉 Громкость",
                        &format!("act:{station}:volume_get"),
                    )]);
                }
                let (ring, logo) = device
                    .led
                    .as_ref()
                    .map_or((0, 0), |t| (t.ring_count, t.logo_count));
                if (device.features.contains("led.ring.rgb") && ring > 0)
                    || (device.features.contains("led.logo") && logo > 0)
                {
                    rows.push(vec![btn("🌈 Подсветка", &format!("guide:{station}:led"))]);
                }
                // The live clock status, not the model name, decides whether the clock exists.
                if rt.client.clock().await.is_ok() {
                    rows.push(vec![btn("🕒 Часы", &format!("guide:{station}:clock"))]);
                }
                rows.push(vec![btn(
                    "🩺 Диагностика",
                    &format!("act:{station}:health"),
                )]);
                if device.features.contains("microphone.capture")
                    && self.svc.role(user)? != Some(Role::Viewer)
                {
                    rows.push(vec![btn(
                        "🎙 Запись комнаты",
                        &format!("guide:{station}:record"),
                    )]);
                }
                rows.push(vec![
                    btn("📦 Пакеты", &format!("act:{station}:plugins")),
                    btn("🎵 Плеер", &format!("act:{station}:media_get")),
                ]);
                text
            }
            Err(_) => card(
                "🏠 Управление станцией",
                &[
                    "🔴 Станция не отвечает".into(),
                    "Проверьте подключение. Когда связь восстановится, нажмите «Статус».".into(),
                ],
                Some(&rt.label),
            ),
        };
        for pair in [
            [("📞 Интерком", "call"), ("🔔 Звуковые темы", "theme")].as_slice(),
            &[("🎙 Голосовое / TTS", "tts"), ("🎛 Саундборд", "soundboard")],
            &[
                ("🚨 Сирена / эффект", "siren"),
                ("⏰ Таймер / будильник", "timer"),
            ],
            &[
                ("📦 Бэкап / образы", "backup"),
                ("💻 Терминал / скрипты", "terminal"),
            ],
            if user == self.svc.config.bot.owner_id {
                &[("✨ Мои функции", "modules")]
            } else {
                &[] as &[(&str, &str)]
            },
            &[("📸 Камера / охрана", "camera"), ("💬 Диалоги", "ask")],
            &[("⚙️ Система / сеть", "system")],
        ] {
            rows.push(
                pair.iter()
                    .map(|(label, guide)| btn(label, &format!("guide:{station}:{guide}")))
                    .collect(),
            );
        }
        rows.push(vec![
            btn("📋 Все функции", "features"),
            btn("❔ Помощь", "help"),
        ]);
        if user == self.svc.config.bot.owner_id {
            rows.push(vec![btn("👥 Управление доступом", "access")]);
        }
        Ok((text, rows))
    }

    async fn show_help(&self, m: &Msg, station: &str, features: bool) -> BotResult<()> {
        let user = m.user;
        let sections: [[(&str, &str); 2]; 8] = [
            [("📡 Статус", "status"), ("🔉 Громкость", "volume")],
            [("🌈 Подсветка", "led"), ("🩺 Диагностика", "health")],
            [("🎙 Запись", "record"), ("📞 Интерком", "call")],
            [("🎛 Саундборд", "sounds"), ("🗣 Голос / текст", "tts")],
            [("🔔 Темы", "theme"), ("🚨 Эффекты", "siren")],
            [("⏰ Таймеры", "timer"), ("📦 Бэкап", "backup")],
            [("💻 Скрипты", "terminal"), ("📸 Камера", "camera")],
            [("💬 Помощник", "ask"), ("⚙️ Система", "system")],
        ];
        let mut rows: Rows = sections
            .iter()
            .map(|pair| {
                pair.iter()
                    .map(|(label, page)| {
                        self.ui.button(user, station, label, page, &[], Mode::Page)
                    })
                    .collect()
            })
            .collect();
        rows.extend(
            self.ui
                .keyboard(&self.svc, &self.inter, user, station, "help", None)
                .await?,
        );
        let mut lines = vec![
            "Управляйте станцией кнопками. Для текста или файла бот подскажет, что отправить следующим сообщением.".to_owned(),
            String::new(),
            "Для отмены ввода нажмите «Главное меню» или отправьте /cancel.".into(),
        ];
        if features {
            lines.push(String::new());
            lines.push("ℹ️ Штатный музыкальный провайдер и автономная установка ещё в разработке. Камера требует настроенного источника.".into());
        }
        let title = if features {
            "📋 Все разделы"
        } else {
            "❔ Как пользоваться"
        };
        let body = card(
            title,
            &lines.iter().map(|l| safe(l, 300)).collect::<Vec<_>>(),
            None,
        );
        self.show(m, false, &body, &rows).await
    }

    async fn access_page(&self, m: &Msg) -> BotResult<()> {
        let user = m.user;
        self.svc.require(user, Role::Owner)?;
        let (members, claims) = (self.svc.db(|s| s.members())?, self.svc.db(|s| s.claims())?);
        let station = self.svc.station_for(user)?;
        let mut rows: Rows = vec![vec![self.ui.button(
            user,
            &station,
            "➕ Пригласить друга",
            "grant",
            &[],
            Mode::Input,
        )]];
        let mut lines = vec![
            "Пригласите друга по имени пользователя. После его запуска бота здесь появится заявка."
                .to_owned(),
            String::new(),
            "<b>Участники</b>".into(),
        ];
        if members.is_empty() {
            lines.push("Пока доступ есть только у вас.".into());
        }
        for member in &members {
            let role = if field_str(member, "role") == "viewer" {
                "просмотр"
            } else {
                "управление"
            };
            lines.push(format!(
                "👤 <code>{}</code> · {role}",
                field_int(member, "user_id")
            ));
        }
        for member in members.iter().take(15) {
            let id = field_int(member, "user_id").to_string();
            rows.push(vec![self.ui.button(
                user,
                &station,
                &format!("🚫 Отозвать доступ {id}"),
                "revoke",
                &[&id],
                Mode::Confirm,
            )]);
        }
        lines.extend([String::new(), "<b>Заявки</b>".into()]);
        if claims.is_empty() {
            lines.push("Новых заявок нет.".into());
        }
        for claim in claims.iter().take(15) {
            lines.push(format!(
                "🙋 @{} · <code>{}</code>",
                safe(&field_str(claim, "username"), 300),
                field_int(claim, "user_id")
            ));
        }
        for claim in claims.iter().take(15) {
            let id = field_int(claim, "user_id").to_string();
            let name = field_str(claim, "username");
            rows.push(vec![self.ui.button(
                user,
                &station,
                &format!("✅ Подтвердить @{name}"),
                "approve",
                &[&id],
                Mode::Confirm,
            )]);
        }
        lines.extend([
            String::new(),
            "Подтверждайте заявку после проверки личности друга.".into(),
        ]);
        rows.extend(
            self.ui
                .keyboard(&self.svc, &self.inter, user, &station, "access", None)
                .await?,
        );
        self.answer(m, &card("👥 Управление доступом", &lines, None), &rows)
            .await
    }

    // ---- results ----------------------------------------------------------------------------

    async fn send_result(
        &self,
        m: &Msg,
        result: &Output,
        action: &str,
        station: &str,
        requested: Option<u64>,
    ) -> BotResult<()> {
        let value = match result {
            Output::Json(v) => v.clone(),
            Output::Bytes(_) => Value::Null,
        };
        self.send_value(m, result, &value, action, station, requested)
            .await
    }

    async fn send_json(&self, m: &Msg, value: Value, action: &str, station: &str) -> BotResult<()> {
        self.send_value(
            m,
            &Output::Json(value.clone()),
            &value,
            action,
            station,
            None,
        )
        .await
    }

    async fn send_value(
        &self,
        m: &Msg,
        result: &Output,
        value: &Value,
        action: &str,
        station: &str,
        requested: Option<u64>,
    ) -> BotResult<()> {
        let label = self.label(station);
        let module_page = value
            .get("id")
            .and_then(|v| v.as_str())
            .filter(|_| {
                matches!(
                    action,
                    "module_get"
                        | "module_enable"
                        | "module_run"
                        | "module_perm_toggle"
                        | "module_voice_set"
                        | "module_cmd_set"
                        | "module_silence_toggle"
                        | "module_confirm_toggle"
                        | "module_cfg_set"
                        | "module_cfg_toggle"
                        | "module_cfg_reset"
                )
            })
            .map(|id| format!("module:{id}"));
        let page = module_page.as_deref().unwrap_or_else(|| match action {
            "play" | "sound_add" | "sound_delete" => "sounds",
            "tts" | "stop" => "tts",
            "siren" | "ban" => "siren",
            "theme_test" => "theme",
            "upload_script" => "scripts",
            "module_get"
            | "module_enable"
            | "module_run"
            | "module_perm_toggle"
            | "module_voice_set"
            | "module_cmd_set"
            | "module_silence_toggle"
            | "module_confirm_toggle"
            | "module_cfg_set"
            | "module_cfg_toggle"
            | "module_cfg_reset"
            | "voice_triggers" => "modules",
            "restore" => "backup",
            "cancel_timer" => "timers",
            other => other,
        });
        let rows = self
            .ui
            .keyboard(&self.svc, &self.inter, m.user, station, page, Some(value))
            .await?;
        if let Output::Bytes(data) = result {
            let mut lines = vec!["Файл отправлен в этот чат.".to_owned()];
            if action == "record" {
                let duration = audio::wav_duration(data).unwrap_or(0.0);
                lines.insert(0, format!("⏱ Длительность записи: {duration:.2} сек."));
                if let Some(seconds) = requested {
                    if duration < seconds as f64 * 0.8 {
                        lines.insert(1, format!("⚠️ Запись короче запрошенных {seconds} сек. Проверьте микрофон и повторите попытку."));
                    }
                }
            }
            let title = match action {
                "photo" => "📸 Снимок готов",
                "video" => "🎥 Видео готово",
                "backup" => "📦 Резервная копия готова",
                "module_example" => "📝 Пример модуля",
                _ => "🎙 Запись готова",
            };
            let caption = card(title, &lines, Some(&label));
            let (kind, name) = match action {
                "photo" => (FileKind::Photo, "photo.jpg"),
                "video" => (FileKind::Video, "video.mp4"),
                "backup" => (FileKind::Document, "backup.zip"),
                "module_example" => (FileKind::Document, "module_example.sh"),
                _ => (FileKind::Document, "recording.wav"),
            };
            self.tg
                .send_file(
                    kind,
                    m.chat,
                    data.clone(),
                    name,
                    &caption,
                    Some(markup(&rows)),
                )
                .await
                .map_err(to_bot)?;
        } else if matches!(
            value.get("state").and_then(Value::as_str),
            Some("queued" | "playing")
        ) && value.get("id").is_some()
        {
            let rows = self
                .ui
                .keyboard(&self.svc, &self.inter, m.user, station, "tts", None)
                .await?;
            let body = card(
                "🎧 Воспроизведение",
                &["⏳ Звук передан станции. Сообщу, когда воспроизведение завершится.".into()],
                Some(&label),
            );
            self.answer(m, &body, &rows).await?;
            if let Some(job) = value.get("id").and_then(Value::as_str) {
                self.inter.watch_audio(m.chat, station, job);
            }
        } else {
            let body = result_card(action, value, Some(&label), &self.svc.config.bot.timezone);
            self.answer(m, &body, &rows).await?;
        }
        Ok(())
    }

    // ---- commands ---------------------------------------------------------------------------

    async fn dispatch(
        self: &Arc<Self>,
        m: &Msg,
        station: &str,
        command: &str,
        args: &[String],
        request: &str,
        edit: bool,
    ) -> BotResult<()> {
        let user = m.user;
        let section = match command {
            "led" => Some("led"),
            "record" => Some("record"),
            "theme" => Some("theme"),
            "siren" => Some("siren"),
            "timer" | "alarm" => Some("timer"),
            "screen" => Some("clock"),
            "tts" => Some("tts"),
            "shell" => Some("terminal"),
            "ask" => Some("ask"),
            "modules" => Some("modules"),
            _ => None,
        };
        if let (true, Some(page)) = (args.is_empty(), section) {
            return self.show_page(m, station, page, request, edit).await;
        }
        match command {
            "start" | "menu" | "cancel" => {
                self.ui.clear_pending(user);
                let (text, rows) = self.main_menu(user).await?;
                self.show(m, edit, &text, &rows).await
            }
            "help" => self.show_help(m, station, false).await,
            "features" => self.show_help(m, station, true).await,
            "stations" | "station" => {
                if let [target] = args {
                    if self.svc.station(target).is_none() {
                        return Err(BotError::invalid(
                            "Неизвестная станция; используйте /stations",
                        ));
                    }
                    self.svc.db(|s| s.select(user, target))?;
                    let (text, rows) = self.main_menu(user).await?;
                    return self.answer(m, &text, &rows).await;
                }
                if !args.is_empty() {
                    return Err(BotError::invalid(
                        "Неизвестная станция; используйте /stations",
                    ));
                }
                let rows: Rows = self
                    .svc
                    .stations
                    .iter()
                    .map(|s| vec![btn(&s.label, &format!("st:{}", s.id))])
                    .collect();
                self.show(
                    m,
                    edit,
                    &card(
                        "🔀 Выбор станции",
                        &["Какой станцией хотите управлять?".into()],
                        None,
                    ),
                    &rows,
                )
                .await
            }
            "access" => self.access_page(m).await,
            "grant" => {
                let [name, role] = args else {
                    return Err(BotError::invalid("/grant @username viewer|operator"));
                };
                let role = match role.as_str() {
                    "viewer" => Role::Viewer,
                    "operator" => Role::Operator,
                    _ => return Err(BotError::invalid("/grant @username viewer|operator")),
                };
                self.svc.db(|s| s.invite(user, name, role, now()))?;
                let rows: Rows = vec![vec![
                    btn("👥 Управление доступом", "access"),
                    btn("🏠 Меню", "home"),
                ]];
                let body = card("👥 Приглашение создано", &["✅ Попросите друга открыть бота и нажать «Старт». После этого подтвердите его заявку в разделе доступа.".into()], None);
                self.answer(m, &body, &rows).await
            }
            "approve" | "revoke" => {
                let id = match args {
                    [value] if !value.is_empty() && value.bytes().all(|c| c.is_ascii_digit()) => {
                        value.parse::<i64>().ok()
                    }
                    _ => None,
                }
                .ok_or_else(|| BotError::invalid(&format!("/{command} ID")))?;
                if command == "approve" {
                    self.svc.db(|s| s.approve(user, id, now()))?;
                } else {
                    self.svc.db(|s| s.revoke(user, id))?;
                }
                self.access_page(m).await
            }
            "history" => {
                let rows = self.svc.db(|s| s.history(user))?;
                self.send_json(m, Value::Array(rows), "history", station)
                    .await
            }
            "legacy_history" => {
                self.svc.require(user, Role::Owner)?;
                let text = legacy_history::read(
                    self.svc.config.bot.legacy_history_dir.as_deref(),
                    station,
                )?;
                self.send_json(m, Value::String(text), "legacy_history", station)
                    .await
            }
            "timer" => {
                self.svc.require(user, Role::Operator)?;
                let seconds = match args {
                    [value]
                        if !value.is_empty()
                            && value.len() <= 9
                            && value.bytes().all(|c| c.is_ascii_digit()) =>
                    {
                        value.parse::<u32>().ok()
                    }
                    _ => None,
                }
                .ok_or_else(|| BotError::invalid("/timer 1–86400 — уведомление в Telegram"))?;
                self.svc
                    .db(|s| s.timer(user, m.chat, station, seconds, now()))?;
                let text =
                    format!("✅ Напомню через {seconds} секунд. Уведомление придёт в этот чат.");
                self.send_json(m, Value::String(text), "timer", station)
                    .await
            }
            "alarm" => self.alarm(m, station, args).await,
            "call" | "answer" | "hangup" | "guard" | "led_effect" => {
                self.svc.require(user, Role::Operator)?;
                if !self
                    .svc
                    .db(|s| s.begin_action(request, user, station, command, now()))?
                {
                    return Err(BotError::invalid("Эта команда уже обработана"));
                }
                let outcome = self
                    .inter
                    .command(m.chat, user, station, command, args)
                    .await;
                if let Err(error) = outcome {
                    let _ = self.svc.db(|s| s.finish_action(request, "unknown"));
                    return Err(error);
                }
                self.svc.db(|s| s.finish_action(request, "accepted"))?;
                let page = match command {
                    "guard" => "camera",
                    "led_effect" => "led",
                    _ => "call",
                };
                self.show_page(m, station, page, &format!("{request}:panel"), false)
                    .await
            }
            "suggestions" => {
                self.svc.require(user, Role::Owner)?;
                let rows = self.svc.db(|s| s.suggestions())?;
                self.send_json(m, Value::Array(rows), "suggestions", station)
                    .await
            }
            "suggest" => {
                self.svc.require(user, Role::Operator)?;
                if args.is_empty() {
                    return Err(BotError::invalid("/suggest текст предложения"));
                }
                let text = args.join(" ");
                self.svc.db(|s| s.add_suggestion(user, &text, now()))?;
                self.send_json(
                    m,
                    Value::String("💡 Спасибо! Предложение сохранено для владельца.".into()),
                    "suggest",
                    station,
                )
                .await
            }
            "dialogs" => {
                self.svc.require(user, Role::Owner)?;
                let rows = self.svc.db(|s| s.dialogs(station))?;
                self.send_json(m, Value::Array(rows), "dialogs", station)
                    .await
            }
            "ask" => self.ask(m, station, args, request).await,
            "timers" => {
                let rows = self.svc.db(|s| s.timers_for(user))?;
                self.send_json(m, Value::Array(rows), "timers", station)
                    .await
            }
            "cancel_timer" => {
                let [id] = args else {
                    return Err(BotError::invalid("/cancel_timer ID"));
                };
                self.svc.db(|s| s.cancel_timer(id, user))?;
                self.send_json(
                    m,
                    Value::String("⏹ Запрос отмены таймера обработан.".into()),
                    "cancel_timer",
                    station,
                )
                .await
            }
            other => {
                let (command, args): (&str, Vec<String>) = if other == "listen" && args.is_empty() {
                    ("record", vec!["10".into()])
                } else {
                    (other, args.to_vec())
                };
                let action = if args.is_empty() {
                    match command {
                        "volume" => "volume_get",
                        "clock" => "clock_get",
                        "media" => "media_get",
                        other => other,
                    }
                } else {
                    command
                };
                let value = self
                    .svc
                    .run(user, station, action, &args, request, None)
                    .await?;
                if command == "theme" {
                    self.inter.configure_theme(user, station).await?;
                }
                if command == "voice_triggers" {
                    self.inter.sync_voice_modules(station, user).await?;
                }
                let requested = if command == "record" {
                    args.first().and_then(|a| a.parse().ok())
                } else {
                    None
                };
                self.send_result(m, &value, command, station, requested)
                    .await
            }
        }
    }

    async fn alarm(&self, m: &Msg, station: &str, args: &[String]) -> BotResult<()> {
        use chrono::{Duration as Span, NaiveTime, TimeZone};
        self.svc.require(m.user, Role::Operator)?;
        let [spec] = args else {
            return Err(BotError::invalid("/alarm ЧЧ:ММ|10m|30s|1h"));
        };
        let relative =
            regex::Regex::new(r"^([0-9]{1,5})([smh])$").map_err(|_| BotError::Internal)?;
        if let Some(parts) = relative.captures(spec) {
            let amount: u32 = parts[1].parse().map_err(|_| BotError::Internal)?;
            let seconds = amount.saturating_mul(match &parts[2] {
                "s" => 1,
                "m" => 60,
                _ => 3600,
            });
            self.svc
                .db(|s| s.timer(m.user, m.chat, station, seconds, now()))?;
            return self
                .send_json(
                    m,
                    Value::String(format!("✅ Будильник установлен: через {seconds} секунд.")),
                    "alarm",
                    station,
                )
                .await;
        }
        let bad = || BotError::invalid("/alarm ЧЧ:ММ — часовой пояс из настроек бота");
        let zone: chrono_tz::Tz = self.svc.config.bot.timezone.parse().map_err(|_| bad())?;
        let clock = NaiveTime::parse_from_str(spec, "%H:%M").map_err(|_| bad())?;
        let current = chrono::Utc::now().with_timezone(&zone);
        let mut target = zone
            .from_local_datetime(&current.date_naive().and_time(clock))
            .earliest()
            .ok_or_else(bad)?;
        if target <= current {
            target = zone
                .from_local_datetime(&(current.date_naive() + Span::days(1)).and_time(clock))
                .earliest()
                .ok_or_else(bad)?;
        }
        let seconds = u32::try_from((target - current).num_seconds().max(1)).map_err(|_| bad())?;
        self.svc
            .db(|s| s.timer(m.user, m.chat, station, seconds, now()))?;
        let text = format!(
            "✅ Будильник установлен на {}.\nЧасовой пояс: {}",
            target.format("%d.%m · %H:%M"),
            self.svc.config.bot.timezone
        );
        self.send_json(m, Value::String(text), "alarm", station)
            .await
    }

    async fn ask(&self, m: &Msg, station: &str, args: &[String], request: &str) -> BotResult<()> {
        let user = m.user;
        self.svc.require(user, Role::Operator)?;
        let rt = self
            .svc
            .station(station)
            .ok_or_else(|| BotError::invalid("Неизвестная станция"))?
            .clone();
        if !self
            .svc
            .db(|s| s.begin_action(request, user, station, "ask", now()))?
        {
            return Err(BotError::invalid("Вопрос уже обработан"));
        }
        let question = args.join(" ");
        let outcome: BotResult<String> = async {
            let _lock = rt.op.lock().await;
            self.svc.require(user, Role::Operator)?;
            assistant::answer(&rt.client, &self.svc.config.bot.timezone, &question).await
        }
        .await;
        let answer = match outcome {
            Ok(answer) => answer,
            Err(error) => {
                let _ = self.svc.db(|s| s.finish_action(request, "unknown"));
                return Err(error);
            }
        };
        self.svc
            .db(|s| s.add_dialog(station, &question, &answer, now()))?;
        self.svc.db(|s| s.finish_action(request, "ok"))?;
        self.send_json(m, Value::String(answer), "ask", station)
            .await
    }

    // ---- timers -----------------------------------------------------------------------------

    async fn timer_worker(self: Arc<Self>, shutdown: CancellationToken) {
        let mut next_prune = std::time::Instant::now();
        loop {
            if std::time::Instant::now() >= next_prune {
                let days = self.svc.config.bot.audit_days;
                let _ = self.svc.db(|s| s.prune(days, now()));
                next_prune = std::time::Instant::now() + Duration::from_secs(3600);
            }
            let due = self.svc.db(|s| s.due_timers(now())).unwrap_or_default();
            for timer in due {
                let status = self.deliver(&timer).await;
                let _ = self.svc.db(|s| s.finish_timer(&timer.id, status));
            }
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
        }
    }

    async fn deliver(&self, timer: &crate::store::Timer) -> &'static str {
        if self.svc.require(timer.user_id, Role::Operator).is_err() {
            return "cancelled";
        }
        let Some(rt) = self.svc.station(&timer.station).cloned() else {
            return "unknown";
        };
        let late = now() - timer.due;
        let mut audio_status = "";
        if late <= 60.0 {
            let played = async {
                let wav = tokio::task::spawn_blocking(|| audio::effect("alarm", 3))
                    .await
                    .map_err(|_| BotError::Internal)??;
                rt.client.play(wav, &format!("timer-{}", timer.id)).await?;
                BotResult::Ok(())
            }
            .await;
            if played.is_err() {
                audio_status = " · звук недоступен";
            }
        }
        let mut lines = vec![safe(&format!("Время вышло!{audio_status}"), 300)];
        if late > 10.0 {
            lines.push(format!(
                "Уведомление доставлено с задержкой {} сек.",
                late as i64
            ));
        }
        let rows: Rows = vec![vec![
            btn("⏰ Таймеры", &format!("guide:{}:timer", timer.station)),
            btn("🏠 Главное меню", "home"),
        ]];
        let body = card("⏰ Таймер завершён", &lines, Some(&rt.label));
        match self
            .tg
            .send_message(timer.chat_id, &body, Some(markup(&rows)))
            .await
        {
            Ok(_) => "sent",
            Err(_) => {
                logging::warn("timer_delivery_unknown");
                "unknown"
            }
        }
    }
}
