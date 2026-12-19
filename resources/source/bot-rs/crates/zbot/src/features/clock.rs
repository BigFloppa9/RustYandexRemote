//! Таймер и будильник: ожидание, повторы, восстановление после перезапуска.
use crate::ctx::{Ctx, Timer};
use crate::log::log;
use grammers_client::session::types::PeerRef;
use std::sync::Arc;
use std::time::Duration;
use zstation::clock::unix_now;
use zstation::shell::run_sh;

impl Ctx {
    pub(crate) fn start_timer(self: &Arc<Self>, peer: PeerRef, secs: u64) {
        self.stop_timer_task();
        let ctx = self.clone();
        let handle = tokio::spawn(async move {
            let display = ctx.caps.display;
            let mut left = secs;
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            while left > 0 {
                tick.tick().await;
                if display {
                    let _ = run_sh(&zstation::display::screen_text_cmd(&zstation::clock::mmss(left)), 5).await;
                }
                left -= 1;
            }
            if display {
                let _ = run_sh(&zstation::display::screen_text_cmd("0000"), 5).await;
            }
            ctx.start_ring(Some(peer), "⏰ **ВРЕМЯ ВЫШЛО! Таймер завершен!**".to_string());
        });
        *self.timer.lock().unwrap_or_else(|e| e.into_inner()) = Some(Timer::new(handle, secs));
    }

    pub(crate) fn stop_timer_task(&self) -> bool {
        let t = self.timer.lock().unwrap_or_else(|e| e.into_inner()).take();
        match t {
            Some(t) => t.cancel(),
            None => false,
        }
    }

    pub(crate) async fn stop_timer(&self) -> bool {
        let was = self.stop_timer_task();
        if was {
            let _ = run_sh(&format!("{}; {}", zstation::display::led("clear"), zstation::display::rgb("restore")), 10).await;
        }
        was
    }

    /// Будильник на момент Unix. Сам момент хранится на диске: переживает перезапуск бота.
    pub fn set_alarm(self: &Arc<Self>, peer: Option<PeerRef>, at: u64) {
        self.cancel_alarm();
        self.settings.update(|s| s.alarm_at = Some(at));
        let ctx = self.clone();
        let handle = tokio::spawn(async move {
            loop {
                let now = unix_now();
                if now >= at {
                    break;
                }
                // короткие шаги: подстраивается под перевод часов колонки
                tokio::time::sleep(Duration::from_secs((at - now).min(10))).await;
            }
            ctx.settings.update(|s| s.alarm_at = None);
            let clock = zstation::clock::fmt_clock(at, ctx.tz_min());
            ctx.start_ring(peer, format!("⏰ **Будильник! {clock}**"));
        });
        *self.alarm.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    }

    pub fn cancel_alarm(&self) -> bool {
        let h = self.alarm.lock().unwrap_or_else(|e| e.into_inner()).take();
        let had = h.as_ref().is_some_and(|h| !h.is_finished());
        if let Some(h) = h {
            h.abort();
        }
        self.settings.update(|s| s.alarm_at = None);
        had
    }

    /// После запуска бота: будильник, поставленный до перезапуска, продолжает ждать (без сообщения в чат: адрес чата не хранится).
    pub fn restore_alarm(self: &Arc<Self>) {
        let Some(at) = self.settings.load().alarm_at else { return };
        let now = unix_now();
        if at + 600 < now {
            self.settings.update(|s| s.alarm_at = None); // опоздали больше чем на 10 минут
        } else {
            log(&format!("Будильник восстановлен после перезапуска: {}", zstation::clock::fmt_clock(at, self.tz_min())));
            self.set_alarm(None, at);
        }
    }
}
