//! Состояние бота и показ экранов: один экран-сообщение на пользователя, все переходы правят это же сообщение,
//! на каждом шаге есть «назад». Новые сообщения только там, где иначе нельзя (файл с длинным выводом, уведомление таймера).
use crate::caps::Caps;
use crate::fmt::md;
use crate::log::log;
use crate::menu::{self, TimerView};
use crate::ui::{cb, ensure_way_back, grid, Btn, Grid, Nav, NavState};
use grammers_client::message::{Button, InputMessage, ReplyMarkup};
use grammers_client::peer::Peer;
use grammers_client::session::types::PeerRef;
use grammers_client::update::CallbackQuery;
use grammers_client::Client;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;
use tokio::task::JoinHandle;
use zstate::board::BoardFile;
use zstate::settings::{save_workers, SettingsFile};
use zstate::access::Access;
use zstate::actions::ActionsFile;
use zstate::config::Config;
use zstate::history::HistoryFile;
use zstate::roles::{ModPerm, Perm, Role, Roles};
use zstation::clock::unix_now;
use zstation::shell::run_sh;
use zstation::system::{fmt_duration, rss_kb, station_model, uptime_secs};
use zstation::terminal::{rerun_data, terminal_reply};
use ztg::bridge::WorkerCfg;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Чего бот ждёт от пользователя следующим сообщением.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Terminal,
    Volume,
    AddPerson(Role),
    ScreenText,
    AlarmTime,
    WorkerAdd,
    WorkerEdit(usize),
    CustTitle,
    CustCmd,
    CustEditCmd,
    CustWords,
    CustCfg,
    SoundPath,
    SoundUpload,
    ScriptUpload,
    AskAlice,
    Tts,
}

impl Mode {
    /// Право, без которого этот ввод не принимается (права могли отозвать, пока экран был открыт).
    /// `None`: ввод только для владельца (Worker).
    pub(crate) fn perm(self) -> Option<Perm> {
        match self {
            Mode::Terminal => Some(Perm::Terminal),
            Mode::Volume => Some(Perm::Volume),
            Mode::AddPerson(_) => Some(Perm::Access),
            Mode::ScreenText => Some(Perm::Screen),
            Mode::AlarmTime => Some(Perm::Timer),
            Mode::WorkerAdd | Mode::WorkerEdit(_) => None,
            Mode::CustTitle | Mode::CustCmd | Mode::CustEditCmd | Mode::CustWords | Mode::CustCfg | Mode::SoundPath | Mode::ScriptUpload => Some(Perm::Custom),
            Mode::SoundUpload => Some(Perm::Soundboard),
            Mode::AskAlice => Some(Perm::AskAlice),
            Mode::Tts => Some(Perm::Tts),
        }
    }
}

pub struct Timer {
    handle: JoinHandle<()>,
    ends: Instant,
}

impl Timer {
    pub(crate) fn new(handle: JoinHandle<()>, secs: u64) -> Timer {
        Timer { handle, ends: Instant::now() + std::time::Duration::from_secs(secs) }
    }

    /// Сколько осталось; `None`, если таймер уже отработал.
    pub(crate) fn left(&self) -> Option<u64> {
        (!self.handle.is_finished()).then(|| self.ends.saturating_duration_since(Instant::now()).as_secs())
    }

    /// Остановка. `true`, если таймер ещё шёл.
    pub(crate) fn cancel(self) -> bool {
        let running = !self.handle.is_finished();
        self.handle.abort();
        running
    }
}

pub struct Ctx {
    pub client: Client,
    pub cfg: Config,
    pub access: Access,
    pub roles: Roles,
    pub settings: SettingsFile,
    pub workers_path: PathBuf,
    pub board: BoardFile,
    pub bridge: ztg::Bridge,
    pub caps: Caps,
    pub base: PathBuf,
    pub nav: NavState,
    pub panels: Mutex<HashMap<i64, i32>>,
    pub modes: Mutex<HashMap<i64, Mode>>,
    pub role_cache: Mutex<HashMap<i64, Role>>,
    /// Кому сообщить о срабатывании авто-бана (тому, кто его включил).
    pub notify_ban: Mutex<Option<PeerRef>>,
    /// @username людей, писавших боту (чтобы обычному пользователю показать его собственную запись в списке доступа).
    pub unames: Mutex<HashMap<i64, String>>,
    pub timer: Mutex<Option<Timer>>,
    pub alarm: Mutex<Option<JoinHandle<()>>>,
    pub ring: Mutex<Option<JoinHandle<()>>>,
    pub actions: ActionsFile,
    pub history: HistoryFile,
    /// Кому слать новые диалоги (включается кнопкой в истории, до перезапуска бота).
    pub notify: Mutex<Option<PeerRef>>,
    /// Где лежат панели на диске (переживают перезапуск бота).
    pub panels_file: zstate::panels::PanelsFile,
    /// Единственное сообщение `/start` пользователя, которое остаётся в чате (id).
    pub starts: Mutex<HashMap<i64, i32>>,
    pub starts_file: zstate::panels::PanelsFile,
    pub pending: Mutex<HashMap<i64, String>>,
    pub started: Instant,
    /// Имя бота без `@`: нужно для ссылки-примера в подсказке загрузки скрипта.
    pub bot_username: String,
}

