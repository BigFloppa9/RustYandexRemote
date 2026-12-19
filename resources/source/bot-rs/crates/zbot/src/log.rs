//! Журнал в stderr (run_bot.sh перенаправляет его в /tmp/zbot.log, то есть в ОЗУ).
use std::time::{SystemTime, UNIX_EPOCH};

/// (год, месяц, день) по числу дней от 1970-01-01 (алгоритм Говарда Хиннанта).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn stamp(epoch_secs: u64) -> String {
    let (y, m, d) = civil_from_days((epoch_secs / 86_400) as i64);
    let s = epoch_secs % 86_400;
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", s / 3600, s % 3600 / 60, s % 60)
}

pub fn log(msg: &str) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    eprintln!("{} {}", stamp(now), msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(stamp(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(stamp(1_000_000_000), "2001-09-09 01:46:40 UTC");
        assert_eq!(stamp(1_796_000_000), "2026-11-30 00:53:20 UTC");
        assert_eq!(stamp(951_782_400), "2000-02-29 00:00:00 UTC");
    }
}
