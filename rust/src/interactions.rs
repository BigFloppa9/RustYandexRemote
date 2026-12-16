//! Opt-in, bounded intercom, host-camera monitoring, LED effects and voice-assistant theme sounds.
//! Nothing here records in the background after a restart.
use crate::{
    audio,
    errors::{BotError, BotResult},
    logging,
    presentation::{card, safe},
    service::{Service, StationRt},
    store::Role,
    telegram_api::{FileKind, TelegramClient},
    ui::{btn, markup, Rows},
    AudioJob, Error,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

const ACCEPT: [&str; 6] = ["прими", "ответь", "возьми трубку", "слушаю", "алло", "да"];
const DECLINE: [&str; 4] = ["отклони", "отбой", "сбрось", "не сейчас"];
const RING_SECONDS: u64 = 60;
const CALL_SECONDS: u64 = 1800;
const EFFECT_SECONDS: f64 = 600.0;
const FRAME_BYTES: usize = 64 * 48;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Session {
    pub user: i64,
    pub chat: i64,
    token: CancellationToken,
    handle: Mutex<Option<JoinHandle<()>>>,
    active: AtomicBool,
    end_requested: AtomicBool,
}

impl Session {
    fn new(user: i64, chat: i64) -> Arc<Self> {
        Arc::new(Self {
            user,
            chat,
            token: CancellationToken::new(),
            handle: Mutex::new(None),
            active: AtomicBool::new(false),
            end_requested: AtomicBool::new(false),
        })
    }

    async fn stop(&self) {
        self.token.cancel();
        let handle = lock(&self.handle).take();
        if let Some(handle) = handle {
            let _ = handle.await;
        }
    }
}

type Sessions = Mutex<HashMap<String, Arc<Session>>>;

/// Spoken phrase without the wake word and punctuation.
pub fn phrase(event: &Value) -> String {
    let text = event
        .get("transcript")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    let text = text.trim();
    let text = text.strip_prefix("алиса").unwrap_or(text);
    text.trim_matches(|c: char| matches!(c, ' ' | ',' | '.' | '!' | '?'))
        .to_owned()
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match (i as i64).rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

fn effect_color(name: &str, elapsed: f64) -> String {
    let (r, g, b) = match name {
        "rainbow" => hsv_to_rgb((elapsed / 6.0).rem_euclid(1.0), 1.0, 0.25),
        "police" => {
            if (elapsed * 2.0) as i64 % 2 == 1 {
                (0.25, 0.0, 0.0)
            } else {
                (0.0, 0.0, 0.25)
            }
        }
        _ => (0.0, 0.0, 0.04 + 0.2 * (1.0 + (elapsed * 3.0).sin()) / 2.0),
    };
    format!(
        "#{:02x}{:02x}{:02x}",
        (r * 255.0) as u8,
        (g * 255.0) as u8,
        (b * 255.0) as u8
    )
}

pub struct Interactions {
    svc: Arc<Service>,
    tg: Arc<TelegramClient>,
    calls: Sessions,
    guards: Sessions,
    lights: Sessions,
    themes: Sessions,
    voice_modules: Sessions,
    watchers: Mutex<Vec<JoinHandle<()>>>,
}

impl Interactions {
    pub fn new(svc: Arc<Service>, tg: Arc<TelegramClient>) -> Arc<Self> {
        Arc::new(Self {
            svc,
            tg,
            calls: Mutex::default(),
            guards: Mutex::default(),
            lights: Mutex::default(),
            themes: Mutex::default(),
            voice_modules: Mutex::default(),
            watchers: Mutex::default(),
        })
    }

    pub fn has_call(&self, station: &str) -> bool {
        lock(&self.calls).contains_key(station)
    }

    pub fn has_guard(&self, station: &str) -> bool {
        lock(&self.guards).contains_key(station)
    }

    pub async fn close(&self) {
        let mut sessions = Vec::new();
        for map in [&self.calls, &self.guards, &self.lights, &self.themes] {
            sessions.extend(lock(map).drain().map(|(_, s)| s));
        }
        for (_, session) in lock(&self.voice_modules).drain() {
            sessions.push(session);
        }
        for session in sessions {
            session.stop().await;
        }
        let watchers: Vec<_> = lock(&self.watchers).drain(..).collect();
        for watcher in watchers {
            watcher.abort();
            let _ = watcher.await;
        }
    }

    pub async fn notify(&self, chat: i64, station: &str, text: &str) {
        let lower = text.to_lowercase();
        let title = if lower.contains("интерком") {
            "📞 Интерком"
        } else if lower.contains("воспроизвед") || lower.contains("звука") {
            "🎧 Воспроизведение"
        } else {
            "📣 Уведомление"
        };
        let rows: Rows = vec![
            vec![btn("🏠 Главное меню", "home")],
            vec![btn("📞 Интерком", &format!("guide:{station}:call"))],
        ];
        let body = card(title, &[safe(text, 2000)], None);
        if self
            .tg
            .send_message(chat, &body, Some(markup(&rows)))
            .await
            .is_err()
        {
            logging::warn("notification_not_delivered");
        }
    }

    fn rt(&self, station: &str) -> BotResult<Arc<StationRt>> {
        self.svc
            .station(station)
            .cloned()
            .ok_or_else(|| BotError::invalid("Неизвестная станция"))
    }

    // ---- voice-assistant theme sounds -------------------------------------------------------

    pub async fn configure_theme(self: &Arc<Self>, user: i64, station: &str) -> BotResult<()> {
        self.svc.require(user, Role::Operator)?;
        let rt = self.rt(station)?;
        let old = lock(&self.themes).remove(station);
        if let Some(old) = old {
            old.stop().await;
        }
        let mut settings = self.svc.theme_settings(station);
        if settings.theme == "off" {
            return Ok(());
        }
        if !rt
            .client
            .device()
            .await?
            .features
            .contains("owner.speech.phase.v1")
        {
            return Err(Error::Capability.into());
        }
        settings.user = Some(user);
        self.svc.save_theme(station, &settings)?;
        let session = Session::new(user, user);
        lock(&self.themes).insert(station.to_owned(), session.clone());
        let this = self.clone();
        let task_session = session.clone();
        *lock(&session.handle) = Some(tokio::spawn(async move {
            this.theme_task(rt, task_session).await;
        }));
        Ok(())
    }

    pub async fn restore_themes(self: &Arc<Self>) {
        for rt in &self.svc.stations {
            let settings = self.svc.theme_settings(&rt.id);
            if let (Some(user), true) = (settings.user, settings.theme != "off") {
                if self.configure_theme(user, &rt.id).await.is_err() {
                    logging::warn("theme_not_restored");
                }
            }
        }
    }

    pub async fn restore_voice_modules(self: &Arc<Self>) {
        let owner = self.svc.config.bot.owner_id;
        for rt in &self.svc.stations {
            if self.svc.modules.voice_enabled(&rt.id).unwrap_or(false) {
                if let Err(err) = self.sync_voice_modules(&rt.id, owner).await {
                    logging::warn(&format!("voice_modules_not_restored type={}", err));
                }
            }
        }
    }

    pub async fn sync_voice_modules(self: &Arc<Self>, station: &str, user: i64) -> BotResult<()> {
        let old = lock(&self.voice_modules).remove(station);
        if let Some(old) = old {
            old.stop().await;
        }
        if !self.svc.modules.voice_enabled(station)? {
            return Ok(());
        }
        let session = Session::new(user, user);
        lock(&self.voice_modules).insert(station.to_owned(), session.clone());
        let this = self.clone();
        let station_id = station.to_owned();
        let task_session = session.clone();
        *lock(&session.handle) = Some(tokio::spawn(async move {
            this.voice_modules_task(&station_id, task_session).await;
        }));
        Ok(())
    }

    async fn voice_modules_task(self: Arc<Self>, station: &str, session: Arc<Session>) {
        let outcome = self.voice_modules_loop(station, &session).await;
        if outcome.is_err() {
            logging::warn("voice_modules_stopped");
        }
        let mut voice = lock(&self.voice_modules);
        if voice.get(station).is_some_and(|s| Arc::ptr_eq(s, &session)) {
            voice.remove(station);
        }
    }

    async fn voice_modules_loop(&self, station: &str, session: &Session) -> BotResult<()> {
        let rt = self.rt(station)?;
        loop {
            if self.has_call(station) {
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
            match rt.client.alice_command().await {
                Ok(event) => {
                    let text = phrase(&event);
                    if text.is_empty() {
                        continue;
                    }
                    let action = self
                        .svc
                        .modules
                        .match_voice(station, &text)?
                        .filter(|a| !a.confirm);
                    let Some(action) = action else { continue };
                    if !self.svc.module_role_allowed(session.user, &action)? {
                        continue;
                    }
                    if action.silence {
                        let _ = rt.client.stop_audio().await;
                    }
                    let _lock = rt.op.lock().await;
                    if let Err(err) = self.svc.run_module(&rt, &action.id).await {
                        logging::warn(&format!("voice_module_failed id={} type={}", action.id, err));
                    }
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }
    }

    async fn theme_task(self: Arc<Self>, rt: Arc<StationRt>, session: Arc<Session>) {
        let outcome = tokio::select! {
            () = session.token.cancelled() => Ok(()),
            result = self.theme_loop(&rt, &session) => result,
        };
        if outcome.is_err() {
            logging::warn("theme_stopped");
        }
        let mut themes = lock(&self.themes);
        if themes.get(&rt.id).is_some_and(|s| Arc::ptr_eq(s, &session)) {
            themes.remove(&rt.id);
        }
    }

    async fn theme_loop(&self, rt: &Arc<StationRt>, session: &Session) -> BotResult<()> {
        let (mut previous, mut failures): (Option<String>, u8) = (None, 0);
        loop {
            self.svc.require(session.user, Role::Operator)?;
            match rt.client.owner_status(true).await {
                Ok(event) => {
                    let phase = event
                        .get("phase")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let settings = self.svc.theme_settings(&rt.id);
                    let fresh = event.get("initial_snapshot") == Some(&Value::Bool(false));
                    if let Some(now) = phase.as_deref() {
                        if matches!(now, "listening" | "speaking")
                            && previous.is_some()
                            && previous.as_deref() != Some(now)
                            && fresh
                        {
                            let kind = if now == "listening" { "ask" } else { "reply" };
                            let wanted = if kind == "ask" {
                                settings.ask
                            } else {
                                settings.reply
                            };
                            if wanted && !self.has_call(&rt.id) {
                                let _lock = rt.op.lock().await;
                                self.svc.require(session.user, Role::Operator)?;
                                let busy = rt
                                    .client
                                    .audio_jobs()
                                    .await?
                                    .iter()
                                    .any(|j| matches!(j.state.as_str(), "queued" | "playing"));
                                if !busy {
                                    self.svc.theme_sound(rt, kind).await?;
                                }
                            }
                        }
                    }
                    if !matches!(phase.as_deref(), Some("unknown" | "recognition") | None) {
                        previous = phase;
                    }
                    failures = 0;
                }
                Err(error) => {
                    failures += 1;
                    if failures >= 3 {
                        return Err(error.into());
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    // ---- playback result watcher ------------------------------------------------------------

    pub fn watch_audio(self: &Arc<Self>, chat: i64, station: &str, job: &str) {
        let this = self.clone();
        let (station, job) = (station.to_owned(), job.to_owned());
        let handle = tokio::spawn(async move { this.audio_watch(chat, &station, &job).await });
        let mut watchers = lock(&self.watchers);
        watchers.retain(|h| !h.is_finished());
        watchers.push(handle);
    }

    async fn audio_watch(&self, chat: i64, station: &str, job: &str) {
        let Ok(rt) = self.rt(station) else { return };
        for _ in 0..620 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let result: Result<AudioJob, Error> = rt.client.audio_status(job).await;
            match result {
                Ok(done) if !matches!(done.state.as_str(), "queued" | "playing") => {
                    let label = match done.state.as_str() {
                        "succeeded" => "Воспроизведение завершено",
                        "cancelled" => "Воспроизведение остановлено",
                        "failed" => "Ошибка воспроизведения",
                        _ => "Воспроизведение прервано перезапуском LUNA",
                    };
                    let tail = if done.cleanup == "complete" {
                        "; временный файл удалён"
                    } else {
                        "; очистка файла не подтверждена"
                    };
                    self.notify(chat, station, &format!("{label}{tail}")).await;
                    return;
                }
                Ok(_) => {}
                Err(_) => {
                    logging::warn("audio_result_unknown");
                    self.notify(
                        chat,
                        station,
                        "Связь потеряна: результат звука неизвестен. /audio_jobs",
                    )
                    .await;
                    return;
                }
            }
        }
        self.notify(
            chat,
            station,
            "Результат воспроизведения не подтверждён; /audio_jobs",
        )
        .await;
    }

    // ---- commands ---------------------------------------------------------------------------

    pub async fn command(
        self: &Arc<Self>,
        chat: i64,
        user: i64,
        station: &str,
        command: &str,
        args: &[String],
    ) -> BotResult<()> {
        self.svc.require(user, Role::Operator)?;
        let rt = self.rt(station)?;
        match command {
            "led_effect" => {
                let [name] = args else {
                    return Err(BotError::invalid(
                        "/led_effect rainbow|pulse|police|off — до 10 минут",
                    ));
                };
                if !matches!(name.as_str(), "rainbow" | "pulse" | "police" | "off") {
                    return Err(BotError::invalid(
                        "/led_effect rainbow|pulse|police|off — до 10 минут",
                    ));
                }
                let old = lock(&self.lights).remove(station);
                if let Some(old) = old {
                    if old.user != user {
                        self.svc.require(user, Role::Owner)?;
                    }
                    old.stop().await;
                }
                if name == "off" {
                    rt.client.led("ring", None).await?;
                } else {
                    let session = Session::new(user, chat);
                    lock(&self.lights).insert(station.to_owned(), session.clone());
                    let (this, name, task_rt, task_session) =
                        (self.clone(), name.clone(), rt.clone(), session.clone());
                    *lock(&session.handle) = Some(tokio::spawn(async move {
                        this.light_task(task_rt, task_session, &name).await;
                    }));
                }
                self.notify(chat, station, "Эффект подсветки обновлён")
                    .await;
            }
            "call" => {
                if self.has_call(station) {
                    return Err(BotError::invalid("На этой станции уже есть интерком"));
                }
                let device = rt.client.device().await?;
                if !device.features.contains("audio.jobs.v1")
                    || !device.features.contains("microphone.capture")
                {
                    return Err(Error::Capability.into());
                }
                let ring = tokio::task::spawn_blocking(|| audio::effect("ringtone", 3))
                    .await
                    .map_err(|_| BotError::Internal)??;
                rt.client
                    .play(ring, &uuid::Uuid::new_v4().simple().to_string())
                    .await?;
                let session = Session::new(user, chat);
                {
                    let mut calls = lock(&self.calls);
                    if calls.contains_key(station) {
                        return Err(BotError::invalid("На этой станции уже есть интерком"));
                    }
                    calls.insert(station.to_owned(), session.clone());
                }
                let (this, task_rt, task_session) = (self.clone(), rt.clone(), session.clone());
                *lock(&session.handle) = Some(tokio::spawn(async move {
                    this.intercom_task(task_rt, task_session).await;
                }));
                self.notify(chat, station, "📞 Интерком: ожидание ответа 60 секунд. /answer или «Алиса, ответь». /hangup — завершить. Запись начнётся после приёма.").await;
            }
            "answer" | "hangup" => {
                let session = lock(&self.calls)
                    .get(station)
                    .cloned()
                    .ok_or_else(|| BotError::invalid("На станции нет интеркома"))?;
                if session.user != user {
                    self.svc.require(user, Role::Owner)?;
                }
                if command == "answer" {
                    session.active.store(true, Ordering::SeqCst);
                    self.notify(
                        chat,
                        station,
                        "Интерком принят; запись комнаты активна. /hangup — завершить",
                    )
                    .await;
                } else {
                    session.stop().await;
                    lock(&self.calls).remove(station);
                    let _ = rt.client.stop_audio().await;
                    self.notify(chat, station, "Интерком завершён").await;
                }
            }
            "guard" => {
                match args {
                    [state] if state == "off" => {
                        let session = lock(&self.guards).remove(station);
                        if let Some(session) = session {
                            if session.user != user {
                                self.svc.require(user, Role::Owner)?;
                            }
                            session.stop().await;
                        }
                        self.notify(chat, station, "Охрана выключена").await;
                        return Ok(());
                    }
                    [state] if state == "on" => {}
                    _ => return Err(BotError::invalid("/guard on|off")),
                }
                if rt.camera_input.is_empty() {
                    return Err(BotError::unavailable(
                        "Не настроена camera_input — камера хоста",
                    ));
                }
                let session = Session::new(user, chat);
                {
                    let mut guards = lock(&self.guards);
                    if guards.contains_key(station) {
                        return Err(BotError::invalid("Охрана уже включена"));
                    }
                    guards.insert(station.to_owned(), session.clone());
                }
                let (this, task_rt, task_session) = (self.clone(), rt.clone(), session.clone());
                *lock(&session.handle) = Some(tokio::spawn(async move {
                    this.guard_task(task_rt, task_session).await;
                }));
                self.notify(chat, station, "Охрана включена: анализ камеры хоста, снимок при изменениях. /guard off. После перезапуска остаётся выключенной.").await;
            }
            _ => return Err(BotError::invalid("Неизвестная команда")),
        }
        Ok(())
    }

    // ---- intercom ---------------------------------------------------------------------------

    async fn intercom_task(self: Arc<Self>, rt: Arc<StationRt>, session: Arc<Session>) {
        let voice: Arc<Mutex<Option<JoinHandle<()>>>> = Arc::default();
        let voice_token = session.token.child_token();
        let outcome = tokio::select! {
            () = session.token.cancelled() => Ok(()),
            result = self.intercom_body(&rt, &session, &voice, &voice_token) => result,
        };
        if outcome.is_err() {
            logging::warn("intercom_stopped");
            self.notify(
                session.chat,
                &rt.id,
                "Интерком остановлен: связь или доступ недоступны",
            )
            .await;
        }
        voice_token.cancel();
        let handle = lock(&voice).take();
        if let Some(handle) = handle {
            let _ = handle.await;
        }
        {
            let mut calls = lock(&self.calls);
            if calls.get(&rt.id).is_some_and(|s| Arc::ptr_eq(s, &session)) {
                calls.remove(&rt.id);
            }
        }
        let _ = rt.client.stop_audio().await;
    }

    async fn intercom_body(
        &self,
        rt: &Arc<StationRt>,
        session: &Arc<Session>,
        voice: &Arc<Mutex<Option<JoinHandle<()>>>>,
        voice_token: &CancellationToken,
    ) -> BotResult<()> {
        let (chat, station) = (session.chat, rt.id.as_str());
        let deadline = Instant::now() + Duration::from_secs(RING_SECONDS);
        while !session.active.load(Ordering::SeqCst) && Instant::now() < deadline {
            self.svc.require(session.user, Role::Operator)?;
            match rt.client.alice_command().await {
                Ok(event) => {
                    let said = phrase(&event);
                    if DECLINE.contains(&said.as_str()) {
                        self.notify(chat, station, "На станции отклонили интерком")
                            .await;
                        return Ok(());
                    }
                    if ACCEPT.contains(&said.as_str()) {
                        session.active.store(true, Ordering::SeqCst);
                    }
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }
        if !session.active.load(Ordering::SeqCst) {
            self.notify(chat, station, "Нет ответа: интерком завершён")
                .await;
            return Ok(());
        }
        let _ = rt.client.stop_audio().await;
        {
            let (svc, rt, session, token) = (
                self.svc.clone(),
                rt.clone(),
                session.clone(),
                voice_token.clone(),
            );
            *lock(voice) = Some(tokio::spawn(async move {
                tokio::select! {
                    () = token.cancelled() => {}
                    () = Self::voice_hangup(svc, rt, session) => {}
                }
            }));
        }
        self.notify(
            chat,
            station,
            "🎙 Интерком активен: фрагменты по 5 секунд; голосовые и /tts — на станцию. /hangup",
        )
        .await;
        let deadline = Instant::now() + Duration::from_secs(CALL_SECONDS);
        while Instant::now() < deadline && !session.end_requested.load(Ordering::SeqCst) {
            self.svc.require(session.user, Role::Operator)?;
            // Explicit actions may enter between chunks; no global device lock is held.
            let wav = {
                let _lock = rt.op.lock().await;
                self.svc.require(session.user, Role::Operator)?;
                // Skip capture while our own voice plays so the caller does not hear feedback.
                let playing = rt
                    .client
                    .audio_jobs()
                    .await?
                    .iter()
                    .any(|j| matches!(j.state.as_str(), "queued" | "playing"));
                if playing {
                    None
                } else {
                    Some(rt.client.record(5, None).await?)
                }
            };
            let Some(wav) = wav else {
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            };
            if audio::wav_duration(&wav).unwrap_or(0.0) < 4.0 {
                self.notify(chat, station, "Интерком остановлен: станция вернула слишком короткий фрагмент микрофона. Проверьте запись и повторите вызов.").await;
                return Ok(());
            }
            self.tg
                .send_file(
                    FileKind::Audio,
                    chat,
                    wav,
                    "intercom.wav",
                    &format!("Интерком · {}", safe(&rt.label, 300)),
                    None,
                )
                .await
                .map_err(|_| BotError::Transport("Telegram недоступен".into()))?;
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Ok(())
    }

    async fn voice_hangup(svc: Arc<Service>, rt: Arc<StationRt>, session: Arc<Session>) {
        while !session.end_requested.load(Ordering::SeqCst) {
            if svc.require(session.user, Role::Operator).is_err() {
                return;
            }
            match rt.client.alice_command().await {
                Ok(event) => {
                    if DECLINE.contains(&phrase(&event).as_str()) {
                        session.end_requested.store(true, Ordering::SeqCst);
                    }
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }
    }

    // ---- LED effect -------------------------------------------------------------------------

    async fn light_task(self: Arc<Self>, rt: Arc<StationRt>, session: Arc<Session>, name: &str) {
        let started = Instant::now();
        let body = async {
            loop {
                let elapsed = started.elapsed().as_secs_f64();
                if elapsed >= EFFECT_SECONDS {
                    return Ok::<(), BotError>(());
                }
                self.svc.require(session.user, Role::Operator)?;
                {
                    let _lock = rt.op.lock().await;
                    rt.client
                        .led("ring", Some(&effect_color(name, elapsed)))
                        .await?;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        };
        let outcome = tokio::select! {
            () = session.token.cancelled() => Ok(()),
            result = body => result,
        };
        if outcome.is_err() {
            logging::warn("led_effect_stopped");
        }
        {
            let mut lights = lock(&self.lights);
            if lights.get(&rt.id).is_some_and(|s| Arc::ptr_eq(s, &session)) {
                lights.remove(&rt.id);
            }
        }
        let _ = rt.client.led("ring", None).await;
    }

    // ---- guard ------------------------------------------------------------------------------

    async fn guard_task(self: Arc<Self>, rt: Arc<StationRt>, session: Arc<Session>) {
        let outcome = tokio::select! {
            () = session.token.cancelled() => Ok(()),
            result = self.guard_loop(&rt, &session) => result,
        };
        if outcome.is_err() {
            logging::warn("guard_stopped");
            self.notify(
                session.chat,
                &rt.id,
                "Охрана остановлена: камера, связь или доступ недоступны",
            )
            .await;
        }
        let mut guards = lock(&self.guards);
        if guards.get(&rt.id).is_some_and(|s| Arc::ptr_eq(s, &session)) {
            guards.remove(&rt.id);
        }
    }

    async fn guard_loop(&self, rt: &Arc<StationRt>, session: &Session) -> BotResult<()> {
        let (mut previous, mut streak): (Option<Vec<u8>>, u32) = (None, 0);
        let mut last_alert: Option<Instant> = None;
        loop {
            self.svc.require(session.user, Role::Operator)?;
            let raw = audio::process(
                "ffmpeg",
                &[
                    "-nostdin",
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-i",
                    &rt.camera_input,
                    "-frames:v",
                    "1",
                    "-vf",
                    "scale=64:48,format=gray",
                    "-f",
                    "rawvideo",
                    "pipe:1",
                ],
                Vec::new(),
                FRAME_BYTES,
                Duration::from_secs(15),
            )
            .await?;
            if raw.len() != FRAME_BYTES {
                return Err(BotError::unavailable("Камера вернула неполный кадр"));
            }
            let changed = previous.as_ref().is_some_and(|old| {
                let total: u64 = raw
                    .iter()
                    .zip(old)
                    .map(|(a, b)| u64::from(a.abs_diff(*b)))
                    .sum();
                total as f64 / raw.len() as f64 > 12.0
            });
            streak = if changed { streak + 1 } else { 0 };
            previous = Some(raw);
            if streak >= 2 && last_alert.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
                self.svc.require(session.user, Role::Operator)?;
                let frame = self.svc.snapshot(rt).await?;
                self.tg
                    .send_file(
                        FileKind::Photo,
                        session.chat,
                        frame,
                        "motion.jpg",
                        &format!(
                            "⚠️ Изменение изображения камеры хоста · {}",
                            safe(&rt.label, 300)
                        ),
                        None,
                    )
                    .await
                    .map_err(|_| BotError::Transport("Telegram недоступен".into()))?;
                last_alert = Some(Instant::now());
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
}
