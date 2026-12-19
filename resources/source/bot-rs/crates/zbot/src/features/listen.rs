//! Прослушка: десять секунд записи с микрофонов колонки, сведение в один канал и отправка файлом.
use crate::ctx::{ack, Ctx, Screen};
use crate::log::log;
use crate::fmt::md;
use grammers_client::session::types::PeerRef;
use grammers_client::update::CallbackQuery;
use std::sync::Arc;

const LISTEN_SECS: u32 = 10;

impl Ctx {
    /// `true`, если кнопка обработана здесь.
    pub async fn on_listen_callback(self: &Arc<Self>, q: &CallbackQuery, peer: PeerRef, user: i64, mid: Option<i32>, data: &str) -> bool {
        if data != "action_listen" {
            return false;
        }
        ack(q, "👂 Включаю запись с микрофонов...").await;
        self.show(peer, user, mid, Screen::Note(format!("👂 **Слушаю комнату через микрофоны Станции ({LISTEN_SECS} сек)...**"))).await;
        let cmd = zstation::record::record_cmd(zstation::system::opt_dir(), LISTEN_SECS);
        let _ = zstation::shell::run_sh(&cmd, u64::from(LISTEN_SECS) + 10).await;
        let raw = zstation::target::read(zstation::record::RECORD_FILE);
        let _ = zstation::target::remove(zstation::record::RECORD_FILE); // запись не остаётся на колонке
        let Some(mono) = raw.as_deref().and_then(zstation::record::mono_from_wav) else {
            self.show(peer, user, mid, Screen::Note("⚠️ Не удалось получить запись с микрофонов.".into())).await;
            return true;
        };
        let out = std::env::temp_dir().join("listen_room.wav");
        let sent = match std::fs::write(&out, &mono) {
            Ok(()) => match self.client.upload_file(&out).await {
                Ok(up) => self.client.send_message(peer, md(&format!("👂 **Запись из комнаты ({LISTEN_SECS} секунд):**")).file(up)).await.map(|_| ()).map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            },
            Err(e) => Err(e.to_string()),
        };
        let _ = std::fs::remove_file(&out);
        log(&format!("Прослушка по запросу пользователя {user}: {}", if sent.is_ok() { "отправлена" } else { "ошибка" }));
        match sent {
            Ok(()) => self.show(peer, user, mid, Screen::Main).await,
            Err(e) => self.show(peer, user, mid, Screen::Note(format!("⚠️ Запись сделана, но отправить её не удалось: {e}"))).await,
        }
        true
    }
}
