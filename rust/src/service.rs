//! Authorised command execution shared by Telegram handlers and background sessions.
//!
//! Every physical action is checked against the caller's role twice (before and after the station
//! lock), recorded in the action journal, and mapped to a device capability exposed by LUNA.
use crate::{
    assets::{self, Assets},
    audio,
    config::Config,
    discovery, display,
    errors::{BotError, BotResult},
    gate::Gate,
    modules::{module_example, Action, Modules},
    store::{Role, Store, StoreError},
    Luna,
};
use serde_json::{json, Map, Value};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const READ_ONLY: [&str; 12] = [
    "status",
    "health",
    "capabilities",
    "volume_get",
    "clock_get",
    "plugins",
    "media_get",
    "modules",
    "custom",
    "scripts",
    "module_get",
    "voice_triggers",
];
pub const OWNER_ONLY: [&str; 26] = [
    "invoke",
    "shell",
    "run_script",
    "custom",
    "custom_add",
    "upload_script",
    "script_delete",
    "firmware",
    "backup",
    "restore",
    "restore_legacy",
    "cleanup",
    "sound_delete",
    "discover",
    "module_enable",
    "module_perm_toggle",
    "module_delete",
    "module_cfg_set",
    "module_cfg_toggle",
    "module_cfg_reset",
    "module_voice_set",
    "module_cmd_set",
    "module_silence_toggle",
    "module_confirm_toggle",
    "module_example",
    "voice_triggers",
];
const NAVIGATION: [&str; 8] = [
    "sounds",
    "scripts",
    "firmware",
    "microphones",
    "audio_jobs",
    "network",
    "system",
    "fastfetch",
];
const NAVIGATION_WITH_MODULES: [&str; 9] = [
    "sounds",
    "scripts",
    "modules",
    "firmware",
    "microphones",
    "audio_jobs",
    "network",
    "system",
    "fastfetch",
];
pub const THEMES: [&str; 5] = ["yandex", "windows", "cyberpunk", "portal", "mario"];
const PHOTO_LIMIT: usize = 4 * 1024 * 1024;
const VIDEO_LIMIT: usize = 20 * 1024 * 1024;

/// Result of an action: structured data for cards or raw bytes for file replies.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    Json(Value),
    Bytes(Vec<u8>),
}

impl Output {
    fn text(value: &str) -> Self {
        Self::Json(Value::String(value.to_owned()))
    }
}

