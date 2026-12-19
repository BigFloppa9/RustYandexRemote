//! Запуск бота: мост в Telegram, вход, цикл обновлений, сторожевой цикл, самодиагностика.
use crate::log::log;
use crate::ctx::{Ctx, VERSION};
use crate::panel::{on_callback, on_message};
use crate::scripts;
use crate::ui::NavState;
use grammers_client::update::Update;
use grammers_client::Client;
use grammers_mtproto::transport::{Intermediate, Obfuscated};
use grammers_mtsender::{ConnectionParams, SenderPool, UpdatesConfiguration};
use grammers_session::storages::MemorySession;
use grammers_session::Session;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zstate::settings::{load_workers, SettingsFile};
use zstate::access::Access;
use zstate::actions::ActionsFile;
use zstate::config::Config;
use zstate::roles::Roles;
use ztg::bridge::{Bridge, BridgeCfg, UserProxy, WorkerCfg};
use zstation::system::{rss_kb, station_model};

fn base_dir() -> PathBuf {
    if let Ok(d) = std::env::var("ZBOT_DIR") {
        return PathBuf::from(d);
    }
    std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}

fn user_proxy(cfg: &Config) -> Option<UserProxy> {
    let p = cfg.proxy.as_ref()?;
    if p.kind != "socks5" {
        log(&format!("[Proxy] {}: тип не поддерживается (только socks5), пропуск", p.kind));
        return None;
    }
    let auth = (!p.username.is_empty()).then(|| (p.username.clone(), p.password.clone()));
    Some(UserProxy { addr: format!("{}:{}", p.addr, p.port), auth })
}

fn parse_workers(urls: &[String]) -> Vec<WorkerCfg> {
    let mut out: Vec<WorkerCfg> = Vec::new();
    for u in urls {
        match WorkerCfg::parse(u) {
            Some(w) if !out.contains(&w) => out.push(w),
            Some(_) => {}
            None => log(&format!("Worker «{u}» не разобран (нужен адрес вида https://имя.аккаунт.workers.dev), пропуск")),
        }
    }
    out
}

/// Список Worker: `workers.json` (его ведёт бот), а если файла ещё нет, `worker_url` из config.ini.
fn load_worker_list(cfg: &Config, path: &std::path::Path) -> Vec<WorkerCfg> {
    let urls = load_workers(path).unwrap_or_else(|| cfg.worker_url.iter().cloned().collect());
    parse_workers(&urls)
}

fn bridge_cfg(cfg: &Config, base: &std::path::Path) -> BridgeCfg {
    let mut b = BridgeCfg::production(user_proxy(cfg), load_worker_list(cfg, &base.join("workers.json")), &cfg.route_order);
    b.dpi_split = cfg.dpi_split;
    b
}

fn bridge_log() -> ztg::bridge::LogFn {
    Arc::new(|m: &str| log(m))
}

