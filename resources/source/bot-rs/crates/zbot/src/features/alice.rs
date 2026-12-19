//! Разделы, которые говорят с Алисой и звуком: плеер, «Спросить у Алисы», «Сказать вслух», звуковые темы, фейковый бан, рация.
use crate::ctx::{ack, alert, Ctx, Mode, Screen};
use crate::features::voice;
use crate::log::log;
use crate::menu;
use grammers_client::message::Message;
use grammers_client::session::types::PeerRef;
use grammers_client::update::CallbackQuery;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use zstate::history::{stamp_from_unix, Event};
use zstate::settings::Settings;
use zstation::clock::unix_now;
use zstation::shell::run_sh;

/// Момент последнего фейкового бана (секунды Unix): авто-бан не чаще раза в 12 секунд, сброс красного только после последнего.
/// Сколько секунд после голосового записывается ответ из комнаты: человек часто думает пару секунд перед ответом.
const WALKIE_REPLY_SECS: u32 = 10;
static LAST_BAN: AtomicU64 = AtomicU64::new(0);
static LAST_BAN_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Красное кольцо и звук `fake_ban`. `keep_red`: красный остаётся, пока его не сбросят (авто-бан).
pub fn fake_ban(keep_red: bool) {
    let t = now_ms();
    LAST_BAN_MS.store(t, Ordering::SeqCst);
    LAST_BAN.store(unix_now(), Ordering::SeqCst);
    tokio::spawn(async move {
        let _ = run_sh(&zstation::display::rgb("static 255 0 0"), 10).await;
        if let Some(p) = zstation::audio::sound_path("fake_ban").filter(|p| zstation::target::is_file(p)) {
            let _playing = voice::Playing::new();
            zstation::playback::play_wav(&p).await;
        } else {
            log("Фейковый бан: нет файла fake_ban.wav в каталоге звуков, только подсветка");
        }
        if !keep_red {
            tokio::time::sleep(Duration::from_millis(11_500)).await;
            if LAST_BAN_MS.load(Ordering::SeqCst) == t {
                let _ = run_sh(&zstation::display::rgb("stop"), 10).await;
            }
        }
    });
}

fn play_theme(st: &Settings, ask: bool) {
    let name = zstation::alice::theme_sound(&st.theme, ask);
    if let Some(p) = zstation::audio::sound_path(name).filter(|p| zstation::target::is_file(p)) {
        tokio::spawn(async move {
            zstation::playback::play_wav(&p).await;
        });
    }
}

/// Строка журнала про обращение к Алисе. `spotted`: услышано слово «Алиса» (звук темы), иначе распознана фраза.
/// Авто-бан срабатывает на любую из двух строк, раз в 12 секунд, и сообщает владельцу (событие `fakeban`).
pub fn on_wake(st: &Settings, spotted: bool, events: &tokio::sync::mpsc::UnboundedSender<Event>) {
    if spotted && st.theme_ask {
        play_theme(st, true);
    }
    if st.fake_ban_auto && unix_now().saturating_sub(LAST_BAN.load(Ordering::SeqCst)) > 12 {
        log("[Фейковый бан] авто-бан: к Алисе обратились");
        fake_ban(true);
        let _ = events.send(Event { date: String::new(), time: String::new(), user: String::new(), alice: String::new(), kind: "fakeban" });
    }
}

/// Текст, который появляется после запуска бана.
pub fn ban_note(red: &str) -> String {
    format!("🚫 **Запущен «Фейковый бан» на Яндекс Станции!**\n\n🔴 {red}\n💬 Алиса говорит: *«{}»*", menu::FAKE_BAN_PHRASE)
}

/// Алиса закончила ответ: звук темы.
pub fn on_answer(st: &Settings) {
    if st.theme_reply {
        play_theme(st, false);
    }
}

