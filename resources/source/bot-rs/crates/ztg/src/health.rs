//! Состояние путей в Telegram: что работает, что нет, когда повторять. Общее для моста, фоновой проверки и /status.
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct UpState {
    pub ok: Option<bool>,
    pub last_ok: Option<Instant>,
    pub last_ms: u64,
    pub last_err: String,
    pub fails: u32,
    pub skip_until: Option<Instant>,
    pub successes: u64,
    /// Пояснение к последнему удачному соединению (например, разбивка по этапам).
    pub note: String,
}

#[derive(Default)]
pub struct Health {
    map: Mutex<HashMap<&'static str, UpState>>,
    cf_dom: Mutex<HashMap<i16, String>>,
    cf_tls_pref: Mutex<bool>,
    /// Охлаждение CF-доменов по (DC, домен): число неудач подряд и до какого момента пропускать.
    cf_cool: Mutex<HashMap<(i16, String), (u32, Instant)>>,
}

pub const NAMES: [&str; 5] = ["proxy", "cf", "worker", "ws", "tcp"];

pub fn label(name: &str) -> &'static str {
    match name {
        "proxy" => "прокси из config.ini",
        "cf" => "Cloudflare-домены",
        "worker" => "Cloudflare Worker",
        "ws" => "WebSocket к web.telegram.org",
        "tcp" => "прямое TCP",
        _ => "?",
    }
}

/// Пауза перед повтором после n подряд неудач: 5, 10, 20 ... до 300 секунд.
pub fn backoff(fails: u32) -> Duration {
    Duration::from_secs((5u64 << fails.saturating_sub(1).min(6)).min(300))
}

impl Health {
    pub fn new() -> Health {
        Health { cf_tls_pref: Mutex::new(true), ..Default::default() }
    }

    /// Возвращает true, если путь только что вернулся из неработающего.
    pub fn ok(&self, name: &'static str, ms: u64) -> bool {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let st = m.entry(name).or_default();
        let back = st.ok == Some(false);
        st.ok = Some(true);
        st.last_ok = Some(Instant::now());
        st.last_ms = ms;
        st.fails = 0;
        st.skip_until = None;
        st.successes += 1;
        st.last_err.clear();
        back
    }

    /// Возвращает true, если путь только что перестал работать.
    pub fn fail(&self, name: &'static str, err: &str) -> bool {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let st = m.entry(name).or_default();
        let was_ok = st.ok != Some(false);
        st.ok = Some(false);
        st.fails += 1;
        st.last_err = err.chars().take(160).collect();
        st.skip_until = Some(Instant::now() + backoff(st.fails));
        was_ok
    }

    pub fn set_note(&self, name: &'static str, note: String) {
        self.map.lock().unwrap_or_else(|e| e.into_inner()).entry(name).or_default().note = note;
    }

    pub fn skipped(&self, name: &'static str) -> bool {
        let m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        m.get(name).and_then(|s| s.skip_until).is_some_and(|t| Instant::now() < t)
    }

    pub fn get(&self, name: &'static str) -> UpState {
        self.map.lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned().unwrap_or_default()
    }

    pub fn cf_domain(&self, dc: i16) -> Option<String> {
        self.cf_dom.lock().unwrap_or_else(|e| e.into_inner()).get(&dc).cloned()
    }

    pub fn set_cf_domain(&self, dc: i16, d: &str) {
        self.cf_dom.lock().unwrap_or_else(|e| e.into_inner()).insert(dc, d.to_string());
    }

    /// Домен сейчас в паузе после неудач (по этому DC).
    pub fn cf_cooling(&self, dc: i16, base: &str) -> bool {
        let m = self.cf_cool.lock().unwrap_or_else(|e| e.into_inner());
        m.get(&(dc, base.to_string())).is_some_and(|(_, until)| Instant::now() < *until)
    }