pub struct StationRt {
    pub id: String,
    pub label: String,
    pub camera_input: String,
    pub allow_owner_tools: bool,
    pub client: Luna,
    /// Serialises physical operations per station, not across devices.
    pub op: tokio::sync::Mutex<()>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeSettings {
    pub theme: String,
    pub ask: bool,
    pub reply: bool,
    pub user: Option<i64>,
}

impl ThemeSettings {
    fn defaults() -> Self {
        Self {
            theme: "off".into(),
            ask: true,
            reply: false,
            user: None,
        }
    }
    fn to_json(&self) -> Value {
        let mut value = json!({"theme": self.theme, "ask": self.ask, "reply": self.reply});
        if let Some(user) = self.user {
            value["user"] = json!(user);
        }
        value
    }
}

pub struct Service {
    pub config: Config,
    pub store: Mutex<Store>,
    pub stations: Vec<Arc<StationRt>>,
    pub assets: Arc<Assets>,
    pub modules: Modules,
    pub gate: Gate,
    pub started_at: f64,
}

pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn digits(value: &str) -> Option<u64> {
    if value.is_empty() || value.len() > 18 || !value.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn key() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn accepted(value: &Value) -> bool {
    value.get("status").and_then(Value::as_str) == Some("accepted")
        || matches!(
            value.get("state").and_then(Value::as_str),
            Some("queued" | "playing")
        )
}

fn jobs(value: Vec<crate::AudioJob>) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn job(value: crate::AudioJob) -> Output {
    Output::Json(serde_json::to_value(value).unwrap_or(Value::Null))
}

impl Service {
    pub fn new(config: Config) -> BotResult<Self> {
        let state = config.bot.state_dir.clone();
        std::fs::create_dir_all(&state).map_err(|_| BotError::Internal)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700));
        }
        let store = Store::open(&state.join("stationbot.db"), config.bot.owner_id)?;
        let assets = Arc::new(Assets::new(&state)?);
        let modules = Modules::new(Arc::clone(&assets));
        let mut stations = Vec::new();
        for item in &config.stations {
            let token = if item.token_env.is_empty() {
                None
            } else {
                Some(
                    std::env::var(&item.token_env)
                        .map_err(|_| BotError::Invalid("Не задан токен LUNA в окружении".into()))?,
                )
            };
            let client = Luna::new(&item.url, &item.expected_model, token)?
                .with_owner_tools(item.allow_owner_tools)
                .with_packages(item.allow_packages);
            stations.push(Arc::new(StationRt {
                id: item.id.clone(),
                label: item.label.clone(),
                camera_input: item.camera_input.clone(),
                allow_owner_tools: item.allow_owner_tools,
                client,
                op: tokio::sync::Mutex::new(()),
            }));
        }
        Ok(Self {
            config,
            store: Mutex::new(store),
            stations,
            assets,
            modules,
            gate: Gate::default(),
            started_at: now(),
        })
    }

    pub fn module_role_allowed(&self, user: i64, action: &Action) -> BotResult<bool> {
        Ok(match self.role(user)? {
            Some(Role::Owner) => true,
            Some(Role::Operator) => action.allow_operator,
            Some(Role::Viewer) => action.allow_viewer,
            None => false,
        })
    }

    pub fn module_run_allowed(&self, user: i64, action: &Action) -> BotResult<bool> {
        Ok(match self.role(user)? {
            Some(Role::Owner) => true,
            Some(Role::Operator) => action.allow_operator && action.run_operator,
            Some(Role::Viewer) => action.allow_viewer && action.run_viewer,
            None => false,
        })
    }

    pub fn module_list(&self, station: &str, user: i64) -> BotResult<Value> {
        let mut items = Vec::new();
        for entry in self.modules.list_public(station)? {
            let id = entry
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if let Some(action) = self.modules.get(station, id)? {
                if self.module_role_allowed(user, &action)? {
                    let mut entry = entry;
                    entry["can_run"] = json!(self.module_run_allowed(user, &action)?);
                    items.push(entry);
                }
            }
        }
        Ok(json!({
            "voice_enabled": self.modules.voice_enabled(station)?,
            "items": items,
        }))
    }

    pub(crate) async fn run_module(&self, rt: &StationRt, action_id: &str) -> BotResult<Value> {
        let action = self
            .modules
            .get(&rt.id, action_id)?
            .ok_or_else(|| BotError::invalid("Модуль не найден"))?;
        if !action.enabled {
            return Err(BotError::invalid("Модуль выключен"));
        }
        let source = action.command();
        let name = action
            .file
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("module.sh");
        Ok(rt.client.run_script(name, &source).await?)
    }

    pub fn station(&self, id: &str) -> Option<&Arc<StationRt>> {
        self.stations.iter().find(|s| s.id == id)
    }

    pub fn default_station(&self) -> &Arc<StationRt> {
        &self.stations[0]
    }

    /// Run a short store operation. The lock is never held across an await point.
    pub fn db<R>(&self, f: impl FnOnce(&mut Store) -> Result<R, StoreError>) -> BotResult<R> {
        let mut guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard).map_err(Into::into)
    }

    pub fn role(&self, user: i64) -> BotResult<Option<Role>> {
        self.db(|s| s.role(user))
    }

    pub fn require(&self, user: i64, minimum: Role) -> BotResult<()> {
        self.db(|s| s.require(user, minimum))
    }

    pub fn station_for(&self, user: i64) -> BotResult<String> {
        let default = self.default_station().id.clone();
        let selected = self.db(|s| s.selected(user, &default))?;
        Ok(if self.station(&selected).is_some() {
            selected
        } else {
            default
        })
    }

    pub fn minimum_role(action: &str) -> Role {
        if READ_ONLY.contains(&action) || action == "module_run" {
            Role::Viewer
        } else if OWNER_ONLY.contains(&action) {
            Role::Owner
        } else {
            Role::Operator
        }
    }

    pub async fn run(
        &self,
        user: i64,
        station: &str,
        action: &str,
        args: &[String],
        request: &str,
        payload: Option<Vec<u8>>,
    ) -> BotResult<Output> {
        let rt = self
            .station(station)
            .ok_or_else(|| BotError::invalid("Неизвестная станция"))?
            .clone();
        let minimum = Self::minimum_role(action);
        self.require(user, minimum)?;
        let navigation =
            payload.is_none()
                && (READ_ONLY.contains(&action) || NAVIGATION_WITH_MODULES.contains(&action));
        let _permit = self
            .gate
            .acquire(
                user,
                !navigation,
                Duration::from_secs_f64(self.config.bot.rate_seconds),
                Instant::now(),
            )
            .ok_or_else(|| BotError::invalid("Дождитесь завершения предыдущей команды"))?;
        if !self.db(|s| s.begin_action(request, user, station, action, now()))? {
            return Err(BotError::invalid(
                "Эта команда уже обработана; повторное выполнение заблокировано",
            ));
        }
        let result = async {
            let _station_lock = rt.op.lock().await;
            // Revocation while queued must take effect before touching the station.
            self.require(user, minimum)?;
            self.execute(user, &rt, action, args, payload).await
        }
        .await;
        let status = match &result {
            Ok(Output::Json(value)) if accepted(value) => "accepted",
            Ok(_) => "ok",
            Err(BotError::Transport(_)) if READ_ONLY.contains(&action) => "failed",
            Err(BotError::Transport(_) | BotError::Internal) => "unknown",
            Err(_) => "failed",
        };
        self.db(|s| s.finish_action(request, status))?;
        result
    }

    pub fn theme_settings(&self, station: &str) -> ThemeSettings {
        let parse = || -> Option<ThemeSettings> {
            let data = self
                .assets
                .get("settings", &format!("theme-{station}.json"))
                .ok()?;
            let value: Value = serde_json::from_slice(&data).ok()?;
            let object = value.as_object()?;
            let theme = object.get("theme")?.as_str()?;
            if theme != "off" && !THEMES.contains(&theme) {
                return None;
            }
            let flag = |name: &str, default: bool| match object.get(name) {
                None => Some(default),
                Some(Value::Bool(b)) => Some(*b),
                _ => None,
            };
            Some(ThemeSettings {
                theme: theme.to_owned(),
                ask: flag("ask", true)?,
                reply: flag("reply", false)?,
                user: object.get("user").and_then(Value::as_i64),
            })
        };
        parse().unwrap_or_else(ThemeSettings::defaults)
    }

    pub fn save_theme(&self, station: &str, settings: &ThemeSettings) -> BotResult<()> {
        self.assets.put(
            "settings",
            &format!("theme-{station}.json"),
            settings.to_json().to_string().as_bytes(),
            true,
        )?;
        Ok(())
    }

    /// Short feedback sound for the voice-assistant phase; imported 2.7 samples win over synthesis.
    pub async fn theme_sound(&self, rt: &StationRt, kind: &str) -> BotResult<Output> {
        let settings = self.theme_settings(&rt.id);
        let name = settings.theme.as_str();
        if name == "off" {
            return Ok(Output::text("Звуковая тема выключена"));
        }
        let (ask, reply) = match name {
            "windows" => ("winxp.wav", "win_error.wav"),
            "cyberpunk" => ("discord.wav", "vine_boom.wav"),
            "portal" => ("what.wav", "metal_pipe.wav"),
            "mario" => ("airhorn.wav", "bruh.wav"),
            _ => ("call_connected.wav", "call_ended.wav"),
        };
        let sample = if kind == "reply" { reply } else { ask };
        let sound = match self.assets.get("sounds", sample) {
            Ok(source) => match audio::convert(source).await {
                Ok(wav) => wav,
                Err(_) => audio::effect(name, 1)?,
            },
            Err(_) => audio::effect(name, 1)?,
        };
        Ok(job(rt
            .client
            .play(sound, &format!("theme-{}", key()))
            .await?))
    }

    async fn execute(
        &self,
        user: i64,
        rt: &StationRt,
        action: &str,
        args: &[String],
        payload: Option<Vec<u8>>,
    ) -> BotResult<Output> {
        let client = &rt.client;
        let arg = |i: usize| args.get(i).map(String::as_str);
        match action {
            "capabilities" => {
                let d = client.device().await?;
                let mut features: Vec<_> = d.features.iter().cloned().collect();
                features.sort();
                let (ring, logo) = d
                    .led
                    .as_ref()
                    .map_or((0, 0), |t| (t.ring_count, t.logo_count));
                Ok(Output::Json(
                    json!({"model": d.model, "architecture": d.architecture,
                    "features": features, "ring_count": ring, "logo_count": logo}),
                ))
            }
            "status" => {
                let d = client.device().await?;
                Ok(Output::Json(
                    json!({"station": rt.label, "model": d.model, "online": true,
                    "runtime_version": env!("CARGO_PKG_VERSION")}),
                ))
            }
            "health" => {
                let d = client.device().await?;
                Ok(Output::Json(
                    json!({"model": d.model, "sensors": client.sensors().await?}),
                ))
            }
            "volume_get" => Ok(Output::Json(json!({"percent": client.volume().await?}))),
            "volume" => {
                let percent = match args {
                    [value] => digits(value).filter(|n| *n <= 100),
                    _ => None,
                }
                .ok_or_else(|| BotError::invalid("/volume 0–100"))?;
                Ok(Output::Json(
                    json!({"percent": client.set_volume(percent as u8).await?}),
                ))
            }
            "led" => {
                let [zone, color] = args else {
                    return Err(BotError::invalid("/led ring|logo #RRGGBB|off"));
                };
                client
                    .led(zone, if color == "off" { None } else { Some(color) })
                    .await?;
                Ok(Output::text("Подсветка: команда LUNA выполнена"))
            }
            "clock" | "clock_get" => {
                if action == "clock" && args.len() != 1 {
                    return Err(BotError::invalid("/clock ЧЧ:ММ|off"));
                }
                match arg(0) {
                    None => Ok(Output::Json(client.clock_status().await?)),
                    Some("off") => Ok(Output::Json(client.set_clock(None).await?)),
                    Some(time) => Ok(Output::Json(client.set_clock(Some(time)).await?)),
                }
            }
            "microphones" => Ok(Output::Json(Value::Array(
                client.microphone_devices().await?,
            ))),
            "record" => {
                let seconds = match args.len() {
                    1 | 2 => digits(&args[0]),
                    _ => None,
                }
                .ok_or_else(|| BotError::invalid("/record 1–30 [microphone_id]"))?;
                if !(1..=30).contains(&seconds) {
                    return Err(BotError::invalid("Длительность записи: 1–30 секунд"));
                }
                Ok(Output::Bytes(client.record(seconds as u8, arg(1)).await?))
            }
            "audio_test" => Ok(Output::Json(client.audio_test().await?)),
            "plugins" => {
                let list = client.plugins().await?;
                Ok(Output::Json(Value::Array(
                    list.iter()
                        .map(|p| {
                            json!({"id": p.pointer("/manifest/id"), "enabled": p.get("enabled"),
                                "compatible": p.get("compatible"), "running": p.get("running")})
                        })
                        .collect(),
                )))
            }
            "invoke" => {
                let [plugin] = args else {
                    return Err(BotError::invalid("/invoke plugin_id"));
                };
                Ok(Output::Json(client.invoke_plugin(plugin).await?))
            }
            "media" | "media_get" => {
                if action == "media" && args.len() != 1 {
                    return Err(BotError::invalid("/media pause|resume|next|previous"));
                }
                Ok(Output::Json(client.media(arg(0)).await?))
            }
            "screen" => self.screen(rt, args).await,
            "play_upload" => {
                let data = payload.ok_or_else(|| BotError::invalid("Нужно аудиовложение"))?;
                let wav = audio::convert(data).await?;
                Ok(job(client.play(wav, &key()).await?))
            }
            "sound_add" => {
                let (Some(data), [name]) = (payload, args) else {
                    return Err(BotError::invalid("Подпись к MP3/WAV: /sound_add name.wav"));
                };
                let wav = audio::convert(data).await?;
                Ok(Output::Json(self.assets.put(
                    "sounds",
                    assets::filename(name)?,
                    &wav,
                    false,
                )?))
            }
            "modules" | "scripts" | "custom" if payload.is_none() => {
                Ok(Output::Json(self.module_list(&rt.id, user)?))
            }
            "sounds" | "firmware" if payload.is_none() => {
                let items = self.assets.inventory(Some(action))?;
                Ok(Output::Json(Value::Array(
                    items
                        .into_iter()
                        .map(|i| json!({"kind": i.kind, "name": i.name, "bytes": i.bytes}))
                        .collect(),
                )))
            }
            "play" => {
                let [name] = args else {
                    return Err(BotError::invalid("/play имя.wav"));
                };
                let mut data = self.assets.get("sounds", name)?;
                if !data.starts_with(b"RIFF") {
                    data = audio::convert(data).await?;
                }
                Ok(job(client.play(data, &key()).await?))
            }
            "sound_delete" | "script_delete" => {
                let [name] = args else {
                    return Err(BotError::invalid("Укажите имя файла"));
                };
                if action == "script_delete" {
                    self.modules.delete_by_file(&rt.id, name)?;
                }
                if action == "script_delete" && rt.allow_owner_tools {
                    let files = client.owner_files().await?;
                    if files.iter().any(|f| {
                        f.get("kind").and_then(Value::as_str) == Some("scripts")
                            && f.get("name").and_then(Value::as_str) == Some(name)
                    }) {
                        client
                            .owner_delete("scripts", assets::filename(name)?)
                            .await?;
                    }
                }
                self.assets.delete(
                    if action == "sound_delete" {
                        "sounds"
                    } else {
                        "scripts"
                    },
                    name,
                )?;
                Ok(Output::text("Файл удалён"))
            }
            "tts" => {
                let wav = audio::tts(&args.join(" ")).await?;
                Ok(job(client.play(wav, &key()).await?))
            }
            "theme_test" => self.theme_sound(rt, "ask").await,
            "ban" => {
                let sound = match self.assets.get("sounds", "fake_ban.wav") {
                    Ok(data) => audio::convert(data).await,
                    Err(_) => Err(audio::AudioError::Invalid),
                };
                let sound = match sound {
                    Ok(wav) => wav,
                    Err(_) => audio::tts("Доступ к станции заблокирован. Это розыгрыш.").await?,
                };
                Ok(job(client.play(sound, &key()).await?))
            }
            "siren" => {
                let seconds = match args {
                    [] => 3,
                    [value] => digits(value)
                        .filter(|n| (1..=30).contains(n))
                        .ok_or_else(|| BotError::invalid("/siren 1–30"))?,
                    _ => return Err(BotError::invalid("/siren 1–30")),
                };
                let wav =
                    tokio::task::spawn_blocking(move || audio::effect("siren", seconds as u32))
                        .await
                        .map_err(|_| BotError::Internal)??;
                Ok(job(client.play(wav, &key()).await?))
            }
            "theme" => {
                let name = match args {
                    [value] if value == "retro" => "mario",
                    [value] if value == "off" || THEMES.contains(&value.as_str()) => value.as_str(),
                    _ => {
                        return Err(BotError::invalid(
                            "/theme yandex|windows|cyberpunk|portal|mario|off",
                        ))
                    }
                };
                let mut settings = self.theme_settings(&rt.id);
                settings.theme = name.to_owned();
                self.save_theme(&rt.id, &settings)?;
                Ok(Output::text(
                    "Тема сохранена; /theme_test — прослушать; /theme_flags ask|reply on|off",
                ))
            }
            "theme_flags" => {
                let [kind, state] = args else {
                    return Err(BotError::invalid("/theme_flags ask|reply on|off"));
                };
                if !matches!(kind.as_str(), "ask" | "reply")
                    || !matches!(state.as_str(), "on" | "off")
                {
                    return Err(BotError::invalid("/theme_flags ask|reply on|off"));
                }
                let mut settings = self.theme_settings(&rt.id);
                if kind == "ask" {
                    settings.ask = state == "on";
                } else {
                    settings.reply = state == "on";
                }
                self.save_theme(&rt.id, &settings)?;
                Ok(Output::text("Переключатели звуков темы обновлены"))
            }
            "stop" => {
                let cancelled = client.stop_audio().await?;
                Ok(Output::Json(
                    json!({"cancellation_requested": jobs(cancelled)}),
                ))
            }
            "audio_jobs" => Ok(Output::Json(jobs(client.audio_jobs().await?))),
            "backup" => {
                let (dialogs, suggestions) = self.db(|s| s.export_history())?;
                self.assets.put(
                    "dialogs",
                    "dialogs.json",
                    dialogs_json(&dialogs).as_bytes(),
                    true,
                )?;
                self.assets.put(
                    "settings",
                    "suggestions.json",
                    dialogs_json(&suggestions).as_bytes(),
                    true,
                )?;
                Ok(Output::Bytes(self.assets.backup()?))
            }
            "restore" => {
                let data = payload
                    .ok_or_else(|| BotError::invalid("Отправьте ZIP с подписью /restore"))?;
                let count = self.assets.restore(&data)?;
                self.import_history()?;
                Ok(Output::Json(Value::String(format!(
                    "Восстановлено файлов: {count}; прежние данные сохранены для отката"
                ))))
            }
            "restore_legacy" => {
                let data = payload.ok_or_else(|| {
                    BotError::invalid("Отправьте ZIP 2.7 с подписью /restore_legacy")
                })?;
                let converted = assets::import_legacy(&data)?;
                let count = self.assets.restore(&converted)?;
                self.import_history()?;
                Ok(Output::Json(Value::String(format!(
                    "Восстановлено файлов: {count}; прежние данные сохранены для отката"
                ))))
            }
            "firmware" | "upload_script" => self.upload(user, rt, action, args, payload).await,
            "shell" => Ok(Output::Json(client.shell(&args.join(" ")).await?)),
            "run_script" => {
                let [name] = args else {
                    return Err(BotError::invalid("/run_script name.sh"));
                };
                let name = assets::filename(name)?;
                let source = self.modules.run_source(&rt.id, name)?;
                Ok(Output::Json(client.run_script(name, &source).await?))
            }
            "system" | "fastfetch" => {
                if !rt.allow_owner_tools {
                    return Ok(Output::Json(json!({"sensors": client.sensors().await?})));
                }
                Ok(Output::Json(client.owner_status(false).await?))
            }
            "network" => {
                let started = Instant::now();
                let device = client.device().await?;
                Ok(Output::Json(json!({"model": device.model,
                    "luna_rtt_ms": started.elapsed().as_millis() as u64, "reachable": true})))
            }
            "discover" => {
                let [subnet] = args else {
                    return Err(BotError::invalid("/discover IPv4-подсеть/24"));
                };
                Ok(Output::Json(
                    json!({"adb_candidates": discovery::discover(subnet).await?,
                    "verified_models": false,
                    "next": "Подключите LUNA через защищённый туннель; модель проверяется через /device"}),
                ))
            }
            "cleanup" => {
                let removed = self.assets.cleanup()?;
                Ok(Output::Json(json!({"temporary_files_removed": removed})))
            }
            "photo" | "video" => self.camera(rt, action, args).await,
            "custom" => match args {
                [] => {
                    Ok(Output::Json(self.module_list(&rt.id, user)?))
                }
                [_] => Box::pin(self.execute(user, rt, "run_script", args, None)).await,
                _ => Err(BotError::invalid(
                    "/custom name.sh — пользовательская функция-скрипт",
                )),
            },
            "module_get" => {
                let [id] = args else {
                    return Err(BotError::invalid("/module ID"));
                };
                let action_obj = self
                    .modules
                    .get(&rt.id, id)?
                    .ok_or_else(|| BotError::invalid("Модуль не найден"))?;
                if !self.module_role_allowed(user, &action_obj)? {
                    return Err(BotError::forbidden(
                        "Недостаточно прав для этого модуля",
                    ));
                }
                Ok(Output::Json(action_obj.to_public()))
            }
            "voice_triggers" => {
                if payload.is_none() && args.is_empty() {
                    return Ok(Output::Json(json!({"enabled": self.modules.voice_enabled(&rt.id)?})));
                }
                let [state] = args else {
                    return Err(BotError::invalid("/voice_triggers on|off"));
                };
                if state != "on" && state != "off" {
                    return Err(BotError::invalid("/voice_triggers on|off"));
                }
                self.modules
                    .set_voice_enabled(&rt.id, state == "on")?;
                Ok(Output::text(if state == "on" {
                    "Голосовые триггеры включены"
                } else {
                    "Голосовые триггеры выключены"
                }))
            }
            "module_enable" => {
                let [id, state] = args else {
                    return Err(BotError::invalid("/module_enable ID on|off"));
                };
                if state != "on" && state != "off" {
                    return Err(BotError::invalid("/module_enable ID on|off"));
                }
                let action_obj = self.modules.set_enabled(&rt.id, id, state == "on")?;
                if !self.module_role_allowed(user, &action_obj)? {
                    return Err(BotError::forbidden(
                        "Недостаточно прав для этого модуля",
                    ));
                }
                Ok(Output::Json(action_obj.to_public()))
            }
            "module_run" => {
                let [id] = args else {
                    return Err(BotError::invalid("/module_run ID"));
                };
                let action_obj = self
                    .modules
                    .get(&rt.id, id)?
                    .ok_or_else(|| BotError::invalid("Модуль не найден"))?;
                if !self.module_run_allowed(user, &action_obj)? {
                    return Err(BotError::forbidden("Запуск этого модуля вам не разрешён"));
                }
                Ok(Output::Json(self.run_module(rt, id).await?))
            }
            "module_perm_toggle" => {
                let [id, role] = args else {
                    return Err(BotError::invalid("/module_perm_toggle ID viewer|operator"));
                };
                Ok(Output::Json(self.modules.toggle_run(&rt.id, id, role)?.to_public()))
            }
            "module_delete" => {
                let [id] = args else {
                    return Err(BotError::invalid("/module_delete ID"));
                };
                self.modules.delete(&rt.id, id)?;
                Ok(Output::text("Модуль удалён"))
            }
            "module_cfg_set" => {
                let [id, index] = args else {
                    return Err(BotError::invalid("/module_cfg_set ID index"));
                };
                let Some(index) = digits(index).and_then(|n| usize::try_from(n).ok()) else {
                    return Err(BotError::invalid("/module_cfg_set ID index"));
                };
                let data = payload.ok_or_else(|| BotError::invalid("Отправьте значение параметра"))?;
                let text = String::from_utf8(data)
                    .map_err(|_| BotError::invalid("Значение должно быть текстом UTF-8"))?
                    .trim()
                    .to_owned();
                let action_obj = self.modules.cfg_set(&rt.id, id, index, &text)?;
                Ok(Output::Json(action_obj.to_public()))
            }
            "module_cfg_toggle" => {
                let [id, index] = args else {
                    return Err(BotError::invalid("/module_cfg_toggle ID index"));
                };
                let Some(index) = digits(index).and_then(|n| usize::try_from(n).ok()) else {
                    return Err(BotError::invalid("/module_cfg_toggle ID index"));
                };
                let action_obj = self.modules.cfg_toggle(&rt.id, id, index)?;
                Ok(Output::Json(action_obj.to_public()))
            }
            "module_cfg_reset" => {
                let [id] = args else {
                    return Err(BotError::invalid("/module_cfg_reset ID"));
                };
                let action_obj = self.modules.cfg_reset(&rt.id, id)?;
                Ok(Output::Json(action_obj.to_public()))
            }
            "module_voice_set" => {
                let [id] = args else {
                    return Err(BotError::invalid("/module_voice_set ID"));
                };
                let data = payload
                    .ok_or_else(|| BotError::invalid("Отправьте слова-триггеры через запятую"))?;
                let text = String::from_utf8(data)
                    .map_err(|_| BotError::invalid("Триггеры должны быть текстом UTF-8"))?
                    .trim()
                    .to_owned();
                let action_obj = self.modules.set_voice(&rt.id, id, &text)?;
                Ok(Output::Json(action_obj.to_public()))
            }
            "module_cmd_set" => {
                let [id] = args else {
                    return Err(BotError::invalid("/module_cmd_set ID"));
                };
                let data = payload.ok_or_else(|| BotError::invalid("Отправьте команду модуля"))?;
                let text = String::from_utf8(data)
                    .map_err(|_| BotError::invalid("Команда должна быть текстом UTF-8"))?
                    .trim()
                    .to_owned();
                let action_obj = self.modules.set_cmd(&rt.id, id, &text)?;
                Ok(Output::Json(action_obj.to_public()))
            }
            "module_silence_toggle" => {
                let [id] = args else {
                    return Err(BotError::invalid("/module_silence_toggle ID"));
                };
                Ok(Output::Json(
                    self.modules.toggle_silence(&rt.id, id)?.to_public(),
                ))
            }
            "module_confirm_toggle" => {
                let [id] = args else {
                    return Err(BotError::invalid("/module_confirm_toggle ID"));
                };
                Ok(Output::Json(
                    self.modules.toggle_confirm(&rt.id, id)?.to_public(),
                ))
            }
            "module_example" => Ok(Output::Bytes(module_example().as_bytes().to_vec())),
            "custom_add" => {
                if args.len() < 2 || !assets::filename(&args[0])?.ends_with(".sh") {
                    return Err(BotError::invalid("/custom_add имя.sh команда"));
                }
                let script = format!("#!/bin/sh\n{}\n", args[1..].join(" "));
                Ok(Output::Json(self.assets.put(
                    "scripts",
                    &args[0],
                    script.as_bytes(),
                    false,
                )?))
            }
            _ => Err(BotError::unavailable(
                "Функция не реализована подтверждённым контрактом LUNA; см. /features",
            )),
        }
    }

    async fn screen(&self, rt: &StationRt, args: &[String]) -> BotResult<Output> {
        let name = format!("screen-{}.json", rt.id);
        let (mut text, mut brightness) = self
            .assets
            .get("settings", &name)
            .ok()
            .and_then(|d| serde_json::from_slice::<Value>(&d).ok())
            .and_then(|v| {
                Some((
                    v.get("text")?.as_str()?.to_owned(),
                    u8::try_from(v.get("brightness")?.as_u64()?).ok()?,
                ))
            })
            .unwrap_or_else(|| ("1337".to_owned(), 100));
        if args.is_empty() {
            return Ok(Output::text(
                "/screen 1337|2026|cool|help|cat|uwu|текст\n/screen brightness 0–255\n/screen night — яркость 25\n/screen off — вернуть экран Алисе",
            ));
        }
        if args == ["off"] {
            return Ok(Output::Json(rt.client.set_clock(None).await?));
        }
        if args == ["night"] {
            brightness = 25;
        } else if args[0] == "brightness" {
            brightness = match args {
                [_, value] => digits(value).and_then(|n| u8::try_from(n).ok()),
                _ => None,
            }
            .ok_or_else(|| BotError::invalid("/screen brightness 0–255"))?;
        } else {
            let joined = args.join(" ");
            text = display::preset(&joined.to_lowercase()).map_or(joined, str::to_owned);
        }
        let result = rt.client.screen(&text, brightness).await?;
        self.assets.put(
            "settings",
            &name,
            json!({"text": text, "brightness": brightness})
                .to_string()
                .as_bytes(),
            true,
        )?;
        Ok(Output::Json(result))
    }

    async fn upload(
        &self,
        user: i64,
        rt: &StationRt,
        action: &str,
        args: &[String],
        payload: Option<Vec<u8>>,
    ) -> BotResult<Output> {
        let (Some(data), [name]) = (payload, args) else {
            return Err(BotError::invalid(
                "Отправьте файл с подписью /firmware имя.bin или /upload_script имя.sh",
            ));
        };
        let name = assets::filename(name)?;
        let kind = if action == "firmware" {
            "firmware"
        } else {
            "scripts"
        };
        let suffixes: &[&str] = if kind == "firmware" {
            &[".bin", ".img"]
        } else {
            &[".sh"]
        };
        if !suffixes.iter().any(|s| name.ends_with(s)) {
            return Err(BotError::invalid("Образ: .img/.bin; скрипт: .sh"));
        }
        if kind == "scripts" {
            if data.len() > 1024 * 1024 || data.contains(&0) {
                return Err(BotError::invalid("Скрипт: текстовый .sh до 1 МиБ"));
            }
            if std::str::from_utf8(&data).is_err() {
                return Err(BotError::invalid("Скрипт должен быть в UTF-8"));
            }
        }
        // Stage to the owner directory first; a failure must not report upload success.
        let result = rt.client.owner_upload(kind, name, data.clone()).await?;
        self.assets.put(kind, name, &data, true)?;
        if kind == "scripts" {
            let source = String::from_utf8(data)
                .map_err(|_| BotError::invalid("Скрипт должен быть в UTF-8"))?;
            let installed = self
                .modules
                .install_from_upload(&rt.id, name, &source, None)?;
            return Ok(Output::Json(json!({
                "luna": result,
                "installed": true,
                "module_id": installed.id,
                "updated_from": installed.updated_from,
            })));
        }
        Ok(Output::Json(result))
    }

    /// One JPEG frame from the host camera configured for this station.
    pub async fn snapshot(&self, rt: &StationRt) -> BotResult<Vec<u8>> {
        match self.camera(rt, "photo", &[]).await? {
            Output::Bytes(frame) => Ok(frame),
            Output::Json(_) => Err(BotError::Internal),
        }
    }

    async fn camera(&self, rt: &StationRt, action: &str, args: &[String]) -> BotResult<Output> {
        if rt.camera_input.is_empty() {
            return Err(BotError::unavailable(
                "Не настроена камера: задайте camera_input для этой станции",
            ));
        }
        let head = [
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            &rt.camera_input,
        ];
        if action == "photo" {
            let mut argv = head.to_vec();
            argv.extend([
                "-frames:v",
                "1",
                "-vf",
                "scale=640:-2",
                "-f",
                "image2pipe",
                "-c:v",
                "mjpeg",
                "pipe:1",
            ]);
            return Ok(Output::Bytes(
                audio::process(
                    "ffmpeg",
                    &argv,
                    Vec::new(),
                    PHOTO_LIMIT,
                    Duration::from_secs(20),
                )
                .await?,
            ));
        }
        let seconds = match args {
            [] => 5,
            [value] => digits(value)
                .filter(|n| (1..=15).contains(n))
                .ok_or_else(|| BotError::invalid("/video 1–15"))?,
            _ => return Err(BotError::invalid("/video 1–15")),
        }
        .to_string();
        let mut argv = head.to_vec();
        argv.extend([
            "-t",
            &seconds,
            "-an",
            "-vf",
            "scale=640:-2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-movflags",
            "frag_keyframe+empty_moov",
            "-f",
            "mp4",
            "pipe:1",
        ]);
        Ok(Output::Bytes(
            audio::process(
                "ffmpeg",
                &argv,
                Vec::new(),
                VIDEO_LIMIT,
                Duration::from_secs(35),
            )
            .await?,
        ))
    }

    /// Merge dialog and suggestion history from a restored archive. Existing rows stay untouched.
    fn import_history(&self) -> BotResult<()> {
        use rusqlite::types::Value as Sql;
        let invalid = || BotError::invalid("Некорректная запись истории в архиве");
        let rows = |kind: &str, name: &str| -> BotResult<Vec<Map<String, Value>>> {
            let Ok(data) = self.assets.get(kind, name) else {
                return Ok(Vec::new());
            };
            let list: Vec<Value> = serde_json::from_slice(&data).map_err(|_| {
                BotError::invalid(
                    "Некорректная история в архиве; прежние файлы сохранены для отката",
                )
            })?;
            if list.len() > 5000 {
                return Err(BotError::invalid(
                    "Некорректная история в архиве; прежние файлы сохранены для отката",
                ));
            }
            list.into_iter()
                .map(|v| match v {
                    Value::Object(m) => Ok(m),
                    _ => Err(invalid()),
                })
                .collect()
        };
        let text = |m: &Map<String, Value>, k: &str| -> BotResult<Sql> {
            Ok(Sql::Text(
                m.get(k)
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?
                    .to_owned(),
            ))
        };
        let number = |m: &Map<String, Value>, k: &str| -> BotResult<Sql> {
            let v = m.get(k).ok_or_else(invalid)?;
            if let Some(i) = v.as_i64() {
                Ok(Sql::Integer(i))
            } else {
                v.as_f64().map(Sql::Real).ok_or_else(invalid)
            }
        };
        let exact = |m: &Map<String, Value>, keys: &[&str]| {
            m.len() == keys.len() && keys.iter().all(|k| m.contains_key(*k))
        };
        let mut dialogs = Vec::new();
        for m in rows("dialogs", "dialogs.json")? {
            if !exact(&m, &["station", "question", "answer", "created"]) {
                return Err(invalid());
            }
            dialogs.push([
                text(&m, "station")?,
                text(&m, "question")?,
                text(&m, "answer")?,
                number(&m, "created")?,
            ]);
        }
        let mut suggestions = Vec::new();
        for m in rows("settings", "suggestions.json")? {
            if !exact(&m, &["user_id", "text", "created"]) {
                return Err(invalid());
            }
            suggestions.push([
                number(&m, "user_id")?,
                text(&m, "text")?,
                number(&m, "created")?,
            ]);
        }
        self.db(|s| {
            for row in &dialogs {
                s.import_dialog(row)?;
            }
            for row in &suggestions {
                s.import_suggestion(row)?;
            }
            Ok(())
        })
    }

    pub fn state_dir(&self) -> &Path {
        &self.config.bot.state_dir
    }
}

fn dialogs_json(rows: &[Value]) -> String {
    serde_json::to_string(rows).unwrap_or_else(|_| "[]".into())
}