/// Код возврата: 0 = штатно, 2 = нет токена, 3 = вход не удался, 4 = связь потеряна (сторожевой цикл), 5 = поток обновлений оборвался.
pub async fn run() -> i32 {
    let base = base_dir();
    log(&format!("zbot {VERSION} ({}) запуск, каталог {}", std::env::consts::ARCH, base.display()));
    let cfg = Config::load(&base.join("config.ini"));
    let Some(token) = cfg.clean_token().map(str::to_string) else {
        log("ОШИБКА КОНФИГУРАЦИИ: токен бота не указан в config.ini ([TelegramBot] token)");
        return 2;
    };
    if let Err(e) = init_target(&cfg) {
        log(&format!("ОШИБКА СВЯЗИ С КОЛОНКОЙ: {e}"));
        return 6;
    }
    if cfg.pc_mode {
        tokio::spawn(adb_keepalive());
    }
    let bridge = match Bridge::start(bridge_cfg(&cfg, &base), bridge_log()).await {
        Ok(b) => b,
        Err(e) => {
            log(&format!("Не удалось запустить локальный мост: {e}"));
            return 3;
        }
    };
    log(&format!("Порядок путей в Telegram: {}", bridge.order_label()));
    let first = bridge.clone();
    tokio::spawn(async move {
        for r in first.probe_all().await {
            log(&format!("Путь «{}»: {} ({} мс): {}", ztg::health::label(r.name), if r.ok { "работает" } else { "НЕ работает" }, r.ms, r.detail));
        }
    });
    bridge.spawn_monitor(Duration::from_secs(45));
    let params = ConnectionParams {
        proxy_url: Some(bridge.proxy_url()),
        transport: Box::new(|| Box::new(Obfuscated::new(Intermediate::new()))),
        ..Default::default()
    };
    let session = Arc::new(MemorySession::default());
    let SenderPool { runner, updates, handle } = SenderPool::with_configuration(Arc::clone(&session), cfg.api_id, params);
    let client = Client::new(handle.clone());
    let pool = tokio::spawn(runner.run());
    let mut signed = false;
    let mut bot_username = String::new();
    for attempt in 1..=3 {
        match tokio::time::timeout(Duration::from_secs(90), client.bot_sign_in(&token, &cfg.api_hash)).await {
            Ok(Ok(me)) => {
                let uname = me.username().unwrap_or("?").to_string();
                let uid = me.id().bare_id().unwrap_or(0);
                log(&format!("Bot online as @{uname} [ID: {uid}]"));
                bot_username = uname;
                signed = true;
                break;
            }
            Ok(Err(e)) => log(&format!("Вход в Telegram не удался (попытка {attempt}/3): {e}")),
            Err(_) => log(&format!("Вход в Telegram не удался (попытка {attempt}/3): таймаут 90 с")),
        }
    }
    if !signed {
        for l in bridge.status_summary().lines() {
            log(l);
        }
        return 3;
    }
    scripts::ensure(&log);
    let settings = SettingsFile::new(base.join("settings.json"));
    let actions = ActionsFile::new(base.join("custom_actions.json"));
    let history_file = zstate::history::HistoryFile::new(base.join("dialog_history.json"));
    let voice_base = base.clone();
    let state_path = base.join("updates_state.json");
    // скрипт Reboot добавляется в «Мои функции» один раз; громкость после глушения голосовой командой возвращается
    let purged = actions.purge_legacy();
    if purged > 0 {
        log(&format!("«Мои функции»: убрано {purged} функций прежнего набора Python-версии (у них есть свои кнопки в меню)"));
    }
    if actions.ensure_reboot(settings.load().reboot_seeded) {
        settings.update(|s| s.reboot_seeded = true);
    }
    let _ = zstation::shell::run_sh(&zstation::audio::restore_volume_cmd(&crate::features::voice::marker(&base)), 5).await;
    let caps = crate::caps::Caps::probe(zstation::system::station_model()).await;
    log(&format!("Возможности колонки: {}", caps.describe()));
    if let Some(tz) = cfg.utc_offset_min {
        if settings.load().tz_min.is_none() {
            settings.update(|s| s.tz_min = Some(tz)); // пояс из установщика, пока владелец не поменял его в боте
        }
    }
    let panels_file = zstate::panels::PanelsFile::new(base.join("panels.json"));
    let starts_file = zstate::panels::PanelsFile::new(base.join("start_msgs.json"));
    let ctx = Arc::new(Ctx {
        client: client.clone(),
        access: Access::new(base.join("allowed_users.json"), cfg.admin_id),
        roles: Roles::new(base.join("roles.json"), cfg.admin_id),
        settings: settings.clone(),
        workers_path: base.join("workers.json"),
        board: zstate::board::BoardFile::new(base.join("board.json")),
        bridge: bridge.clone(),
        caps,
        base,
        cfg,
        nav: NavState::default(),
        panels: Mutex::new(panels_file.load()),
        panels_file,
        starts: Mutex::new(starts_file.load()),
        starts_file,
        modes: Mutex::new(HashMap::new()),
        role_cache: Mutex::new(HashMap::new()),
        unames: Mutex::new(HashMap::new()),
        notify_ban: Mutex::new(None),
        timer: Mutex::new(None),
        alarm: Mutex::new(None),
        ring: Mutex::new(None),
        actions: actions.clone(),
        history: history_file.clone(),
        notify: Mutex::new(None),
        pending: Mutex::new(HashMap::new()),
        started: Instant::now(),
        bot_username,
    });
    ctx.restore_alarm();
    let (htx, mut hrx) = tokio::sync::mpsc::unbounded_channel();
    crate::features::voice::spawn(settings.clone(), actions, history_file, voice_base, htx);
    {
        let ctx = ctx.clone();
        tokio::spawn(async move {
            while let Some(e) = hrx.recv().await {
                if e.kind == "fakeban" {
                    ctx.notify_fake_ban().await;
                } else {
                    ctx.notify_dialog(&e).await;
                }
            }
        });
    }
    // сторожевой цикл: реальный запрос раз в минуту. Первый провал = восстановление моста (снять паузы,
    // оборвать зависшие сессии, перепроверить пути); три подряд = выход, супервизор перезапустит процесс.
    let wd = client.clone();
    let wd_bridge = bridge.clone();
    tokio::spawn(async move {
        let mut fails = 0u32;
        let mut tick = 0u32;
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            tick += 1;
            match tokio::time::timeout(Duration::from_secs(30), wd.get_me()).await {
                Ok(Ok(_)) => fails = 0,
                _ => {
                    fails += 1;
                    log(&format!("Сторожевой цикл: нет ответа Telegram ({fails}/3)"));
                    if fails >= 3 {
                        log("Связь потеряна, выход для перезапуска");
                        std::process::exit(4);
                    }
                    wd_bridge.recover(&format!("нет ответа Telegram ({fails}/3)"));
                }
            }
            if tick.is_multiple_of(10) {
                log(&format!("RSS {} кБ", rss_kb().unwrap_or(0)));
            }
        }
    });
    log(&format!("RSS {} кБ", rss_kb().unwrap_or(0)));
    // состояние обновлений с прошлого запуска: Telegram отдаст то, что пришло, пока бот был выключен
    if let Some(st) = crate::session_state::load(&state_path) {
        let _ = session.set_update_state(grammers_session::types::UpdateState::All(st)).await;
        log("Состояние обновлений Telegram восстановлено: пропущенные сообщения будут получены");
    }
    {
        let session = Arc::clone(&session);
        let path = state_path.clone();
        tokio::spawn(async move {
            let mut last = String::new();
            loop {
                tokio::time::sleep(Duration::from_secs(20)).await;
                if let Ok(st) = session.updates_state().await {
                    let now = crate::session_state::render(&st);
                    if st.pts > 0 && now != last {
                        crate::session_state::save(&path, &st);
                        last = now;
                    }
                }
            }
        });
    }
    let mut up = match client.stream_updates(updates, UpdatesConfiguration { catch_up: true }).await {
        Ok(u) => u,
        Err(e) => {
            log(&format!("stream_updates: {e}"));
            return 5;
        }
    };
    loop {
        if pool.is_finished() {
            log("Пул соединений остановился");
            return 5;
        }
        match up.next().await {
            Ok(Update::NewMessage(m)) => {
                tokio::spawn(on_message(Arc::clone(&ctx), m.into_inner()));
            }
            Ok(Update::CallbackQuery(q)) => {
                tokio::spawn(on_callback(Arc::clone(&ctx), q));
            }
            Ok(_) => {}
            Err(e) => {
                log(&format!("Поток обновлений оборвался: {e}"));
                return 5;
            }
        }
    }
}