pub enum Screen {
    Main,
    Sys,
    Terminal,
    Access(Option<String>),
    AddWho,
    AccessDel,
    Perms,
    PermsRole(Role),
    PermsMods(Role),
    Volume,
    Hardware,
    Status,
    Workers(Option<String>),
    Rgb,
    Display,
    Timer,
    Sounds,
    Custom(Option<String>),
    CustomOpen(String, Option<String>),
    CustomCfg(String, Option<String>),
    CustomConfirm(String),
    Board(usize),
    BoardRemove(usize),
    BoardRemoveAsk(usize),
    BoardReturn(usize),
    SoundPick(usize),
    CleanAsk,
    History,
    HistoryDay(String),
    Suggest,
    /// Путь, размер, шапка модуля, версия уже добавленного модуля из этого файла.
    UploadDone(String, usize, zstate::modmeta::ModMeta, Option<String>),
    Siren(Option<String>),
    Media,
    Themes,
    FakeBan,
    Out { cmd: String, out: String },
    Ping(String),
    Note(String),
    Reboot,
    Prompt(Mode),
}

impl Screen {
    pub(crate) fn nav(&self) -> Nav {
        match self {
            Screen::Main => Nav::Main,
            Screen::Sys => Nav::Sys,
            Screen::Terminal => Nav::Terminal,
            Screen::Access(_) => Nav::Access,
            Screen::Volume => Nav::Volume,
            Screen::Hardware => Nav::Hardware,
            Screen::Status => Nav::Status,
            Screen::Rgb => Nav::Rgb,
            Screen::Display => Nav::Screen,
            Screen::Timer => Nav::Timer,
            Screen::Perms => Nav::Perms,
            Screen::Workers(_) => Nav::Workers,
            Screen::Custom(_) => Nav::Custom,
            Screen::Sounds => Nav::Sounds,
            Screen::Siren(_) => Nav::Siren,
            Screen::Media => Nav::Media,
            Screen::Themes => Nav::Themes,
            Screen::FakeBan => Nav::FakeBan,
            Screen::Board(_) => Nav::Board,
            Screen::CleanAsk => Nav::Clean,
            Screen::History => Nav::History,
            Screen::AddWho | Screen::AccessDel | Screen::PermsRole(_) | Screen::PermsMods(_) | Screen::HistoryDay(_) | Screen::Suggest | Screen::UploadDone(..) | Screen::CustomOpen(..) | Screen::CustomCfg(..) | Screen::CustomConfirm(_) | Screen::SoundPick(_) | Screen::BoardRemove(_) | Screen::BoardRemoveAsk(_) | Screen::BoardReturn(_) | Screen::Out { .. } | Screen::Ping(_) | Screen::Note(_) | Screen::Reboot | Screen::Prompt(_) => Nav::Leaf,
        }
    }
}

pub(crate) fn nav_screen(n: Nav) -> Screen {
    match n {
        Nav::Main | Nav::Leaf => Screen::Main,
        Nav::Sys => Screen::Sys,
        Nav::Terminal => Screen::Terminal,
        Nav::Access => Screen::Access(None),
        Nav::Volume => Screen::Volume,
        Nav::Hardware => Screen::Hardware,
        Nav::Status => Screen::Status,
        Nav::Rgb => Screen::Rgb,
        Nav::Screen => Screen::Display,
        Nav::Timer => Screen::Timer,
        Nav::Perms => Screen::Perms,
        Nav::Workers => Screen::Workers(None),
        Nav::Custom => Screen::Custom(None),
        Nav::Sounds => Screen::Sounds,
        Nav::Siren => Screen::Siren(None),
        Nav::Media => Screen::Media,
        Nav::Themes => Screen::Themes,
        Nav::FakeBan => Screen::FakeBan,
        Nav::Board => Screen::Board(0),
        Nav::Clean => Screen::CleanAsk,
        Nav::History => Screen::History,
    }
}

pub(crate) fn cbgrid(rows: Vec<Vec<(String, String)>>) -> Grid {
    rows.into_iter().map(|r| r.into_iter().map(|(t, d)| Btn::Cb(t, d)).collect()).collect()
}

fn button(b: &Btn) -> Button {
    match b {
        Btn::Cb(t, d) => Button::data(t.clone(), d.as_bytes().to_vec()),
        Btn::Url(t, u) => Button::url(t.clone(), u.clone()),
    }
}

pub(crate) fn markup(g: &Grid) -> ReplyMarkup {
    let rows: Vec<Vec<Button>> = g.iter().map(|r| r.iter().map(button).collect()).collect();
    ReplyMarkup::from_buttons(&rows)
}

