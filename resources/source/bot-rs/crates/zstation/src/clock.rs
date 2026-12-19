//! Время: разбор таймера и будильника, часовой пояс, подписи.

/// Верхняя граница таймера: защита от `/alarm 99999999m`.
pub(crate) const MAX_TIMER_SECS: u64 = 6 * 3600;

/// Разбор аргумента `/alarm`: `10m`, `30s` или число минут. Возвращает секунды.
pub fn parse_timer_arg(arg: &str) -> Option<u64> {
    let a = arg.trim().to_lowercase();
    let (num, mult) = if let Some(n) = a.strip_suffix('m') {
        (n, 60)
    } else if let Some(n) = a.strip_suffix('s') {
        (n, 1)
    } else {
        (a.as_str(), 60)
    };
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let secs = num.parse::<u64>().ok()?.checked_mul(mult)?;
    (secs > 0 && secs <= MAX_TIMER_SECS).then_some(secs)
}

/// «ММСС» для часов.
pub fn mmss(secs: u64) -> String {
    format!("{:02}{:02}", (secs / 60).min(99), secs % 60)
}

/// Время суток для будильника: «7:30», «07:30», «0730», «7.30», «7 30». Возвращает (час, минута).
pub fn parse_clock(s: &str) -> Option<(u32, u32)> {
    let t = s.trim();
    let digits: String = t.chars().filter(|c| c.is_ascii_digit()).collect();
    let seps = t.chars().filter(|c| !c.is_ascii_digit()).collect::<String>();
    if t.is_empty() || !seps.chars().all(|c| matches!(c, ':' | '.' | ' ' | '-')) || seps.chars().count() > 1 {
        return None;
    }
    let (h, m) = if seps.is_empty() {
        match digits.len() {
            3 => (&digits[..1], &digits[1..]),
            4 => (&digits[..2], &digits[2..]),
            _ => return None,
        }
    } else {
        let (a, b) = t.split_once(seps.chars().next()?)?;
        if a.is_empty() || a.len() > 2 || b.len() != 2 {
            return None;
        }
        (a, b)
    };
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

/// Секунд до ближайшего `h:m` (местное время), если сейчас `now_sod` секунд от полуночи. Всегда 1..=86400:
/// то же самое время «сейчас» означает завтра.
pub fn secs_until(h: u32, m: u32, now_sod: u64) -> u64 {
    let target = (h as u64) * 3600 + (m as u64) * 60;
    let now = now_sod % 86400;
    if target > now {
        target - now
    } else {
        86400 - now + target
    }
}

/// Секунды от местной полуночи для момента Unix и сдвига пояса в минутах.
pub fn local_sod(unix: u64, tz_min: i32) -> u64 {
    ((unix as i64 + tz_min as i64 * 60).rem_euclid(86400)) as u64
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// «GMT+4», «GMT-3», «GMT+5:30».
pub fn fmt_tz(min: i32) -> String {
    let sign = if min < 0 { '-' } else { '+' };
    let a = min.abs();
    if a % 60 == 0 {
        format!("GMT{sign}{}", a / 60)
    } else {
        format!("GMT{sign}{}:{:02}", a / 60, a % 60)
    }
}

/// «ЧЧ:ММ» местного времени для момента Unix.
pub fn fmt_clock(unix: u64, tz_min: i32) -> String {
    let s = local_sod(unix, tz_min);
    format!("{:02}:{:02}", s / 3600, s % 3600 / 60)
}

/// «через 2 ч 05 мин» для интервала.
pub fn fmt_in(secs: u64) -> String {
    let (h, m) = (secs / 3600, secs % 3600 / 60);
    match (h, m) {
        (0, 0) => format!("через {secs} с"),
        (0, m) => format!("через {m} мин"),
        (h, m) => format!("через {h} ч {m:02} мин"),
    }
}

