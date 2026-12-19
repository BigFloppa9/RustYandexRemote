//! Приём событий: кнопки и сообщения. Решает, какой экран показать и что выполнить; состояние и показ экранов в `ctx`.
use crate::ctx::{ack, alert, data_dir, nav_screen, safe_block, username_of, Ctx, Mode, Screen};
use crate::fmt::md;
use crate::log::log;
use crate::menu;
use crate::ui::Nav;
use grammers_client::message::Message;
use grammers_client::session::types::PeerRef;
use grammers_client::tl;
use grammers_client::update::CallbackQuery;
use std::sync::Arc;
use zstate::roles::{Perm, Role};
use zstation::clock::unix_now;
use zstation::shell::run_sh;
use zstation::terminal::term_exec_cmd;
use ztg::bridge::WorkerCfg;

fn msg_id_of(q: &CallbackQuery) -> Option<i32> {
    match &q.raw {
        tl::enums::Update::BotCallbackQuery(u) => Some(u.msg_id),
        _ => None,
    }
}

pub async fn on_callback(ctx: Arc<Ctx>, q: CallbackQuery) {
    let user = q.sender_id().bare_id().unwrap_or(0);
    let Some(role) = ctx.roles.role_of(&ctx.access, user, &username_of(q.sender())) else {
        alert(&q, "⛔ Доступ запрещен!").await;
        return;
    };
    ctx.set_role(user, role);
    ctx.set_uname(user, &username_of(q.sender()));
    let data = String::from_utf8_lossy(q.data()).to_string();
    log(&format!("Callback: {data} ({})", role.label()));
    if !ctx.caps.supports(&data) {
        alert(&q, "Эта функция не поддерживается вашей колонкой").await;
        return;
    }
    if !ctx.allowed_data(user, &data) {
        alert(&q, "⛔ Недостаточно прав для этой функции").await;
        return;
    }
    let Some(peer) = q.peer_ref().await.ok().flatten() else { return };
    let mid = msg_id_of(&q);
    if let Some(id) = mid {
        ctx.remember_panel(user, id);
    }
    let owner = role == Role::Owner;
    if ctx.on_sound_callback(&q, peer, user, mid, &data).await || ctx.on_custom_callback(&q, peer, user, mid, &data).await || ctx.on_history_callback(&q, peer, user, mid, &data).await || ctx.on_listen_callback(&q, peer, user, mid, &data).await || ctx.on_alice_callback(&q, peer, user, mid, &data).await {
        return;
    }
    match data.as_str() {
        "menu_main" => {
            ack(&q, "").await;
            ctx.nav.reset(user);
            ctx.show(peer, user, mid, Screen::Main).await
        }
        "nav_back" => {
            ack(&q, "").await;
            let to = ctx.nav.back(user);
            ctx.show(peer, user, mid, nav_screen(to)).await
        }
        "menu_sys" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Sys).await
        }
        "menu_terminal" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Terminal).await
        }
        "menu_access" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Access(None)).await
        }
        "menu_volume" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Volume).await
        }
        "menu_hardware_health" => {
            ack(&q, "🩺 Собираю телеметрию...").await;
            ctx.show(peer, user, mid, Screen::Hardware).await
        }
        "menu_status" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Status).await
        }
        "menu_rgb" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Rgb).await
        }
        "menu_screen" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Display).await
        }
        "menu_timer" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Timer).await
        }
        "menu_suggestion" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Suggest).await
        }
        "menu_workers" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Workers(None)).await
        }
        "menu_siren" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Siren(None)).await
        }
        "menu_perms" => {
            ack(&q, "").await;
            if owner {
                ctx.show(peer, user, mid, Screen::Perms).await
            } else {
                ctx.show(peer, user, mid, Screen::PermsRole(Role::User)).await // админ настраивает только пользователей
            }
        }
        "perm_lock" => alert(&q, "🔒 Эту функцию не меняете вы: она у владельца или выше ваших прав").await,
        d if d.starts_with("perm_role:") => match Role::from_key(&d["perm_role:".len()..]) {
            Some(r) if owner || r == Role::User => {
                ack(&q, "").await;
                ctx.show(peer, user, mid, Screen::PermsRole(r)).await
            }
            Some(_) => alert(&q, "⛔ Права админов меняет только владелец").await,
            None => alert(&q, menu::NOT_READY).await,
        },
        d if d.starts_with("perm_mods:") => match Role::from_key(&d["perm_mods:".len()..]) {
            Some(r) if owner || r == Role::User => {
                ack(&q, "").await;
                ctx.show(peer, user, mid, Screen::PermsMods(r)).await
            }
            Some(_) => alert(&q, "⛔ Права админов меняет только владелец").await,
            None => alert(&q, menu::NOT_READY).await,
        },
        d if d.starts_with("pmod:") => {
            let parsed = d["pmod:".len()..].split_once(':').and_then(|(r, tail)| {
                let (id, mp) = tail.rsplit_once(':')?;
                Some((Role::from_key(r)?, id.to_string(), zstate::roles::ModPerm::from_key(mp)?))
            });
            match parsed {
                Some((r, id, mp)) => {
                    if !ctx.roles.may_change_mod(role, r, &id, mp) {
                        alert(&q, "🔒 Эту функцию вы менять не можете").await;
                        return;
                    }
                    let now_on = !ctx.roles.stored_mod(r, &id, mp);
                    if ctx.roles.set_mod(r, &id, mp, now_on) {
                        log(&format!("Права модуля {id}: {} / {}: {} (меняет {})", r.label(), mp.key(), if now_on { "вкл" } else { "выкл" }, role.label()));
                        ack(&q, if now_on { "✅ Включено" } else { "⬜ Выключено" }).await;
                    } else {
                        alert(&q, "Не удалось сохранить права").await;
                    }
                    ctx.show(peer, user, mid, Screen::PermsMods(r)).await
                }
                None => alert(&q, menu::NOT_READY).await,
            }
        }
        d if d.starts_with("perm:") => {
            let mut it = d["perm:".len()..].splitn(2, ':');
            match (it.next().and_then(Role::from_key), it.next().and_then(Perm::from_key)) {
                (Some(r), Some(p)) => {
                    if !ctx.roles.may_change(role, r, p) {
                        alert(&q, "🔒 Эту функцию вы менять не можете").await;
                        return;
                    }
                    let now_on = !ctx.roles.stored(r, p);
                    if ctx.roles.set_perm(r, p, now_on) {
                        log(&format!("Права: {} / {}: {} (меняет {})", r.label(), p.key(), if now_on { "вкл" } else { "выкл" }, role.label()));
                        ack(&q, &format!("{} {}", if now_on { "✅ Включено:" } else { "⬜ Выключено:" }, p.label())).await;
                    } else {
                        alert(&q, "Не удалось сохранить права").await;
                    }
                    ctx.show(peer, user, mid, Screen::PermsRole(r)).await
                }
                _ => alert(&q, menu::NOT_READY).await,
            }
        }
        "vol_mode" => {
            let now = ctx.settings.update(|s| s.volume_native = !s.volume_native).volume_native;
            ack(&q, if now { "🔔 Громкость: штатный метод" } else { "🔕 Громкость: тихий метод" }).await;
            ctx.show(peer, user, mid, Screen::Volume).await
        }
        d if d.starts_with("vol_") => {
            let val: u8 = d[4..].parse().unwrap_or(65).min(100);
            let say = ctx.apply_volume(val).await;
            ack(&q, &say).await;
            ctx.show(peer, user, mid, Screen::Volume).await
        }
        d if d.starts_with("rgb_") => {
            let (cmd, say) = match d {
                "rgb_rainbow" => (zstation::display::rgb("rainbow 0.08"), "🌈 Радуга запущена!".to_string()),
                "rgb_breathe" => (zstation::display::rgb("breathe 180 0 255 0.04"), "💜 Пульсация запущена!".to_string()),
                "rgb_spin" => (zstation::display::rgb("spin 0.08"), "🌀 Спин запущен!".to_string()),
                "rgb_police" => (zstation::display::rgb("police 0.08"), "🚨 Полиция!".to_string()),
                "rgb_notify" => (zstation::display::rgb("notify"), "⚡ Вспышка!".to_string()),
                "rgb_off" => (zstation::display::rgb("stop"), "⏹️ Подсветка выключена".to_string()),
                other => match other.strip_prefix("rgb_c_").and_then(zstation::display::rgb_color) {
                    Some(c) => (zstation::display::rgb(&format!("static {c}")), format!("🎨 Цвет {}!", &other[6..])),
                    None => {
                        alert(&q, menu::NOT_READY).await;
                        return;
                    }
                },
            };
            ack(&q, &say).await;
            let _ = run_sh(&cmd, 15).await;
        }
        d if d.starts_with("scr_") => match d {
            "scr_custom" => {
                ack(&q, "").await;
                ctx.show(peer, user, mid, Screen::Prompt(Mode::ScreenText)).await
            }
            _ => {
                let (cmd, say) = match d {
                    "scr_bright_max" => (zstation::display::led("max"), "🔆 100% Яркость (обход ALS)!".to_string()),
                    "scr_bright_night" => (zstation::display::led("brightness 25"), "🌙 Ночной режим 10%".to_string()),
                    "scr_clear" => (zstation::display::led("clear"), "⏹️ Экран очищен".to_string()),
                    _ => {
                        alert(&q, menu::NOT_READY).await;
                        return;
                    }
                };
                ack(&q, &say).await;
                let _ = run_sh(&cmd, 15).await;
            }
        },
        d if d.starts_with("tmr_") => {
            let val = &d[4..];
            if val == "stop" {
                let was = ctx.stop_timer().await | ctx.stop_ring().await;
                ack(&q, if was { "⏹️ Остановлено!" } else { "Таймер не запущен" }).await;
            } else if let Ok(sec) = val.parse::<u64>() {
                ctx.start_timer(peer, sec);
                ack(&q, &format!("⏱️ Таймер на {} мин запущен!", sec / 60)).await;
            }
            ctx.show(peer, user, mid, Screen::Timer).await
        }
        d if d.starts_with("alm_") => match d {
            "alm_set" => {
                ack(&q, "").await;
                ctx.show(peer, user, mid, Screen::Prompt(Mode::AlarmTime)).await
            }
            "alm_cancel" => {
                let was = ctx.cancel_alarm();
                ack(&q, if was { "🚫 Будильник отменён" } else { "Будильник не поставлен" }).await;
                ctx.show(peer, user, mid, Screen::Timer).await
            }
            "alm_stop" => {
                let was = ctx.stop_ring().await;
                ack(&q, if was { "🔕 Звук выключен" } else { "Ничего не звонит" }).await;
                if mid.is_some() && ctx.panels.lock().unwrap_or_else(|e| e.into_inner()).get(&user) == mid.as_ref() {
                    ctx.show(peer, user, mid, Screen::Timer).await
                }
            }
            x if x.starts_with("alm_tz:") => {
                let step: i32 = x["alm_tz:".len()..].parse().unwrap_or(0);
                let s = ctx.settings.update(|s| s.tz_min = Some((s.tz_min.unwrap_or(0) + step).clamp(-720, 840)));
                ack(&q, &format!("🌍 Часовой пояс: {}", zstation::clock::fmt_tz(s.tz_min.unwrap_or(0)))).await;
                ctx.show(peer, user, mid, Screen::Timer).await
            }
            _ => alert(&q, menu::NOT_READY).await,
        },
        d if d.starts_with("wrk_") => {
            let urls = ctx.worker_urls();
            match d {
                "wrk_add" => {
                    if urls.len() >= 8 {
                        alert(&q, "Достаточно: не больше 8 Worker").await;
                    } else {
                        ack(&q, "").await;
                        ctx.show(peer, user, mid, Screen::Prompt(Mode::WorkerAdd)).await;
                    }
                }
                "wrk_test" => {
                    ack(&q, "🧪 Проверяю Worker...").await;
                    let mut lines = Vec::new();
                    for w in ctx.bridge.workers() {
                        lines.push(match ctx.bridge.test_worker(&w).await {
                            Ok(ms) => format!("✅ `{}`: отвечает за {ms} мс", w.url()),
                            Err(e) => format!("❌ `{}`: {e}", w.url()),
                        });
                    }
                    let note = format!("🧪 **Проверка Worker:**\n{}", lines.join("\n"));
                    ctx.show(peer, user, mid, Screen::Workers(Some(note))).await;
                }
                x if x.starts_with("wrk_edit:") => match x["wrk_edit:".len()..].parse::<usize>() {
                    Ok(i) if i < urls.len() => {
                        ack(&q, "").await;
                        ctx.show(peer, user, mid, Screen::Prompt(Mode::WorkerEdit(i))).await;
                    }
                    _ => alert(&q, "Такого Worker уже нет").await,
                },
                x if x.starts_with("wrk_del:") => match x["wrk_del:".len()..].parse::<usize>() {
                    Ok(i) if i < urls.len() => {
                        let mut list = ctx.bridge.workers();
                        let gone = list.remove(i).url();
                        ctx.store_workers(list);
                        log(&format!("Worker удалён: {gone}"));
                        ack(&q, "🗑️ Worker удалён").await;
                        ctx.show(peer, user, mid, Screen::Workers(Some(format!("🗑️ Удалён: `{gone}`")))).await;
                    }
                    _ => alert(&q, "Такого Worker уже нет").await,
                },
                _ => alert(&q, menu::NOT_READY).await,
            }
        }
        d if d.starts_with("siren_") => match d {
            "siren_on" | "siren_sound_only" => {
                let mode = if d == "siren_on" { "start" } else { "siren_only" };
                log(&format!("СИРЕНА ({mode}) включена пользователем {user} ({})", role.label()));
                // громкость до тревоги запоминается (один раз: повторное нажатие не затирает её громкостью 100%)
                let marker = ctx.base.join(".siren_vol");
                if !marker.exists() {
                    if let Some(v) = crate::ctx::current_volume().await {
                        let _ = std::fs::write(&marker, v.to_string());
                    }
                }
                ack(&q, "🚨 Тревога!").await;
                let nd = if ctx.caps.display { "" } else { " nodisplay" };
                let _ = run_sh(&format!("setsid nohup sh {}/alarm_helper.sh {mode}{nd} >/dev/null 2>&1 &", zstation::system::opt_dir()), 10).await;
                ctx.show(peer, user, mid, Screen::Siren(Some("🔴 **Сирена ВКЛЮЧЕНА.** Вернуть всё как было: кнопка «Стоп».".into()))).await;
            }
            "siren_off" => {
                log(&format!("Сирена выключена пользователем {user}"));
                ack(&q, "⏹️ Тревога выключена").await;
                let nd = if ctx.caps.display { "" } else { " nodisplay" };
                let _ = run_sh(&format!("sh {}/alarm_helper.sh stop{nd}", zstation::system::opt_dir()), 15).await;
                let marker = ctx.base.join(".siren_vol");
                let back = std::fs::read_to_string(&marker).ok().and_then(|t| t.trim().parse::<u8>().ok());
                let _ = std::fs::remove_file(&marker);
                if let Some(v) = back {
                    let _ = run_sh(&zstation::audio::volume_cmd(v), 10).await;
                }
                let note = match back {
                    Some(v) => format!("⚪ **Сирена выключена.** Звук остановлен, подсветка убрана, громкость вернулась к {v}%."),
                    None => "⚪ **Сирена выключена.** Звук остановлен, подсветка убрана.".to_string(),
                };
                ctx.show(peer, user, mid, Screen::Siren(Some(note))).await;
            }
            _ => alert(&q, menu::NOT_READY).await,
        },
        "action_ping_test" => {
            ack(&q, "⏳ Тестирую сеть...").await;
            ctx.show(peer, user, mid, Screen::Note("🌐 **Тестирование сетевого соединения Яндекс Станции...**\nПинг роутера, Yandex DNS и серверов Telegram...".into())).await;
            let r = run_sh(zstation::terminal::PING_SCRIPT, 15).await;
            ctx.show(peer, user, mid, Screen::Ping(r.out)).await
        }
        "sys_fastfetch" | "sys_storage" => {
            ack(&q, "⏳ Выполнение команды...").await;
            let (label, cmd) = if data == "sys_fastfetch" { ("fastfetch", zstation::terminal::FASTFETCH_CMD) } else { ("df / free", "df -h / /bkupgrade; free -m") };
            ctx.run_to_out(peer, user, mid, label, cmd).await
        }
        d if d.starts_with("term_exec_") || d.starts_with("term_rerun:") => {
            ack(&q, "⏳ Выполнение команды...").await;
            let (shown, cmd) = match d.strip_prefix("term_exec_") {
                Some(sub) => (sub.to_string(), term_exec_cmd(sub).to_string()),
                None => {
                    let c = d["term_rerun:".len()..].to_string();
                    (c.clone(), c)
                }
            };
            ctx.run_to_out(peer, user, mid, &shown, &cmd).await
        }
        "action_clean_cache" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::CleanAsk).await
        }
        "cache_run" => {
            ack(&q, "🧹 Очищаю кэш...").await;
            let dir = data_dir().await;
            let r = run_sh(&zstation::terminal::clean_cache_cmd(&dir), 20).await;
            let t = format!("✅ **Кэш и логи очищены, ОЗУ освобождена.**\n\n```text\n{}\n```", safe_block(&r.out));
            ctx.show(peer, user, mid, Screen::Note(t)).await
        }
        "sys_reboot_ask" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::Reboot).await
        }
        "sys_reboot_confirm" => {
            ack(&q, "🔄 Перезагрузка...").await;
            ctx.show(peer, user, mid, Screen::Note("🔄 **Команда reboot отправлена на Станцию.**\n\nБот поднимется сам через 1-2 минуты. После этого нажмите /start.".into())).await;
            log(&format!("Перезагрузка колонки по команде пользователя {user} ({})", role.label()));
            let _ = run_sh("sync; reboot", 10).await;
        }
        "access_new" => {
            ack(&q, "").await;
            ctx.show(peer, user, mid, Screen::AddWho).await
        }
        d if d.starts_with("access_new:") => match Role::from_key(&d["access_new:".len()..]) {
            Some(r) if r == Role::User || owner => {
                ack(&q, "").await;
                ctx.show(peer, user, mid, Screen::Prompt(Mode::AddPerson(r))).await
            }
            _ => alert(&q, "⛔ Назначать админов может только владелец").await,
        },
        "access_del_user" => {
            if menu::delete_list(&ctx.access.load(), &ctx.roles.admins(), ctx.cfg.admin_id, owner).is_empty() {
                alert(&q, "Список дополнительных людей пуст!").await;
            } else {
                ack(&q, "").await;
                ctx.show(peer, user, mid, Screen::AccessDel).await
            }
        }
        d if d.starts_with("access_deladm:") => {
            let t = &d["access_deladm:".len()..];
            ctx.roles.remove_admin(t);
            alert(&q, &format!("Админ {t} больше не админ (доступ пользователя остаётся, если был)")).await;
            ctx.show(peer, user, mid, Screen::Access(None)).await
        }
        d if d.starts_with("access_del:") => {
            let t = &d["access_del:".len()..];
            ctx.access.remove(t);
            alert(&q, &format!("Доступ для {t} удален!")).await;
            ctx.show(peer, user, mid, Screen::Access(None)).await
        }
        _ => {
            if menu::is_ready(&data) {
                log(&format!("ВНИМАНИЕ: кнопка {data} помечена готовой, но не обработана"));
            }
            alert(&q, menu::NOT_READY).await;
        }
    }
}