/// Режим «связь с ПК»: подключиться к колонке по adb до того, как бот начнёт работать с её файлами. В режиме «на колонке» ничего не делает.
fn init_target(cfg: &Config) -> Result<(), String> {
    if !cfg.pc_mode {
        return Ok(());
    }
    let exe = zstation::target::find_adb(&cfg.adb_path);
    let serial = format!("{}:{}", cfg.station_ip, cfg.station_port);
    zstation::target::use_adb(&exe, &serial);
    log(&format!("Режим «связь с ПК»: колонка {serial} через adb ({exe})"));
    if !zstation::target::connect() && !zstation::target::alive() {
        return Err(format!("adb не подключился к {serial}. Нужно: колонка в той же сети, на ней включена отладка по adb (порт {}), adb доступен по пути {exe}", cfg.station_port));
    }
    if !zstation::target::alive() {
        return Err(format!("колонка {serial} подключена, но не отвечает на команды (проверьте, что на экране телефона/колонки нет запроса на разрешение отладки)"));
    }
    Ok(())
}

/// Раз в 20 секунд проверяет связь с колонкой и переподключает adb: после перезагрузки колонки или смены сети бот продолжает работать.
async fn adb_keepalive() {
    let mut down = false;
    loop {
        tokio::time::sleep(Duration::from_secs(20)).await;
        let ok = tokio::task::spawn_blocking(|| zstation::target::alive() || (zstation::target::connect() && zstation::target::alive())).await.unwrap_or(false);
        if ok && down {
            log("Связь с колонкой по adb восстановлена");
        } else if !ok && !down {
            log("Связь с колонкой по adb потеряна, пробую переподключаться");
        }
        down = !ok;
    }
}

