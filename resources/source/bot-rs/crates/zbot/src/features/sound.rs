//! Звуки на колонке: звонок таймера и будильника, саундборд, загрузка своих файлов.
use crate::fmt::md;
use crate::log::log;
use crate::menu;
use crate::ctx::{ack, alert, markup, Ctx, Mode, Screen};
use crate::ui::cb;
use crate::features::voice;
use grammers_client::message::Message;
use grammers_client::session::types::PeerRef;
use grammers_client::update::CallbackQuery;
use std::sync::Arc;
use std::time::Duration;
use zstation::shell::run_sh;

const MAX_UPLOAD: usize = 15 * 1024 * 1024;
const KEEP_FREE_KB: u64 = 3 * 1024;

/// Файл начинается как wav (RIFF....WAVE).
fn is_wav(head: &[u8]) -> bool {
    head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WAVE"
}

/// Имя, которого ещё нет среди `taken`: `имя`, `имя_2`, `имя_3`...
fn unique_name(taken: &[String], base: &str) -> String {
    if !taken.iter().any(|n| n == base) {
        return base.to_string();
    }
    (2..).map(|i| format!("{base}_{i}")).find(|n| !taken.iter().any(|t| t == n)).unwrap_or_else(|| base.to_string())
}

impl Ctx {
    /// Выбранный звук таймера и будильника; если файла нет, то звук по умолчанию; если и его нет, то `None`.
    pub fn sound_file(&self) -> Option<String> {
        let chosen = self.settings.load().alarm_sound;
        let found = [chosen.as_str(), ""].into_iter().filter_map(zstation::audio::sound_path).find(|p| zstation::target::is_file(p));
        found
    }