async fn handle_input(ctx: &Arc<Ctx>, peer: PeerRef, user: i64, mode: Mode, text: &str) {
    if menu::is_cancel(text) {
        ctx.set_mode(user, None);
        let to = ctx.nav.back(user);
        ctx.show(peer, user, None, nav_screen(to)).await;
        return;
    }
    let allowed = match mode.perm() {
        Some(p) => ctx.can(user, p),
        None => ctx.role(user) == Role::Owner,
    };
    if !allowed {
        ctx.set_mode(user, None);
        ctx.deny(peer, user, None).await;
        return;
    }
    match mode {
        Mode::AddPerson(role) => {
            if role == Role::Admin && ctx.role(user) != Role::Owner {
                ctx.deny(peer, user, None).await;
                return;
            }
            let t = text.trim();
            if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) {
                match t.parse::<i64>() {
                    Ok(id) => {
                        if role == Role::Admin {
                            ctx.roles.add_admin_id(id);
                        }
                        ctx.access.add_id(id);
                        ctx.show(peer, user, None, Screen::Access(Some(format!("✅ {} с ID `{id}` успешно добавлен!", role.label())))).await;
                    }
                    Err(_) => ctx.show(peer, user, None, Screen::Note("⚠️ Слишком длинный ID. Откройте «Управление доступом» и попробуйте еще раз.".into())).await,
                }
            } else {
                let uname = t.trim_start_matches('@').trim().to_string();
                let ok = if role == Role::Admin { ctx.roles.add_admin_username(&uname) } else { true };
                if ok && ctx.access.add_username(&uname) {
                    ctx.show(peer, user, None, Screen::Access(Some(format!("✅ {} **@{uname}** успешно добавлен!", role.label())))).await;
                } else {
                    ctx.show(peer, user, None, Screen::Note("⚠️ Не удалось распознать @username или ID. Откройте «Управление доступом» и попробуйте еще раз.".into())).await;
                }
            }
        }
        Mode::AlarmTime => match zstation::clock::parse_clock(text) {
            Some((h, m)) => {
                let now = unix_now();
                let secs = zstation::clock::secs_until(h, m, zstation::clock::local_sod(now, ctx.tz_min()));
                ctx.set_alarm(Some(peer), now + secs);
                log(&format!("Будильник: {h:02}:{m:02} ({})", zstation::clock::fmt_in(secs)));
                ctx.set_mode(user, None);
                ctx.show(peer, user, None, Screen::Timer).await;
            }
            None => ctx.show(peer, user, None, Screen::Note("❌ Не разобрала время. Пример: `7:30`, `07:30` или `0730`. Откройте «Таймер / Будильник» и попробуйте ещё раз.".into())).await,
        },
        Mode::WorkerAdd | Mode::WorkerEdit(_) => {
            let Some(w) = WorkerCfg::parse(text) else {
                ctx.show(peer, user, None, Screen::Workers(Some("⚠️ Не разобрал адрес. Нужен вид `https://имя.аккаунт.workers.dev`.".into()))).await;
                ctx.set_mode(user, None);
                return;
            };
            let mut list = ctx.bridge.workers();
            let edit = if let Mode::WorkerEdit(i) = mode { Some(i) } else { None };
            if list.iter().enumerate().any(|(i, x)| *x == w && Some(i) != edit) {
                ctx.show(peer, user, None, Screen::Workers(Some("⚠️ Такой Worker уже есть в списке.".into()))).await;
                ctx.set_mode(user, None);
                return;
            }
            let res = ctx.bridge.test_worker(&w).await;
            match edit {
                Some(i) if i < list.len() => list[i] = w.clone(),
                _ => list.push(w.clone()),
            }
            ctx.store_workers(list);
            log(&format!("Worker {}: {}", if edit.is_some() { "изменён" } else { "добавлен" }, w.url()));
            let note = match res {
                Ok(ms) => format!("✅ `{}` сохранён, отвечает за {ms} мс.", w.url()),
                Err(e) => format!("⚠️ `{}` сохранён, но проверка не прошла: {e}\nИсправьте адрес кнопкой ✏️ или удалите.", w.url()),
            };
            ctx.set_mode(user, None);
            ctx.show(peer, user, None, Screen::Workers(Some(note))).await;
        }
        Mode::Volume => {
            // число от 1 до 100 ставит именно эту громкость; громкость выше 50% требует своего права
            match text.trim().trim_end_matches('%').trim().parse::<u8>() {
                Ok(v) if (1..=100).contains(&v) => {
                    if v > 50 && !ctx.can(user, Perm::VolumeHigh) {
                        ctx.show(peer, user, None, Screen::Note("⛔ **Громкость выше 50% вам недоступна.** Отправьте число от 1 до 50.".into())).await;
                        return;
                    }
                    let _ = ctx.apply_volume(v).await;
                    log(&format!("Громкость {v}% (числом) от пользователя {user}"));
                    ctx.show(peer, user, None, Screen::Volume).await;
                }
                _ => {
                    ctx.show(peer, user, None, Screen::Note("❌ Нужно число от 1 до 100. Откройте «Громкость» и попробуйте ещё раз.".into())).await;
                    ctx.set_mode(user, None);
                }
            }
        }
        Mode::SoundPath => ctx.set_sound_path(peer, user, text).await,
        Mode::AskAlice | Mode::Tts => {
            ctx.on_alice_input(peer, user, mode, text).await;
        }
        Mode::ScriptUpload => {
            ctx.show(peer, user, None, Screen::Note("📎 Нужен файл, а не текст. Откройте «Загрузить скрипт» и попробуйте ещё раз.".into())).await;
            ctx.set_mode(user, None);
        }
        Mode::SoundUpload => {
            ctx.show(peer, user, None, Screen::Note("📎 Нужен файл или голосовое сообщение, а не текст. Откройте «Звук» или «Саундборд» и попробуйте ещё раз.".into())).await;
            ctx.set_mode(user, None);
        }
        Mode::CustTitle | Mode::CustCmd | Mode::CustEditCmd | Mode::CustWords | Mode::CustCfg => {
            ctx.on_custom_input(peer, user, mode, text).await;
        }
        Mode::ScreenText => {
            let shown: String = text.chars().take(4).collect::<String>().to_uppercase();
            let _ = run_sh(&zstation::display::screen_text_cmd(text), 10).await;
            ctx.set_mode(user, None);
            let to = ctx.nav.back(user);
            ctx.show(peer, user, None, nav_screen(to)).await;
            let _ = ctx.client.send_message(peer, md(&format!("✅ На экран выведено: **{shown}**"))).await;
        }
        Mode::Terminal => {
            ctx.run_to_out(peer, user, None, text, text).await;
        }
    }
}