/// Самодиагностика без входа в Telegram: что видит бот на этой машине.
pub fn selftest() -> i32 {
    let base = base_dir();
    println!("zbot {VERSION} ({})", std::env::consts::ARCH);
    println!("каталог: {}", base.display());
    for f in ["config.ini", "allowed_users.json", "custom_actions.json", "dialog_history.json", "sounds"] {
        let p = base.join(f);
        let st = if p.exists() { "есть" } else { "нет" };
        println!("  {f}: {st}");
    }
    let cfg = Config::load(&base.join("config.ini"));
    if cfg.pc_mode {
        match init_target(&cfg) {
            Ok(()) => println!("режим: связь с ПК (adb), колонка {}:{} отвечает", cfg.station_ip, cfg.station_port),
            Err(e) => println!("режим: связь с ПК (adb), ОШИБКА: {e}"),
        }
    } else {
        println!("режим: бот на самой колонке");
    }
    println!("токен: {}", if cfg.clean_token().is_some() { "задан" } else { "НЕ ЗАДАН" });
    println!("владелец: {}", if cfg.admin_id != 0 { format!("ID {}", cfg.admin_id) } else if !cfg.admin_username.is_empty() { format!("@{} (ID запишется при первом сообщении от него)", cfg.admin_username) } else { "не указан".to_string() });
    println!("[Proxy]: {}", cfg.proxy.as_ref().map(|p| format!("{}://{}:{}", p.kind, p.addr, p.port)).unwrap_or_else(|| "выключен".into()));
    let u = Access::new(base.join("allowed_users.json"), cfg.admin_id).load();
    println!("доступ: {} id, {} username, админов: {}", u.ids.len(), u.usernames.len(), Roles::new(base.join("roles.json"), cfg.admin_id).admins().ids.len());
    let st = SettingsFile::new(base.join("settings.json")).load();
    println!("часовой пояс: {} (из config.ini: {})", st.tz_min.or(cfg.utc_offset_min).map(zstation::clock::fmt_tz).unwrap_or_else(|| "не задан".into()), cfg.utc_offset_min.map(zstation::clock::fmt_tz).unwrap_or_else(|| "нет".into()));
    println!("голосовые команды: {}", if st.voice_enabled { "включены" } else { "выключены" });
    println!("Worker: {} шт.", load_worker_list(&cfg, &base.join("workers.json")).len());
    println!("обход DPI (разрез TLS-приветствия по имени сервера): {}", if cfg.dpi_split { "включён" } else { "выключен" });
    println!("модель: {}", station_model());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
    match rt {
        Ok(rt) => rt.block_on(async {
            println!("возможности: {}", crate::caps::Caps::probe(station_model()).await.describe());
            println!(
                "maind (CLI Алисы): {}",
                if zstation::alice::cli_present() { "есть (озвучка, «Спросить у Алисы», кнопки плеера работают)" } else { "нет (озвучка, «Спросить у Алисы» и плеер недоступны)" }
            );
            println!(
                "ffmpeg: {}",
                match zstation::audio::ffmpeg_path() {
                    Some(p) => format!("есть, {p} (рация и звуки не в wav работают)"),
                    None => "нет (рация, «Добавить звук» и загрузка звука будильника скрыты)".to_string(),
                }
            );
            println!("zapret на колонке: {}", zstation::system::zapret_summary(&zstation::shell::run_sh(zstation::system::ZAPRET_PROBE, 8).await.out));
            let leds = zstation::shell::run_sh(zstation::system::CLOCK_LEDS_PROBE, 5).await.out;
            println!("светодиоды часов: {}", if leds.trim().is_empty() { "нет".to_string() } else { leds.trim().to_string() });
            let cli = zstation::shell::run_sh(zstation::system::ALICE_CLI_PROBE, 12).await.out;
            println!("maind: {}", cli.lines().next().unwrap_or("нет данных").trim());
            for l in cli.lines().filter(|l| l.starts_with("maind|")) {
                println!("{l}");
            }
            match Bridge::start(bridge_cfg(&cfg, &base), Arc::new(|_| {})).await {
                Ok(b) => {
                    let t0 = Instant::now();
                    let dns = ztg::dns::resolve("web.telegram.org", Duration::from_secs(5)).await;
                    println!("DNS: web.telegram.org {} за {} мс", dns.map(|v| v.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")).unwrap_or_else(|e| format!("не найден ({e})")), t0.elapsed().as_millis());
                    println!("пути в Telegram (проверка параллельно):");
                    for r in b.probe_all().await {
                        println!("  {}: {} за {} мс ({})", ztg::health::label(r.name), if r.ok { "РАБОТАЕТ" } else { "не работает" }, r.ms, r.detail);
                    }
                }
                Err(e) => println!("мост не запустился: {e}"),
            }
        }),
        Err(e) => println!("runtime: {e}"),
    }
    println!("RSS: {} кБ", rss_kb().unwrap_or(0));
    0
}