impl Ctx {
    /// `true`, если кнопка обработана здесь.
    pub async fn on_alice_callback(self: &Arc<Self>, q: &CallbackQuery, peer: PeerRef, user: i64, mid: Option<i32>, data: &str) -> bool {
        match data {
            "menu_media" => {
                ack(q, "").await;
                self.show(peer, user, mid, Screen::Media).await
            }
            d if d.starts_with("media_") => {
                let Some(phrase) = zstation::alice::media_phrase(&d["media_".len()..]) else {
                    alert(q, "Неизвестная кнопка плеера").await;
                    return true;
                };
                match zstation::alice::query(phrase).await {
                    Ok(()) => ack(q, &format!("🎵 Алисе передано: «{phrase}»")).await,
                    Err(e) => alert(q, &format!("⚠️ {e}")).await,
                }
            }
            "menu_sound_themes" | "theme_ask" | "theme_reply" | "theme_test" => {
                match data {
                    "theme_ask" => {
                        let s = self.settings.update(|s| s.theme_ask = !s.theme_ask);
                        ack(q, if s.theme_ask { "Звук при вопросе: ВКЛ 🔔" } else { "Звук при вопросе: ВЫКЛ ⚪" }).await;
                    }
                    "theme_reply" => {
                        let s = self.settings.update(|s| s.theme_reply = !s.theme_reply);
                        ack(q, if s.theme_reply { "Звук при ответе: ВКЛ 💬" } else { "Звук при ответе: ВЫКЛ ⚪" }).await;
                    }
                    "theme_test" => {
                        play_theme(&self.settings.load(), true);
                        ack(q, "▶️ Воспроизвожу звук активной темы...").await;
                        return true;
                    }
                    _ => ack(q, "").await,
                }
                self.show(peer, user, mid, Screen::Themes).await
            }
            d if d.starts_with("set_theme:") => {
                let key = &d["set_theme:".len()..];
                if let Some(t) = zstation::alice::THEMES.iter().find(|t| t.0 == key) {
                    self.settings.update(|s| s.theme = key.to_string());
                    play_theme(&self.settings.load(), true);
                    ack(q, &format!("Выбрана тема: {}", t.1)).await;
                } else {
                    ack(q, "").await;
                }
                self.show(peer, user, mid, Screen::Themes).await
            }
            "menu_fake_ban" => {
                ack(q, "").await;
                self.show(peer, user, mid, Screen::FakeBan).await
            }
            "fb_now" => {
                fake_ban(false);
                log(&format!("Фейковый бан запущен пользователем {user}"));
                alert(q, "🚫 Фейковый бан запущен!").await;
                self.show(peer, user, mid, Screen::Note(ban_note("Верхний светодиодный круг загорелся красным."))).await
            }
            "fb_auto" => {
                *self.notify_ban.lock().unwrap_or_else(|e| e.into_inner()) = Some(peer);
                let s = self.settings.update(|s| s.fake_ban_auto = !s.fake_ban_auto);
                ack(q, if s.fake_ban_auto { "🪤 Авто-бан ВКЛЮЧЁН: на любое обращение к Алисе колонка выдаст бан." } else { "🪤 Авто-бан выключен." }).await;
                self.show(peer, user, mid, Screen::FakeBan).await
            }
            "fb_reset" => {
                let _ = run_sh(&zstation::display::rgb("stop"), 10).await;
                ack(q, "⚪ Красный диод выключен").await;
            }
            "action_ask_alice" => {
                ack(q, "").await;
                self.show(peer, user, mid, Screen::Prompt(Mode::AskAlice)).await
            }
            "action_tts" => {
                ack(q, "").await;
                self.show(peer, user, mid, Screen::Prompt(Mode::Tts)).await
            }
            "action_voice_walkie" => {
                ack(q, "").await;
                self.show(peer, user, mid, Screen::Note(menu::WALKIE_TEXT.to_string())).await
            }
            _ => return false,
        }
        true
    }