pub(crate) fn target(cfg: &Config) -> String {
    format!("{}:{}", cfg.station_ip, cfg.station_port)
}

pub(crate) fn username_of(p: Option<&Peer>) -> String {
    match p {
        Some(Peer::User(u)) => u.username().unwrap_or("").to_string(),
        _ => String::new(),
    }
}

pub(crate) fn safe_block(s: &str) -> String {
    zstation::shell::strip_ansi(s).trim().replace("```", "`\u{200b}``")
}

pub(crate) async fn current_volume() -> Option<u8> {
    zstation::audio::parse_volume(&run_sh(zstation::audio::GET_VOLUME_CMD, 10).await.out)
}

pub(crate) async fn data_dir() -> String {
    let r = run_sh("if [ -d /bkupgrade/data ]; then echo /bkupgrade/data; else echo /data; fi", 5).await;
    r.out.lines().next().filter(|l| l.starts_with('/')).unwrap_or("/data").to_string()
}

impl Ctx {
    pub(crate) fn role(&self, user: i64) -> Role {
        self.role_cache.lock().unwrap_or_else(|e| e.into_inner()).get(&user).copied().unwrap_or(Role::User)
    }

    /// Запомнить сообщение-панель пользователя (в памяти и на диске).
    pub(crate) fn remember_panel(&self, user: i64, id: i32) {
        let mut g = self.panels.lock().unwrap_or_else(|e| e.into_inner());
        if g.insert(user, id) != Some(id) {
            self.panels_file.save(&g);
        }
    }

    pub(crate) fn set_uname(&self, user: i64, name: &str) {
        self.unames.lock().unwrap_or_else(|e| e.into_inner()).insert(user, name.to_lowercase());
    }

    pub(crate) fn set_role(&self, user: i64, r: Role) {
        self.role_cache.lock().unwrap_or_else(|e| e.into_inner()).insert(user, r);
    }

    pub(crate) fn can(&self, user: i64, p: Perm) -> bool {
        self.roles.can(self.role(user), p)
    }

    /// Можно ли пользователю нажать кнопку с такими данными.
    pub(crate) fn allowed_data(&self, user: i64, data: &str) -> bool {
        if !self.caps.supports(data) {
            return false;
        }
        let role = self.role(user);
        if menu::owner_only(data) {
            return role == Role::Owner;
        }
        if role == Role::User && menu::admins_only(data) {
            return false;
        }
        menu::perm_for(data).is_none_or(|p| self.roles.can(role, p)) && menu::extra_perm(data).is_none_or(|p| self.roles.can(role, p)) && menu::module_gate(data).is_none_or(|(id, mp)| self.roles.can_mod(role, id, mp))
    }

    /// Текущая громкость в шкале выбранного метода: штатной колонки (шаги по 5%) или линейной amixer.
    pub(crate) async fn volume_now(&self) -> Option<u8> {
        if self.settings.load().volume_native && self.native_volume_ok().await {
            if let Some(v) = zstation::audio::parse_native_volume(&run_sh(zstation::audio::NATIVE_GET_CMD, 10).await.out) {
                return Some(v);
            }
        }
        current_volume().await
    }

    /// Поставить громкость выбранным методом. Возвращает короткую подпись для всплывающего ответа.
    pub(crate) async fn apply_volume(&self, pct: u8) -> String {
        if !(self.settings.load().volume_native && self.native_volume_ok().await) {
            let _ = run_sh(&zstation::audio::volume_cmd(pct), 10).await;
            return format!("Громкость: {pct}%");
        }
        let shown = zstation::audio::level_step(pct) * 5;
        let r = run_sh(&zstation::audio::volume_native_cmd(pct), 15).await;
        match zstation::audio::native_result(&r.out) {
            zstation::audio::NativeVolume::Native => format!("Громкость: {shown}% (штатно)"),
            zstation::audio::NativeVolume::Fallback => {
                log("Громкость: регулятор не встал на значение шкалы колонки, значение поставлено тихо");
                format!("Громкость: {shown}%. Штатный метод не сработал, поставлено тихо")
            }
        }
    }

    /// Звучит ли штатная смена громкости на этой колонке (проверка один раз после запуска бота, при первом обращении).
    /// Молча или проверку не сделать: переключатель метода не показывается, громкость ставится тихо.
    pub(crate) async fn native_volume_ok(&self) -> bool {
        static OK: Mutex<Option<bool>> = Mutex::new(None);
        if let Some(v) = *OK.lock().unwrap_or_else(|e| e.into_inner()) {
            return v;
        }
        let r = zstation::audio::sound_check_result(&run_sh(&zstation::audio::sound_check_cmd(), 15).await.out);
        match r {
            zstation::audio::SoundCheck::Unknown => {
                log("Проверка звука громкости не выполнена (играет звук или регулятор не читается), повторится позже");
                false
            }
            r => {
                let ok = r == zstation::audio::SoundCheck::Sound;
                log(&format!("Штатная громкость: {}", if ok { "со звуком, переключатель доступен" } else { "без звука, переключатель скрыт" }));
                *OK.lock().unwrap_or_else(|e| e.into_inner()) = Some(ok);
                ok
            }
        }
    }