    pub fn start_ring(self: &Arc<Self>, peer: Option<PeerRef>, text: String) {
        self.stop_ring_task();
        let ctx = self.clone();
        let handle = tokio::spawn(async move {
            let _playing = voice::Playing::new();
            let _ = run_sh(&zstation::display::rgb("notify"), 10).await;
            if let Some(peer) = peer {
                // уведомление нужно именно новым сообщением: правка панели не даёт звука
                let m = md(&text).reply_markup(markup(&vec![vec![cb("🔕 Выключить звук", "alm_stop")]]));
                if let Err(e) = ctx.client.send_message(peer, m).await {
                    log(&format!("уведомление: {e}"));
                }
            }
            match ctx.sound_file() {
                Some(path) => {
                    // до 6 повторов с паузами, потом тишина; «стоп» голосом прерывает
                    'rings: for _ in 0..6 {
                        zstation::playback::play_wav(&path).await;
                        for _ in 0..15 {
                            if voice::stop_requested() {
                                break 'rings;
                            }
                            tokio::time::sleep(Duration::from_millis(200)).await;
                        }
                    }
                }
                None => {
                    log("Звук таймера не найден в каталоге sounds: только подсветка");
                    tokio::time::sleep(Duration::from_secs(8)).await;
                }
            }
            let _ = run_sh(&format!("{}; {}", zstation::display::led("clear"), zstation::display::rgb("restore")), 10).await;
        });
        *self.ring.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    }

    pub fn stop_ring_task(&self) -> bool {
        let h = self.ring.lock().unwrap_or_else(|e| e.into_inner()).take();
        match h {
            Some(h) => {
                let was = !h.is_finished();
                h.abort();
                was
            }
            None => false,
        }
    }

    pub async fn stop_ring(&self) -> bool {
        let was = self.stop_ring_task();
        zstation::playback::stop_ours().await;
        if was {
            let _ = run_sh(&format!("{}; {}", zstation::display::led("clear"), zstation::display::rgb("restore")), 10).await;
        }
        was
    }

    /// Один раз сыграть файл (саундборд, предпрослушивание). Прежний звук прерывается.
    pub fn play_sound(&self, path: String) {
        tokio::spawn(async move {
            let _playing = voice::Playing::new();
            zstation::playback::stop_ours().await;
            zstation::playback::play_wav(&path).await;
        });
    }

    fn sound_by_index(&self, i: usize) -> Option<String> {
        zstation::audio::list_sounds().into_iter().nth(i)
    }

    /// Звуки саундборда по порядку (номер кнопки = номер в этом списке). Первый раз список строится из файлов
    /// без звуков, не относящихся к мемам; потом живёт в `board.json`. Файлы, которых нет на колонке, не показываются.
    pub fn board_names(&self) -> Vec<String> {
        let files = zstation::audio::list_sounds();
        let stored = match self.board.load() {
            Some(v) => v,
            None => {
                let v = zstation::audio::default_board(&files);
                let _ = self.board.save(&v);
                v
            }
        };
        stored.into_iter().filter(|n| files.contains(n)).collect()
    }

    /// Звуки на колонке, которых нет в саундборде.
    pub fn board_returnable(&self) -> Vec<String> {
        let on = self.board_names();
        zstation::audio::list_sounds().into_iter().filter(|n| !on.contains(n)).collect()
    }

    pub fn board_add(&self, name: &str) {
        let mut v = self.board_names();
        if !v.iter().any(|n| n == name) {
            v.push(name.to_string());
            let _ = self.board.save(&v);
        }
    }

    /// Убрать звук №`i` из саундборда. Файл удаляется только если он нужен лишь саундборду.
    /// Возвращает (имя, удалён ли файл).
    pub fn board_remove(&self, i: usize) -> Option<(String, bool)> {
        let mut v = self.board_names();
        if i >= v.len() {
            return None;
        }
        let name = v.remove(i);
        let _ = self.board.save(&v);
        let chosen = self.settings.load().alarm_sound;
        let chosen = chosen.rsplit('/').next().unwrap_or("").trim_end_matches(".wav").to_string();
        let shared = zstation::audio::used_elsewhere(&name) || chosen == name;
        let deleted = !shared && zstation::audio::delete_sound(&name);
        log(&format!("Саундборд: убран звук {name}, файл {}", if deleted { "удалён" } else { "оставлен" }));
        Some((name, deleted))
    }

    /// Кнопки звуков. `true`, если кнопка обработана здесь.
    pub async fn on_sound_callback(self: &Arc<Self>, q: &CallbackQuery, peer: PeerRef, user: i64, mid: Option<i32>, data: &str) -> bool {
        let num = |prefix: &str| data.strip_prefix(prefix).and_then(|n| n.parse::<usize>().ok());
        match data {
            "noop" => ack(q, "").await,
            "menu_audio" => {
                ack(q, "").await;
                self.show(peer, user, mid, Screen::Board(0)).await
            }
            "snd_stop" => {
                self.stop_ring().await;
                ack(q, "⏹️ Остановлено").await
            }
            "snd_rmlist" => {
                ack(q, "").await;
                self.show(peer, user, mid, Screen::BoardRemove(0)).await
            }
            "snd_retlist" => {
                ack(q, "").await;
                self.show(peer, user, mid, Screen::BoardReturn(0)).await
            }
            "snd_add" => {
                ack(q, "").await;
                self.set_pending(user, "board");
                self.show(peer, user, mid, Screen::Prompt(Mode::SoundUpload)).await
            }
            "alm_sound" => {
                ack(q, "").await;
                self.show(peer, user, mid, Screen::Sounds).await
            }
            "alm_def" => {
                self.settings.update(|s| s.alarm_sound.clear());
                ack(q, "✅ Звук по умолчанию").await;
                self.show(peer, user, mid, Screen::Sounds).await
            }
            "alm_path" => {
                ack(q, "").await;
                self.show(peer, user, mid, Screen::Prompt(Mode::SoundPath)).await
            }
            "alm_up" => {
                ack(q, "").await;
                self.set_pending(user, "alarm");
                self.show(peer, user, mid, Screen::Prompt(Mode::SoundUpload)).await
            }
            _ => {
                if let Some(page) = num("snd_page:") {
                    ack(q, "").await;
                    self.show(peer, user, mid, Screen::Board(page)).await
                } else if let Some(page) = num("snd_rmpage:") {
                    ack(q, "").await;
                    self.show(peer, user, mid, Screen::BoardRemove(page)).await
                } else if let Some(page) = num("snd_retpage:") {
                    ack(q, "").await;
                    self.show(peer, user, mid, Screen::BoardReturn(page)).await
                } else if let Some(i) = num("snd_ret:") {
                    match self.board_returnable().get(i).cloned() {
                        Some(name) => {
                            self.board_add(&name);
                            ack(q, "↩️ Звук возвращён в саундборд").await;
                            let left = !self.board_returnable().is_empty();
                            self.show(peer, user, mid, if left { Screen::BoardReturn(0) } else { Screen::Board(0) }).await
                        }
                        None => alert(q, "Список изменился, откройте «Вернуть убранные» заново").await,
                    }
                } else if let Some(i) = num("snd_rm:") {
                    // звук нужен только саундборду и предупреждение ещё не показывалось: сначала спросить
                    match self.board_names().get(i).cloned() {
                        Some(name) if !zstation::audio::used_elsewhere(&name) && !self.settings.load().board_warned => {
                            ack(q, "").await;
                            self.show(peer, user, mid, Screen::BoardRemoveAsk(i)).await
                        }
                        Some(_) => self.finish_remove(q, peer, user, mid, i).await,
                        None => alert(q, "Список изменился, откройте «Убрать звук» заново").await,
                    }
                } else if let Some(i) = num("snd_rmok:") {
                    self.settings.update(|s| s.board_warned = true);
                    self.finish_remove(q, peer, user, mid, i).await
                } else if let Some(i) = num("snd_play:") {
                    match self.board_names().get(i).and_then(|n| zstation::audio::sound_path(n)) {
                        Some(path) if zstation::target::is_file(&path) => {
                            ack(q, "🔊 Играю").await;
                            self.play_sound(path);
                        }
                        _ => alert(q, "Звук не найден: список мог измениться, откройте саундборд заново").await,
                    }
                } else if let Some(page) = num("alm_pick:") {
                    ack(q, "").await;
                    self.show(peer, user, mid, Screen::SoundPick(page)).await
                } else if let Some(i) = num("alm_use:") {
                    match self.sound_by_index(i) {
                        Some(name) => {
                            let path = zstation::audio::sound_path(&name).unwrap_or_default();
                            self.settings.update(|s| s.alarm_sound = name);
                            ack(q, "🔊 Играю и выбираю этот звук").await;
                            self.play_sound(path);
                            self.show(peer, user, mid, Screen::SoundPick(i / menu::SOUND_PAGE)).await
                        }
                        None => alert(q, "Звук не найден: список мог измениться").await,
                    }
                } else {
                    return false;
                }
            }
        }
        true
    }

    async fn finish_remove(self: &Arc<Self>, q: &CallbackQuery, peer: PeerRef, user: i64, mid: Option<i32>, i: usize) {
        match self.board_remove(i) {
            Some((name, deleted)) => {
                ack(q, &if deleted { format!("🗑️ «{name}» убран, файл удалён") } else { format!("➖ «{name}» убран из саундборда, файл остался на колонке") }).await;
                let left = !self.board_names().is_empty();
                self.show(peer, user, mid, if left { Screen::BoardRemove(0) } else { Screen::Board(0) }).await
            }
            None => alert(q, "Список изменился, откройте «Убрать звук» заново").await,
        }
    }

    /// Свой путь к wav-файлу на колонке.
    pub async fn set_sound_path(self: &Arc<Self>, peer: PeerRef, user: i64, text: &str) {
        let path = text.trim();
        match zstation::audio::sound_path(path) {
            Some(p) if path.starts_with('/') && zstation::target::is_file(&p) => {
                self.settings.update(|s| s.alarm_sound = p.clone());
                self.set_mode(user, None);
                self.play_sound(p);
                self.show(peer, user, None, Screen::Sounds).await
            }
            _ => self.show(peer, user, None, Screen::Note("❌ Такого wav-файла нет на колонке (нужен абсолютный путь, например `/bkupgrade/data/opt/sounds/my.wav`). Откройте «Звук» и попробуйте ещё раз.".into())).await,
        }
    }

    /// Звук, присланный файлом. Если такой же уже лежит в папке, берётся имеющийся.
    pub async fn receive_sound(self: &Arc<Self>, m: &Message, peer: PeerRef, user: i64, name: &str, size: usize) {
        let target = self.take_pending(user).unwrap_or_else(|| "board".to_string());
        self.set_mode(user, None);
        let fail = |t: &str| Screen::Note(format!("❌ {t}"));
        if size > MAX_UPLOAD {
            self.show(peer, user, None, fail("Файл больше 15 МБ: на колонке мало места.")).await;
            return;
        }
        let tmp = std::env::temp_dir().join(format!("zbot_up_{user}.bin"));
        if m.download_media(&tmp).await.is_err() {
            self.show(peer, user, None, fail("Не удалось скачать файл из Telegram.")).await;
            return;
        }
        let wav = std::env::temp_dir().join(format!("zbot_up_{user}.wav"));
        let head = std::fs::read(&tmp).map(|b| b.into_iter().take(12).collect::<Vec<u8>>()).unwrap_or_default();
        let ready = if is_wav(&head) {
            std::fs::rename(&tmp, &wav).is_ok()
        } else {
            zstation::audio::convert_to_wav(&tmp, &wav, 44100).await
        };
        let _ = std::fs::remove_file(&tmp);
        if !ready {
            let _ = std::fs::remove_file(&wav);
            self.show(peer, user, None, fail("Нужен wav, а конвертировать другие форматы нечем (нет ffmpeg). Пришлите .wav.")).await;
            return;
        }
        let Some(fp) = zstation::audio::fingerprint(&wav) else {
            self.show(peer, user, None, fail("Не удалось прочитать файл.")).await;
            return;
        };
        let (chosen, note) = match zstation::audio::find_duplicate(fp) {
            Some(existing) => (existing.clone(), format!("Такой звук уже есть: «{existing}», беру его.")),
            None => {
                let free = run_sh(&format!("df -k '{}' | tail -n 1 | tr -s ' ' | cut -d' ' -f4", zstation::audio::sounds_dir()), 10).await.out.trim().parse::<u64>().unwrap_or(0);
                if free < fp.0 / 1024 + KEEP_FREE_KB {
                    let _ = std::fs::remove_file(&wav);
                    self.show(peer, user, None, fail(&format!("На флеше колонки мало места (свободно {} КБ): звук не сохранён.", free))).await;
                    return;
                }
                let name = unique_name(&zstation::audio::list_sounds(), &zstation::audio::safe_sound_name(name));
                let dest = format!("{}/{name}.wav", zstation::audio::sounds_dir());
                let _ = zstation::target::mkdir_p(&zstation::audio::sounds_dir());
                if !zstation::target::push(&wav, &dest) {
                    let _ = std::fs::remove_file(&wav);
                    self.show(peer, user, None, fail("Не удалось сохранить звук в папку sounds.")).await;
                    return;
                }
                (name.clone(), format!("Звук сохранён как «{name}»."))
            }
        };
        let _ = std::fs::remove_file(&wav);
        log(&format!("Звук загружен пользователем {user}: {chosen}"));
        if target != "alarm" {
            self.board_add(&chosen);
        }
        if target == "alarm" {
            self.settings.update(|s| s.alarm_sound = chosen.clone());
            self.show(peer, user, None, Screen::Sounds).await;
        } else {
            self.show(peer, user, None, Screen::Board(0)).await;
        }
        let _ = self.client.send_message(peer, md(&format!("✅ {note}"))).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_detection_and_unique_names() {
        assert!(is_wav(b"RIFF\x24\x00\x00\x00WAVEfmt "));
        assert!(!is_wav(b"ID3\x04\x00\x00\x00\x00\x00\x00\x00\x00") && !is_wav(b"RIFF") && !is_wav(b"RIFF\x00\x00\x00\x00AVI LIST"));
        let taken = vec!["a".to_string(), "a_2".to_string(), "b".to_string()];
        assert_eq!(unique_name(&taken, "c"), "c");
        assert_eq!(unique_name(&taken, "a"), "a_3");
        assert_eq!(unique_name(&[], "a"), "a");
    }
}