pub async fn on_message(ctx: Arc<Ctx>, m: Message) {
    if m.outgoing() {
        return;
    }
    let user = m.sender_id().and_then(|p| p.bare_id()).unwrap_or(0);
    let uname = username_of(m.sender());
    let Ok(Some(peer)) = m.peer_ref().await else { return };
    ctx.resolve_owner(&m, user, &uname).await;
    let Some(role) = ctx.roles.role_of(&ctx.access, user, &uname) else {
        log(&format!("Unauthorized message from user {user} (@{uname})"));
        let _ = m
            .reply(md("⛔ **Доступ запрещен!**\n\nЭтот бот управляет персональной Яндекс Станцией.\nПопросите владельца добавить ваш **@username** через кнопку *«👥 Управление доступом»* в меню бота."))
            .await;
        return;
    };
    ctx.set_role(user, role);
    ctx.set_uname(user, &uname);
    let text = m.text().trim().to_string();
    if let (Some(Mode::SoundUpload), Some(grammers_client::media::Media::Document(d))) = (ctx.mode(user), m.media()) {
        if ctx.can(user, Perm::Soundboard) {
            ctx.receive_sound(&m, peer, user, d.name().unwrap_or("sound"), d.size().unwrap_or(0)).await;
            let _ = m.delete().await;
        }
        return;
    }
    if let (Some(Mode::ScriptUpload), Some(grammers_client::media::Media::Document(d))) = (ctx.mode(user), m.media()) {
        if ctx.can(user, Perm::Custom) {
            ctx.receive_script(&m, peer, user, d.name().unwrap_or("script"), d.size().unwrap_or(0)).await;
            let _ = m.delete().await;
        }
        return;
    }
    if let (None, Some(grammers_client::media::Media::Document(d))) = (ctx.mode(user), m.media()) {
        if d.mime_type().is_some_and(|t| t.starts_with("audio")) {
            if ctx.can(user, Perm::Walkie) {
                ctx.walkie(&m, peer, user).await;
                let _ = m.delete().await;
            } else {
                ctx.deny(peer, user, None).await;
            }
            return;
        }
    }
    if text.is_empty() {
        return; // прочие вложения без подписи не поддерживаются
    }
    // сообщение пришло, пока бот был выключен (или Telegram отдал уже обработанное заново после обрыва): команды не исполняются,
    // лишний /start убирается, панель сама не отправляется. Нужна панель: написать /start.
    let age = unix_now().saturating_sub(u64::try_from(m.date().as_second()).unwrap_or(0));
    if age > 90 {
        let low = text.to_lowercase();
        if low == "/menu" || (low == "/start" && !ctx.claim_start(peer, user, m.id()).await) {
            let _ = m.delete().await;
        }
        return;
    }
    let tidy = || async {
        // чат остаётся чистым: команда пользователя убирается, ответ виден на панели
        let _ = m.delete().await;
    };
    let low = text.to_lowercase();
    // выход из терминала или отмена ввода работают всегда
    let mut mode = ctx.mode(user);
    if mode == Some(Mode::Volume) && low.starts_with('/') && !menu::is_cancel(&low) {
        ctx.set_mode(user, None); // команды вроде /timer работают и на экране громкости
        mode = None;
    }
    if mode == Some(Mode::Terminal) && matches!(low.as_str(), "/exit" | "exit" | "quit" | "/menu") {
        ctx.nav.reset(user);
        ctx.show(peer, user, None, Screen::Main).await;
        tidy().await;
        return;
    }
    if low == "/start module_example" {
        // ссылка «тут» в подсказке загрузки скрипта: шаблон модуля файлом в чат, панель и режим загрузки остаются как были
        if ctx.can(user, Perm::Custom) {
            ctx.send_module_example(peer).await;
        } else {
            ctx.deny(peer, user, None).await;
        }
        tidy().await;
        return;
    }
    if matches!(low.as_str(), "/start" | "/menu") {
        // один /start в чате остаётся как удобная кнопка (даже если в чате одна панель), остальные убираются
        let first = low == "/start" && ctx.claim_start(peer, user, m.id()).await;
        ctx.fresh_panel(peer, user).await;
        if !first {
            tidy().await;
        }
        return;
    }
    if let Some(mode) = mode {
        handle_input(&ctx, peer, user, mode, &text).await;
        tidy().await;
        return;
    }
    if let Some(cmd) = text.strip_prefix("/sh ").or_else(|| text.strip_prefix("/shell ")) {
        let cmd = cmd.trim();
        if !cmd.is_empty() {
            if !ctx.can(user, Perm::Terminal) {
                ctx.deny(peer, user, None).await;
            } else {
                ctx.nav.go(user, Nav::Sys);
                ctx.run_to_out(peer, user, None, cmd, cmd).await;
            }
            tidy().await;
            return;
        }
    }
    let gated = |p: Perm| ctx.can(user, p);
    if let Some(q) = text.strip_prefix("/ask ").or_else(|| text.strip_prefix("/alice ")) {
        if !q.trim().is_empty() {
            if gated(Perm::AskAlice) {
                ctx.on_alice_input(peer, user, Mode::AskAlice, q).await;
            } else {
                ctx.deny(peer, user, None).await;
            }
            tidy().await;
            return;
        }
    }
    match low.as_str() {
        "/terminal" | "/term" | "/sh" | "/shell" => {
            if gated(Perm::Terminal) {
                ctx.show(peer, user, None, Screen::Terminal).await
            } else {
                ctx.deny(peer, user, None).await
            }
        }
        "/fakeban" | "/ban" | "/fake_ban" => {
            if gated(Perm::FakeBan) {
                crate::features::alice::fake_ban(false);
                ctx.show(peer, user, None, Screen::Note(crate::features::alice::ban_note("Верхний светодиодный круг горит красным."))).await
            } else {
                ctx.deny(peer, user, None).await
            }
        }
        "/status" => {
            if gated(Perm::System) {
                ctx.show(peer, user, None, Screen::Status).await
            } else {
                ctx.deny(peer, user, None).await
            }
        }
        "/screen" => {
            if !ctx.caps.display {
                ctx.show(peer, user, None, Screen::Note("ℹ️ У этой колонки нет экрана, команда не поддерживается.".into())).await
            } else if gated(Perm::Screen) {
                ctx.show(peer, user, None, Screen::Display).await
            } else {
                ctx.deny(peer, user, None).await
            }
        }
        "/timer" | "/alarm" => {
            if gated(Perm::Timer) {
                ctx.show(peer, user, None, Screen::Timer).await
            } else {
                ctx.deny(peer, user, None).await
            }
        }
        _ => {
            if let Some(arg) = low.strip_prefix("/alarm ").or_else(|| low.strip_prefix("/timer ")) {
                if !gated(Perm::Timer) {
                    ctx.deny(peer, user, None).await;
                } else if arg.contains(':') || arg.contains('.') {
                    // время суток: «/alarm 07:30»
                    match zstation::clock::parse_clock(arg) {
                        Some((h, mi)) => {
                            let now = unix_now();
                            ctx.set_alarm(Some(peer), now + zstation::clock::secs_until(h, mi, zstation::clock::local_sod(now, ctx.tz_min())));
                            ctx.show(peer, user, None, Screen::Timer).await;
                        }
                        None => ctx.show(peer, user, None, Screen::Note("❌ Неверное время. Используй: `/alarm 07:30`".into())).await,
                    }
                } else {
                    match zstation::clock::parse_timer_arg(arg) {
                        Some(secs) => {
                            ctx.start_timer(peer, secs);
                            ctx.show(peer, user, None, Screen::Timer).await;
                        }
                        None => {
                            ctx.show(peer, user, None, Screen::Note("❌ Неверный формат. Используй: `/alarm 5m`, `/alarm 30s` (до 6 часов) или `/alarm 07:30`".into())).await;
                        }
                    }
                }
            } else {
                // любые другие сообщения: просто показать панель
                ctx.show(peer, user, None, Screen::Main).await;
            }
        }
    }
    tidy().await;
}