    /// Сообщение владельцу: сработал авто-бан (тому, кто его включил).
    pub async fn notify_fake_ban(&self) {
        let Some(peer) = *self.notify_ban.lock().unwrap_or_else(|e| e.into_inner()) else { return };
        let text = "🪤 **Сработал Авто-бан на Станции!**\n\n🗣️ Кто-то обратился к Алисе возле колонки!\n🔴 Верхний светодиодный круг загорелся красным, и Алиса произнесла сообщение о блокировке ПО.";
        if let Err(e) = self.client.send_message(peer, crate::fmt::md(text)).await {
            log(&format!("уведомление об авто-бане: {e}"));
        }
    }

    /// Ввод для «Спросить у Алисы» и «Сказать вслух». `false`, если режим не отсюда.
    pub async fn on_alice_input(self: &Arc<Self>, peer: PeerRef, user: i64, mode: Mode, text: &str) -> bool {
        match mode {
            Mode::AskAlice => {
                self.set_mode(user, None);
                let q = text.trim().to_string();
                if self.settings.load().fake_ban_auto {
                    fake_ban(true);
                    self.show(peer, user, None, Screen::Note(format!("🗣️ **Вы спросили:** «{q}»\n\n🚫 **СТАНЦИЯ ЗАБЛОКИРОВАНА! (Фейковый бан)**\n\n💬 *«{}»*\n\n🔴 Верхний светодиодный круг горит красным.", menu::FAKE_BAN_PHRASE))).await;
                    return true;
                }
                self.show(peer, user, None, Screen::Note("🟣 **Алиса думает над ответом...**".into())).await;
                let mut rx = voice::expect_answer();
                let note = match zstation::alice::query(&q).await {
                    Err(e) => {
                        voice::stop_expecting();
                        format!("⚠️ {e}.")
                    }
                    Ok(()) => {
                        // первый кусок ответа ждём до 25 секунд, остальные собираем, пока Алиса не замолчит на 3 секунды
                        let mut parts: Vec<String> = Vec::new();
                        let mut wait = Duration::from_secs(25);
                        while let Ok(Some(p)) = tokio::time::timeout(wait, rx.recv()).await {
                            if !parts.contains(&p) {
                                parts.push(p);
                            }
                            wait = Duration::from_secs(3);
                        }
                        voice::stop_expecting();
                        if parts.is_empty() {
                            format!("🗣️ **Вы спросили:** «{q}»\n\n🟣 **Ответ прозвучал на колонке.**\nТекст ответа в журнале Алисы не появился, поэтому показать его здесь нельзя.")
                        } else {
                            format!("🗣️ **Вы спросили:** «{q}»\n\n🟣 **Алиса отвечает:**\n«{}»\n\n📻 *Озвучено через динамик Станции*", parts.join(" "))
                        }
                    }
                };
                self.show(peer, user, None, Screen::Note(note)).await;
            }
            Mode::Tts => {
                // режим остаётся включённым: можно слать сообщения подряд, пока не нажато «Назад»
                let t = text.trim().to_string();
                let tail = "\n\nОтправьте следующий текст или нажмите «Назад».";
                if t.chars().any(|c| c.is_ascii_alphabetic()) {
                    self.show(peer, user, None, Screen::Note(format!("⚠️ **Латиницу колонка не произнесёт** (выйдет бессвязный звук). Напишите слова русскими буквами, например «тэтээс» вместо «tts».{tail}"))).await;
                    self.set_mode(user, Some(Mode::Tts));
                    return true;
                }
                if self.settings.load().fake_ban_auto {
                    fake_ban(true);
                    self.show(peer, user, None, Screen::Note(format!("🗣️ **Вы хотели озвучить:** «{t}»\n\n🚫 **СТАНЦИЯ ЗАБЛОКИРОВАНА! (Фейковый бан)**\n\n💬 *«{}»*\n\n🔴 Верхний светодиодный круг горит красным.{tail}", menu::FAKE_BAN_PHRASE))).await;
                    self.set_mode(user, Some(Mode::Tts));
                    return true;
                }
                let note = match zstation::alice::say(&t).await {
                    Ok(()) => {
                        let (date, time) = stamp_from_unix(unix_now(), self.tz_min());
                        self.history.add(&Event { date, time, user: format!("Озвучить текст: «{t}»"), alice: "Воспроизведено вслух через динамик Станции".into(), kind: "tts" });
                        format!("🗣️ **Озвучиваю через колонку:** *«{t}»*\n\n✅ Готово!{tail}")
                    }
                    Err(e) => format!("⚠️ {e}.{tail}"),
                };
                self.show(peer, user, None, Screen::Note(note)).await;
                self.set_mode(user, Some(Mode::Tts));
            }
            _ => return false,
        }
        true
    }

