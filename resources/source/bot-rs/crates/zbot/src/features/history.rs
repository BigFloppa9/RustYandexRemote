//! История диалогов: экраны и кнопки; запись ведёт `voice` (читает журнал колонки), здесь только показ и переключатели.
use crate::ctx::{ack, Ctx, Screen};
use grammers_client::session::types::PeerRef;
use grammers_client::update::CallbackQuery;
use std::sync::Arc;
use zstate::history::Event;

impl Ctx {
    /// Кнопки истории. `true`, если кнопка обработана здесь.
    pub async fn on_history_callback(self: &Arc<Self>, q: &CallbackQuery, peer: PeerRef, user: i64, mid: Option<i32>, data: &str) -> bool {
        if data == "menu_history" {
            ack(q, "").await;
            self.show(peer, user, mid, Screen::History).await;
        } else if let Some(date) = data.strip_prefix("hd_") {
            ack(q, "").await;
            self.show(peer, user, mid, Screen::HistoryDay(date.to_string())).await;
        } else if data == "hist_notify" {
            let on = {
                let mut n = self.notify.lock().unwrap_or_else(|e| e.into_inner());
                if n.is_some() {
                    *n = None;
                } else {
                    *n = Some(peer);
                }
                n.is_some()
            };
            ack(q, if on { "🔔 Уведомления включены до перезапуска бота" } else { "🔕 Уведомления выключены" }).await;
            self.show(peer, user, mid, Screen::History).await;
        } else if data == "hist_rec" {
            let s = self.settings.update(|s| s.history_off = !s.history_off);
            ack(q, if s.history_off { "⏹️ Запись истории выключена" } else { "⏺️ Запись истории включена" }).await;
            self.show(peer, user, mid, Screen::History).await;
        } else {
            return false;
        }
        true
    }

    /// Новый диалог: сообщение в чат тому, кто включил уведомления.
    pub async fn notify_dialog(&self, e: &Event) {
        let Some(peer) = *self.notify.lock().unwrap_or_else(|e| e.into_inner()) else { return };
        let icon = if e.kind == "music" { "🎵" } else { "🟣" };
        let text = format!("💬 **Новый разговор с Алисой** `[{}]`\n\n🗣️ **Вы:** «{}»\n{icon} **Алиса:** «{}»", e.time, e.user, e.alice);
        if let Err(err) = self.client.send_message(peer, crate::fmt::md(&text)).await {
            crate::log::log(&format!("уведомление о диалоге: {err}"));
        }
    }
}