    pub(crate) fn can_mod(&self, user: i64, id: &str, mp: ModPerm) -> bool {
        self.roles.can_mod(self.role(user), id, mp)
    }

    /// Сегодняшняя дата «дд.мм.гг» по поясу владельца.
    pub(crate) fn today_stamp(&self) -> String {
        zstate::history::stamp_from_unix(zstation::clock::unix_now(), self.tz_min()).0
    }

    pub(crate) fn tz_min(&self) -> i32 {
        self.settings.load().tz_min.unwrap_or(0)
    }

    pub(crate) fn timer_left(&self) -> Option<u64> {
        let t = self.timer.lock().unwrap_or_else(|e| e.into_inner());
        t.as_ref().and_then(Timer::left)
    }

    pub(crate) fn alarm_left(&self) -> Option<(u64, u64)> {
        let at = self.settings.load().alarm_at?;
        let alive = self.alarm.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|h| !h.is_finished());
        (alive && at > unix_now()).then(|| (at, at - unix_now()))
    }

    pub(crate) fn ringing(&self) -> bool {
        self.ring.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|h| !h.is_finished())
    }

    pub(crate) fn status_text(&self, user: i64) -> String {
        let rss = rss_kb().map(|k| format!("{:.1} МБ", k as f64 / 1024.0)).unwrap_or_else(|| "?".into());
        let up = uptime_secs().map(fmt_duration).unwrap_or_else(|| "?".into());
        format!(
            "📊 **Статус бота**\n\n• Версия: `{VERSION} (Rust, {})`\n• Модель: `{}`\n• Ваша роль: `{}`\n• Память бота (RSS): `{rss}`\n• Бот работает: `{}`\n• Колонка работает: `{up}`\n• Каталог: `{}`\n• Worker: `{}`\n• Возможности: `{}`\n\n🌐 **Пути в Telegram** (порядок: {}):\n{}",
            std::env::consts::ARCH,
            station_model(),
            self.role(user).label(),
            fmt_duration(self.started.elapsed().as_secs()),
            self.base.display(),
            self.bridge.workers().len(),
            self.caps.describe(),
            self.bridge.order_label(),
            self.bridge.status_summary()
        )
    }

    pub(crate) fn set_pending(&self, user: i64, v: &str) {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(user, v.to_string());
    }

    pub(crate) fn take_pending(&self, user: i64) -> Option<String> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&user)
    }

    pub(crate) fn peek_pending(&self, user: i64) -> String {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).get(&user).cloned().unwrap_or_default()
    }

    pub(crate) fn set_mode(&self, user: i64, m: Option<Mode>) {
        let mut g = self.modes.lock().unwrap_or_else(|e| e.into_inner());
        match m {
            Some(m) => g.insert(user, m),
            None => g.remove(&user),
        };
    }

    pub(crate) fn mode(&self, user: i64) -> Option<Mode> {
        self.modes.lock().unwrap_or_else(|e| e.into_inner()).get(&user).copied()
    }

    pub(crate) fn worker_urls(&self) -> Vec<String> {
        self.bridge.workers().iter().map(|w| w.url()).collect()
    }

    /// Новый список Worker в мосте и на диске.
    pub(crate) fn store_workers(&self, list: Vec<WorkerCfg>) {
        let urls: Vec<String> = list.iter().map(|w| w.url()).collect();
        self.bridge.set_workers(list);
        if let Err(e) = save_workers(&self.workers_path, &urls) {
            log(&format!("workers.json: не удалось сохранить: {e}"));
        }
    }

    pub(crate) fn alarm_sound_label(&self) -> String {
        let s = self.settings.load().alarm_sound;
        if s.is_empty() || s == zstation::audio::DEFAULT_ALARM_SOUND {
            "Звонок".to_string()
        } else {
            s.rsplit('/').next().unwrap_or(&s).trim_end_matches(".wav").to_string()
        }
    }

    pub(crate) async fn timer_view(&self, user: i64) -> TimerView {
        let s = self.settings.load();
        TimerView {
            timer_left: self.timer_left(),
            alarm: self.alarm_left().map(|(at, left)| (zstation::clock::fmt_clock(at, s.tz_min.unwrap_or(0)), left)),
            ringing: self.ringing(),
            tz_min: s.tz_min.unwrap_or(0),
            tz_set: s.tz_min.is_some(),
            sound: self.alarm_sound_label(),
            has_display: self.caps.display,
            owner: self.role(user) == Role::Owner,
        }
    }

    pub(crate) async fn render(&self, user: i64, scr: &Screen) -> (String, Grid) {
        let model = station_model();
        let owner = self.role(user) == Role::Owner;
        match scr {
            Screen::Main => (menu::main_text(model, &target(&self.cfg), owner), grid(&menu::main_rows())),
            Screen::Sys => (menu::SYSTEM_TEXT.to_string(), grid(&menu::system_rows())),
            Screen::Terminal => (menu::terminal_text(model, &target(&self.cfg)), grid(&menu::terminal_rows())),
            Screen::Access(note) => {
                let role = self.role(user);
                let uname = self.unames.lock().unwrap_or_else(|e| e.into_inner()).get(&user).cloned().unwrap_or_default();
                let me = (role == Role::User).then_some((user, uname.as_str()));
                let t = menu::access_text(&self.access.load(), &self.roles.admins(), self.cfg.admin_id, me);
                (note.as_ref().map(|n| format!("{n}\n\n{t}")).unwrap_or(t), grid(&menu::access_rows(role)))
            }
            Screen::AddWho => (menu::ADD_WHO_TEXT.to_string(), grid(&menu::add_who_rows(owner))),
            Screen::AccessDel => {
                let mut g = cbgrid(menu::delete_list(&self.access.load(), &self.roles.admins(), self.cfg.admin_id, owner));
                g.truncate(30);
                ("👥 **Выберите, у кого убрать доступ:**".to_string(), g)
            }
            Screen::Perms => (menu::PERMS_TEXT.to_string(), grid(&menu::perms_rows())),
            Screen::PermsRole(role) => {
                let viewer = self.role(user);
                let g: Grid = Perm::ALL
                    .into_iter()
                    .filter(|p| self.caps.supports_perm(*p))
                    .filter(|p| *p != Perm::VolumeHigh || self.roles.can(*role, Perm::Volume))
                    .filter(|p| !(*role == Role::User && *p == Perm::Access)) // пользователям эту функцию не выдать никому
                    .map(|p| {
                        let on = self.roles.can(*role, p);
                        let mark = if on { "✅" } else { "⬜" };
                        if self.roles.may_change(viewer, *role, p) {
                            vec![Btn::Cb(format!("{mark} {}", p.label()), format!("perm:{}:{}", role.key(), p.key()))]
                        } else {
                            vec![Btn::Cb(format!("🔒 {mark} {}", p.label()), "perm_lock".to_string())]
                        }
                    })
                    .collect();
                let mut g = g;
                if self.roles.may_change(viewer, *role, Perm::Custom) {
                    g.push(vec![Btn::Cb("🧩 Права по модулям".to_string(), format!("perm_mods:{}", role.key()))]);
                }
                (menu::perms_role_text(*role), g)
            }
            Screen::PermsMods(role) => {
                let viewer = self.role(user);
                let acts = self.actions.load();
                let g: Grid = acts
                    .iter()
                    .take(30)
                    .map(|a| {
                        let btn = |mp: ModPerm, label: String| {
                            let mark = if self.roles.stored_mod(*role, &a.id, mp) { "✅" } else { "⬜" };
                            if self.roles.may_change_mod(viewer, *role, &a.id, mp) {
                                Btn::Cb(format!("{label} {mark}"), format!("pmod:{}:{}:{}", role.key(), a.id, mp.key()))
                            } else {
                                Btn::Cb(format!("🔒 {label} {mark}"), "perm_lock".to_string())
                            }
                        };
                        vec![btn(ModPerm::Run, format!("▶️ {}", a.title.chars().take(22).collect::<String>())), btn(ModPerm::Cfg, "⚙️".to_string())]
                    })
                    .collect();
                (menu::perms_mods_text(*role, self.roles.stored(*role, Perm::Custom), acts.is_empty()), g)
            }
            Screen::Volume => (menu::volume_text(self.volume_now().await), grid(&menu::volume_rows_for(self.role(user) == Role::Owner && self.native_volume_ok().await, self.settings.load().volume_native))),
            Screen::Hardware => {
                let r = run_sh(zstation::hardware::HW_SCRIPT, 20).await;
                (zstation::hardware::hw_text(&zstation::hardware::parse_hw(&r.out)), grid(&menu::hardware_rows()))
            }
            Screen::Status => (self.status_text(user), vec![vec![cb("🔄 Обновить", "menu_status"), cb("☁️ Управление Worker", "menu_workers")]]),
            Screen::Workers(note) => {
                let urls = self.worker_urls();
                (menu::workers_text(&urls, note.as_deref()), cbgrid(menu::workers_rows(&urls)))
            }
            Screen::Rgb => (menu::rgb_text(model), grid(&menu::rgb_rows_for(model))),
            Screen::Display => {
                let has = self.caps.display;
                (menu::screen_text(model, has), grid(&menu::screen_rows(has)))
            }
            Screen::Timer => {
                let v = self.timer_view(user).await;
                (menu::timer_text(&v), cbgrid(menu::timer_rows(&v)))
            }
            Screen::Sounds => {
                let cur = self.settings.load().alarm_sound;
                (menu::sounds_text(&self.alarm_sound_label()), cbgrid(menu::sounds_rows(cur.is_empty() || cur == zstation::audio::DEFAULT_ALARM_SOUND)))
            }
            Screen::SoundPick(page) => {
                let names = zstation::audio::list_sounds();
                let cur = self.settings.load().alarm_sound;
                let sel = cur.rsplit('/').next().unwrap_or("").trim_end_matches(".wav").to_string();
                (menu::pick_text(names.len()), cbgrid(menu::paged_rows(&names, *page, Some(&sel), |i| format!("alm_use:{i}"), |p| format!("alm_pick:{p}"))))
            }
            Screen::Board(page) => {
                let names = self.board_names();
                (menu::board_text(names.len()), cbgrid(menu::board_rows(&names, *page, !self.board_returnable().is_empty())))
            }
            Screen::BoardRemove(page) => {
                let names = self.board_names();
                (menu::board_remove_text(names.len()), cbgrid(menu::board_remove_rows(&names, *page)))
            }
            Screen::BoardRemoveAsk(i) => {
                let name = self.board_names().get(*i).cloned().unwrap_or_default();
                (menu::board_remove_ask(&name), cbgrid(menu::board_remove_ask_rows(*i)))
            }
            Screen::BoardReturn(page) => {
                let names = self.board_returnable();
                (menu::board_return_text(names.len()), cbgrid(menu::board_return_rows(&names, *page)))
            }
            Screen::CleanAsk => (menu::clean_ask_text(&data_dir().await), grid(&menu::clean_ask_rows())),
            Screen::History => {
                let dates = self.history.dates();
                (menu::history_text(!self.settings.load().history_off), cbgrid(menu::history_rows(&dates, &self.today_stamp(), self.notify.lock().unwrap_or_else(|e| e.into_inner()).is_some(), !self.settings.load().history_off)))
            }
            Screen::HistoryDay(date) => (menu::history_day_text(date, &self.history.day(date)), grid(&menu::history_day_rows())),
            Screen::Suggest => (menu::SUGGEST_TEXT.to_string(), grid(&menu::suggest_rows())),
            Screen::UploadDone(path, size, meta, known) => (menu::upload_done_text(path, *size, meta, known.as_deref()), grid(&menu::upload_done_rows(meta, known.is_some()))),
            Screen::Custom(note) => {
                let n = note.as_ref().map(|n| format!("{n}\n\n")).unwrap_or_default();
                let on = self.settings.load().voice_enabled;
                let role = self.role(user);
                let rows = menu::custom_list_rows_for(&self.actions.load(), on, |a| (self.roles.can_mod(role, &a.id, ModPerm::Run), self.roles.can_mod(role, &a.id, ModPerm::Cfg)));
                (format!("{n}{}", menu::custom_list_text(model, on)), cbgrid(rows))
            }
            Screen::CustomOpen(id, note) => match self.actions.get(id) {
                Some(a) => {
                    let n = note.as_ref().map(|n| format!("{n}\n\n")).unwrap_or_default();
                    (format!("{n}{}", menu::custom_open_text(&a)), cbgrid(menu::custom_open_rows(&a)))
                }
                None => ("Такой функции уже нет.".to_string(), vec![]),
            },
            Screen::CustomCfg(id, note) => match self.actions.get(id).filter(|a| !a.cfg.is_empty()) {
                Some(a) => {
                    let n = note.as_ref().map(|n| format!("{n}\n\n")).unwrap_or_default();
                    (format!("{n}{}", menu::custom_cfg_text(&a)), cbgrid(menu::custom_cfg_rows(&a)))
                }
                None => ("У этого модуля нет параметров конфига.".to_string(), vec![]),
            },
            Screen::CustomConfirm(id) => match self.actions.get(id) {
                Some(a) => (menu::custom_confirm_text(&a), cbgrid(menu::custom_confirm_rows(&a))),
                None => ("Такой функции уже нет.".to_string(), vec![]),
            },
            Screen::Media => (menu::media_text(self.volume_now().await), grid(&menu::media_rows())),
            Screen::Themes => {
                let st = self.settings.load();
                (menu::themes_text(&st.theme, st.theme_ask, st.theme_reply), cbgrid(menu::themes_rows(&st.theme, st.theme_ask, st.theme_reply)))
            }
            Screen::FakeBan => {
                let auto = self.settings.load().fake_ban_auto;
                (menu::fake_ban_text(auto), grid(&menu::fake_ban_rows(auto)))
            }
            Screen::Siren(note) => {
                let t = note.as_ref().map(|n| format!("{n}\n\n{}", menu::SIREN_TEXT)).unwrap_or_else(|| menu::SIREN_TEXT.to_string());
                (t, grid(&menu::siren_rows()))
            }
            Screen::Out { cmd, out } => {
                let r = terminal_reply(cmd, out);
                let g = menu::term_result_rows(rerun_data(cmd)).into_iter().map(|r| r.into_iter().map(|(t, d)| Btn::Cb(t, d)).collect()).collect();
                (r.text, g)
            }
            Screen::Ping(out) => {
                let text = format!("🌐 **Результаты сетевой диагностики Станции (Ping Test)**\n\n```text\n{}\n```\nЕсли пинг шлюза роутера высокий (>20ms), проверьте уровень сигнала Wi-Fi в меню «🩺 Диагностика железа».", safe_block(out));
                (text, grid(&menu::ping_rows()))
            }
            Screen::Note(t) => (t.clone(), vec![]),
            Screen::Reboot => (menu::REBOOT_ASK.to_string(), grid(&menu::reboot_rows())),
            Screen::Prompt(m) => (
                match m {
                    Mode::AddPerson(r) => menu::add_person_prompt(*r),
                    Mode::AlarmTime => menu::alarm_prompt(self.tz_min()),
                    Mode::WorkerAdd => menu::WORKER_ADD_PROMPT.to_string(),
                    Mode::WorkerEdit(i) => menu::worker_edit_prompt(i + 1, self.worker_urls().get(*i).map(String::as_str).unwrap_or("?")),
                    Mode::CustTitle => menu::CUST_TITLE_PROMPT.to_string(),
                    Mode::CustCmd => menu::cust_cmd_prompt(&self.peek_pending(user)),
                    Mode::CustEditCmd => menu::cust_cmd_prompt(&self.actions.get(&self.peek_pending(user)).map(|a| a.title).unwrap_or_default()),
                    Mode::CustWords => menu::cust_words_prompt(&self.actions.get(&self.peek_pending(user)).map(|a| a.title).unwrap_or_default()),
                    Mode::CustCfg => self.cfg_prompt(user),
                    Mode::SoundPath => menu::SOUND_PATH_PROMPT.to_string(),
                    Mode::SoundUpload => menu::SOUND_UPLOAD_PROMPT.to_string(),
                    Mode::ScriptUpload => menu::script_upload_prompt(&self.bot_username),
                    Mode::AskAlice => menu::ASK_PROMPT.to_string(),
                    Mode::Tts => menu::TTS_PROMPT.to_string(),
                    Mode::ScreenText | Mode::Terminal | Mode::Volume => menu::SCREEN_PROMPT.to_string(),
                },
                if *m == Mode::ScriptUpload { cbgrid(menu::script_upload_rows()) } else { vec![] },
            ),
        }
    }

    /// Показать экран на панели пользователя (правка прежнего сообщения или, если его нет, новое).
    pub async fn show(&self, peer: PeerRef, user: i64, msg_id: Option<i32>, scr: Screen) {
        let nav = scr.nav();
        let depth = self.nav.go(user, nav);
        // режимы ввода живут только на своих экранах
        let cur = self.mode(user);
        let keep = match (cur, &scr) {
            (Some(Mode::Terminal), Screen::Terminal | Screen::Out { .. }) => true,
            (Some(Mode::Volume), Screen::Volume) => true,
            (Some(m), Screen::Prompt(_)) => m != Mode::Terminal,
            _ => false,
        };
        if cur.is_some() && !keep {
            self.set_mode(user, None);
        }
        match &scr {
            Screen::Terminal => self.set_mode(user, Some(Mode::Terminal)),
            Screen::Volume => self.set_mode(user, Some(Mode::Volume)),
            Screen::Prompt(m) => self.set_mode(user, Some(*m)),
            _ => {}
        }
        let (text, mut g) = self.render(user, &scr).await;
        // у человека нет права на кнопку: её просто нет в меню
        for row in g.iter_mut() {
            row.retain(|b| match b {
                Btn::Cb(_, d) => self.allowed_data(user, d),
                Btn::Url(..) => self.role(user) == Role::Owner || !matches!(scr, Screen::Main),
            });
        }
        g.retain(|r| !r.is_empty());
        ensure_way_back(&mut g, nav, depth);
        self.put(peer, user, msg_id, &text, &g).await;
    }

    pub(crate) async fn put(&self, peer: PeerRef, user: i64, msg_id: Option<i32>, text: &str, g: &Grid) {
        let id = msg_id.or_else(|| self.panels.lock().unwrap_or_else(|e| e.into_inner()).get(&user).copied());
        let build = || md(text).reply_markup(markup(g));
        if let Some(id) = id {
            match self.client.edit_message(peer, id, build()).await {
                Ok(()) => return,
                Err(e) => {
                    let s = e.to_string();
                    if s.contains("MESSAGE_NOT_MODIFIED") {
                        return;
                    }
                    // новое сообщение только если панели действительно больше нет; сетевая ошибка не повод слать копию
                    if !(s.contains("MESSAGE_ID_INVALID") || s.contains("MESSAGE_DELETE_FORBIDDEN") || s.contains("message to edit not found")) {
                        log(&format!("edit панели не удался ({s}); новое сообщение не отправляется"));
                        return;
                    }
                    log(&format!("edit панели: {s}; панели больше нет, отправляю новую"));
                }
            }
        }
        match self.client.send_message(peer, build()).await {
            Ok(m) => {
                self.remember_panel(user, m.id());
            }
            Err(e) => log(&format!("send панели: {e}")),
        }
    }

    /// Владелец указан как @username, числового ID ещё нет: по первому сообщению с этим именем ID записывается в config.ini,
    /// бот перезапускается (супервизор поднимет его уже с числовым владельцем). `true`: нужно прекратить обработку.
    pub(crate) async fn resolve_owner(&self, m: &grammers_client::message::Message, user: i64, uname: &str) -> bool {
        if self.cfg.admin_id != 0 || self.cfg.admin_username.is_empty() || uname.to_lowercase() != self.cfg.admin_username || user == 0 {
            return false;
        }
        if !zstate::config::set_admin_id(&self.base.join("config.ini"), user) {
            log("владелец по @username определён, но записать ID в config.ini не удалось");
            return false;
        }
        log(&format!("Владелец @{uname} определён: ID {user} записан в config.ini, перезапуск"));
        let _ = m.reply(md("✅ **Вы определены как владелец бота.**\n\nБот перезапускается, через несколько секунд напишите /start.")).await;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        std::process::exit(0);
    }

    /// Этот `/start` остаётся в чате единственным (true) или он лишний и его надо убрать (false). Запомненный `/start` хранится в файле:
    /// история чата боту недоступна. Если запомненное сообщение пользователь удалил сам, остаётся новый.
    pub(crate) async fn claim_start(&self, peer: PeerRef, user: i64, id: i32) -> bool {
        let kept = self.starts.lock().unwrap_or_else(|e| e.into_inner()).get(&user).copied();
        let kept_exists = match kept {
            Some(k) if k != id => self.client.get_messages_by_id(peer, &[k]).await.map(|v| v.first().is_some_and(|m| m.is_some())).unwrap_or(true),
            _ => false,
        };
        let keep = keep_start(kept, id, kept_exists);
        if keep && kept != Some(id) {
            let mut g = self.starts.lock().unwrap_or_else(|e| e.into_inner());
            g.insert(user, id);
            self.starts_file.save(&g);
        }
        keep
    }

    /// Новая панель внизу чата (команда /start): старая убирается.
    pub(crate) async fn fresh_panel(&self, peer: PeerRef, user: i64) {
        let old = {
            let mut g = self.panels.lock().unwrap_or_else(|e| e.into_inner());
            let old = g.remove(&user);
            self.panels_file.save(&g);
            old
        };
        if let Some(old) = old {
            let _ = self.client.delete_messages(peer, &[old]).await;
        }
        self.nav.reset(user);
        self.set_mode(user, None);
        self.show(peer, user, None, Screen::Main).await;
    }

    pub(crate) async fn deny(&self, peer: PeerRef, user: i64, msg_id: Option<i32>) {
        self.show(peer, user, msg_id, Screen::Note("⛔ **Недостаточно прав для этой функции.**\nЕё может включить владелец в «Права ролей».".into())).await;
    }

    pub(crate) async fn run_to_out(&self, peer: PeerRef, user: i64, msg_id: Option<i32>, label: &str, cmd: &str) {
        let r = run_sh(cmd, 30).await;
        let reply = terminal_reply(label, &r.out);
        self.show(peer, user, msg_id, Screen::Out { cmd: label.to_string(), out: r.out }).await;
        if let Some(full) = reply.full {
            // длинный вывод целиком: единственное, что нельзя вместить в правку панели
            let p = std::env::temp_dir().join("terminal_output.txt");
            if std::fs::write(&p, full).is_ok() {
                if let Ok(up) = self.client.upload_file(&p).await {
                    let cap = InputMessage::new().text(format!("📄 Полный вывод: {}", label.chars().take(60).collect::<String>())).file(up);
                    if let Err(e) = self.client.send_message(peer, cap).await {
                        log(&format!("send file: {e}"));
                    }
                }
                let _ = std::fs::remove_file(&p);
            }
        }
    }

}

pub(crate) async fn ack(q: &CallbackQuery, text: &str) {
    if text.is_empty() {
        let _ = q.answer().send().await;
    } else {
        let _ = q.answer().text(text).send().await;
    }
}

pub(crate) async fn alert(q: &CallbackQuery, text: &str) {
    let _ = q.answer().alert(text).send().await;
}

/// Решение по `/start`: остаётся только запомненный, пока он есть в чате; иначе остаётся этот.
fn keep_start(kept: Option<i32>, id: i32, kept_exists: bool) -> bool {
    kept.is_none_or(|k| k == id || !kept_exists)
}

#[cfg(test)]
mod start_tests {
    use super::keep_start;

    #[test]
    fn only_one_start_stays() {
        assert!(keep_start(None, 10, false), "первого запоминаем");
        assert!(keep_start(Some(10), 10, false), "тот же самый: пришёл повторно после обрыва");
        assert!(!keep_start(Some(10), 25, true), "запомненный на месте: новый лишний");
        assert!(keep_start(Some(10), 25, false), "запомненный удалён: остаётся новый");
    }
}