    /// Рация: голосовое сообщение звучит в комнате, затем 5 секунд ответа записываются и отправляются обратно.
    pub async fn walkie(self: &Arc<Self>, m: &Message, peer: PeerRef, user: i64) {
        let ogg = std::env::temp_dir().join(format!("zbot_walkie_{user}.bin"));
        let wav = std::env::temp_dir().join(format!("zbot_walkie_{user}.wav"));
        let cleanup = || {
            let _ = std::fs::remove_file(&ogg);
            let _ = std::fs::remove_file(&wav);
        };
        self.show(peer, user, None, Screen::Note("🎙️ **Получено голосовое сообщение!**\n▶️ Воспроизвожу на колонке...".into())).await;
        if m.download_media(&ogg).await.is_err() {
            self.show(peer, user, None, Screen::Note("❌ Не удалось скачать голосовое из Telegram.".into())).await;
            return;
        }
        let remote = format!("/tmp/zbot_walkie_play_{user}.wav");
        let converted = zstation::audio::convert_to_wav(&ogg, &wav, 48000).await && zstation::target::push(&wav, &remote);
        if !converted {
            cleanup();
            self.show(peer, user, None, Screen::Note("❌ Не удалось перекодировать голосовое: нет ffmpeg (на колонке его предлагает поставить установщик, в режиме «связь с ПК» он нужен на компьютере).".into())).await;
            return;
        }
        let (date, time) = stamp_from_unix(unix_now(), self.tz_min());
        self.history.add(&Event { date, time, user: "🎙️ Голосовое сообщение через Telegram (Рация)".into(), alice: "Голос озвучен в комнате + записан ответ 10 сек.".into(), kind: "intercom" });
        let _ = run_sh(&zstation::display::rgb("static 0 255 255"), 10).await;
        {
            let _playing = voice::Playing::new();
            zstation::playback::play_wav(&remote).await;
        }
        let _ = zstation::target::remove(&remote);
        let _ = run_sh(&zstation::display::rgb("stop"), 10).await;
        self.show(peer, user, None, Screen::Note("🎙️ **Голосовое воспроизведено в комнате!**\n👂 Записываю ответ из комнаты (10 сек)...".into())).await;
        let cmd = zstation::record::record_cmd(zstation::system::opt_dir(), WALKIE_REPLY_SECS);
        let _ = run_sh(&cmd, 30).await;
        let raw = zstation::target::read(zstation::record::RECORD_FILE);
        let _ = zstation::target::remove(zstation::record::RECORD_FILE);
        let mono = raw.as_deref().and_then(zstation::record::mono_from_wav);
        cleanup();
        let Some(mono) = mono else {
            self.show(peer, user, None, Screen::Note("✅ Голосовое воспроизведено! (Ответ записать не удалось)".into())).await;
            return;
        };
        let out = std::env::temp_dir().join("walkie_reply.wav");
        let sent = match std::fs::write(&out, &mono) {
            Ok(()) => match self.client.upload_file(&out).await {
                Ok(up) => self.client.send_message(peer, crate::fmt::md("🎙️ **Ответ из комнаты (10 сек после сообщения):**").file(up)).await.is_ok(),
                Err(_) => false,
            },
            Err(_) => false,
        };
        let _ = std::fs::remove_file(&out);
        let note = if sent { Screen::Main } else { Screen::Note("✅ Голосовое воспроизведено, но отправить запись ответа не удалось.".into()) };
        self.show(peer, user, None, note).await;
    }
}