    pub fn cf_domain_fail(&self, dc: i16, base: &str) {
        let mut m = self.cf_cool.lock().unwrap_or_else(|e| e.into_inner());
        let e = m.entry((dc, base.to_string())).or_insert((0, Instant::now()));
        e.0 += 1;
        e.1 = Instant::now() + backoff(e.0);
    }

    pub fn cf_domain_ok(&self, dc: i16, base: &str) {
        self.cf_cool.lock().unwrap_or_else(|e| e.into_inner()).remove(&(dc, base.to_string()));
    }

    /// Сбросить все паузы: после сбоя связи каждый путь снова доступен для попытки.
    pub fn reset_backoff(&self) {
        for st in self.map.lock().unwrap_or_else(|e| e.into_inner()).values_mut() {
            st.skip_until = None;
        }
        self.cf_cool.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn cf_tls_first(&self) -> bool {
        *self.cf_tls_pref.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_cf_tls_first(&self, v: bool) {
        *self.cf_tls_pref.lock().unwrap_or_else(|e| e.into_inner()) = v;
    }

    /// Текст для /status: по строке на путь.
    pub fn summary(&self) -> String {
        let mut out = Vec::new();
        for n in NAMES {
            let st = self.get(n);
            let line = match st.ok {
                None => continue,
                Some(true) if st.note.is_empty() => format!("• {}: работает ({} мс, успешных соединений {})", label(n), st.last_ms, st.successes),
                Some(true) => format!("• {}: работает ({} мс, успешных соединений {}; {})", label(n), st.last_ms, st.successes, st.note),
                Some(false) => format!("• {}: НЕ работает ({}), попыток подряд {}", label(n), st.last_err, st.fails),
            };
            out.push(line);
        }
        if out.is_empty() {
            "• пока нет данных".into()
        } else {
            out.join("\n")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(backoff(1), Duration::from_secs(5));
        assert_eq!(backoff(2), Duration::from_secs(10));
        assert_eq!(backoff(3), Duration::from_secs(20));
        assert_eq!(backoff(7), Duration::from_secs(300));
        assert_eq!(backoff(50), Duration::from_secs(300));
    }

    #[test]
    fn transitions_and_skip() {
        let h = Health::new();
        assert!(!h.skipped("ws"));
        assert!(h.fail("ws", "tls: timeout"), "первый провал = переход");
        assert!(!h.fail("ws", "tls: timeout"), "повторный не переход");
        assert!(h.skipped("ws"));
        assert!(h.ok("ws", 120), "возврат = переход");
        assert!(!h.skipped("ws"));
        assert!(!h.ok("ws", 100));
        assert_eq!(h.get("ws").successes, 2);
        assert!(h.summary().contains("WebSocket к web.telegram.org: работает (100 мс"));
    }

    #[test]
    fn cf_domains_cool_down_per_dc_and_reset() {
        let h = Health::new();
        assert!(!h.cf_cooling(2, "a.co.uk"));
        h.cf_domain_fail(2, "a.co.uk");
        assert!(h.cf_cooling(2, "a.co.uk"));
        assert!(!h.cf_cooling(4, "a.co.uk"), "другой DC не наказывается");
        h.cf_domain_ok(2, "a.co.uk");
        assert!(!h.cf_cooling(2, "a.co.uk"));
        h.cf_domain_fail(2, "b.co.uk");
        h.fail("ws", "x");
        assert!(h.skipped("ws"));
        h.reset_backoff();
        assert!(!h.skipped("ws") && !h.cf_cooling(2, "b.co.uk"));
        assert_eq!(h.get("ws").ok, Some(false), "состояние остаётся, снимается только пауза");
    }

    #[test]
    fn cf_memory() {
        let h = Health::new();
        assert!(h.cf_tls_first());
        h.set_cf_tls_first(false);
        assert!(!h.cf_tls_first());
        h.set_cf_domain(2, "pclead.co.uk");
        assert_eq!(h.cf_domain(2).as_deref(), Some("pclead.co.uk"));
        assert_eq!(h.cf_domain(3), None);
    }
}
