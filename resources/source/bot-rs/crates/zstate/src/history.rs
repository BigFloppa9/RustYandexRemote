//! История диалогов с Алисой: `dialog_history.json` в формате Python-версии
//! (`{"дд.мм.гг": [{"time": "ЧЧ:ММ:СС", "user": "...", "alice": "...", "type": "voice"}]}`)
//! и разбор строк журнала колонки (`maind.log`) в события диалога.
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const KEEP_DAYS: usize = 31;
const KEEP_PER_DAY: usize = 300;
const MAX_TEXT: usize = 600;
const STALE: Duration = Duration::from_secs(15);
const MUSIC_WINDOW: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub time: String,
    pub user: String,
    pub alice: String,
    /// `voice`, `music` или `intercom` (как в Python-версии).
    pub kind: String,
}

/// Событие диалога: когда (по часам журнала) и что.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub date: String,
    pub time: String,
    pub user: String,
    pub alice: String,
    pub kind: &'static str,
}

#[derive(Clone)]
pub struct HistoryFile {
    path: PathBuf,
}

impl HistoryFile {
    pub fn new(path: PathBuf) -> HistoryFile {
        HistoryFile { path }
    }

    pub fn load(&self) -> BTreeMap<String, Vec<Entry>> {
        let Ok(b) = fs::read(&self.path) else { return BTreeMap::new() };
        let Ok(Value::Object(o)) = serde_json::from_slice::<Value>(&b) else { return BTreeMap::new() };
        o.into_iter()
            .map(|(d, v)| {
                let list = v
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|e| {
                                let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                                Entry { time: s("time"), user: s("user"), alice: s("alice"), kind: if s("type").is_empty() { "voice".into() } else { s("type") } }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                (d, list)
            })
            .collect()
    }

    fn save(&self, h: &BTreeMap<String, Vec<Entry>>) -> io::Result<()> {
        let v: serde_json::Map<String, Value> = h
            .iter()
            .map(|(d, l)| (d.clone(), Value::Array(l.iter().map(|e| serde_json::json!({"time": e.time, "user": e.user, "alice": e.alice, "type": e.kind})).collect())))
            .collect();
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(&Value::Object(v)).map_err(io::Error::other)?)?;
        fs::rename(&tmp, &self.path)
    }

    /// Добавить запись. Повтор среди последних пяти за тот же день пропускается. Старые дни и лишние записи отбрасываются.
    pub fn add(&self, e: &Event) {
        let mut h = self.load();
        let day = h.entry(e.date.clone()).or_default();
        if day.iter().rev().take(5).any(|x| x.user == e.user && x.alice == e.alice) {
            return;
        }
        let cut = |s: &str| s.chars().take(MAX_TEXT).collect::<String>();
        day.push(Entry { time: e.time.clone(), user: cut(&e.user), alice: cut(&e.alice), kind: e.kind.to_string() });
        if day.len() > KEEP_PER_DAY {
            let extra = day.len() - KEEP_PER_DAY;
            day.drain(..extra);
        }
        let mut keys: Vec<String> = h.keys().cloned().collect();
        keys.sort_by_key(|d| date_key(d));
        while keys.len() > KEEP_DAYS {
            h.remove(&keys.remove(0));
        }
        let _ = self.save(&h);
    }

    /// Даты от новых к старым.
    pub fn dates(&self) -> Vec<(String, usize)> {
        let h = self.load();
        let mut v: Vec<(String, usize)> = h.iter().map(|(d, l)| (d.clone(), l.len())).collect();
        v.sort_by_key(|(d, _)| std::cmp::Reverse(date_key(d)));
        v
    }

    pub fn day(&self, date: &str) -> Vec<Entry> {
        self.load().remove(date).unwrap_or_default()
    }
}

/// Ключ сортировки для «дд.мм.гг».
fn date_key(d: &str) -> (u32, u32, u32) {
    let p: Vec<u32> = d.split('.').filter_map(|x| x.parse().ok()).collect();
    match p.as_slice() {
        [dd, mm, yy] => (2000 + yy, *mm, *dd),
        _ => (0, 0, 0),
    }
}

// ---------- даты без внешних библиотек ----------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Время из строки журнала `[2026-10-27 05:16:34.788]` (часы колонки, UTC) в «дд.мм.гг» и «ЧЧ:ММ:СС» с поясом владельца.
pub fn stamp_from_line(line: &str, tz_min: i32) -> Option<(String, String)> {
    // в строке бывает несколько скобок: `[2040:2073] [2026-10-27 05:16:34.788]`, берётся та, что похожа на дату со временем
    let (y, mo, d, h, mi, se) = line.match_indices('[').find_map(|(i, _)| {
        let s = line.get(i + 1..i + 20)?;
        let b = s.as_bytes();
        if b[4] != b'-' || b[7] != b'-' || b[10] != b' ' || b[13] != b':' || b[16] != b':' {
            return None;
        }
        let n = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
        Some((n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?))
    })?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let unix = days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se + tz_min as i64 * 60;
    let (yy, mm, dd) = civil_from_days(unix.div_euclid(86400));
    let sod = unix.rem_euclid(86400);
    Some((format!("{dd:02}.{mm:02}.{:02}", yy.rem_euclid(100)), format!("{:02}:{:02}:{:02}", sod / 3600, sod % 3600 / 60, sod % 60)))
}

/// То же для момента Unix (когда в строке журнала нет времени).
pub fn stamp_from_unix(unix: u64, tz_min: i32) -> (String, String) {
    let t = unix as i64 + tz_min as i64 * 60;
    let (yy, mm, dd) = civil_from_days(t.div_euclid(86400));
    let sod = t.rem_euclid(86400);
    (format!("{dd:02}.{mm:02}.{:02}", yy.rem_euclid(100)), format!("{:02}:{:02}:{:02}", sod / 3600, sod % 3600 / 60, sod % 60))
}

// ---------- разбор журнала ----------

/// Состояние разбора: что спросили и ждём ли ответ. Логика Python-версии (`_dialog_log_watcher`).
#[derive(Default)]
pub struct Tracker {
    pending: Option<(String, String, String, Instant)>,
}

impl Tracker {
    /// Одна строка журнала. `fallback` вызывается, когда в строке нет времени. Возвращает готовое событие, если оно завершилось.
    pub fn feed(&mut self, line: &str, now: Instant, tz_min: i32, fallback: impl Fn() -> (String, String)) -> Option<Event> {
        if let Some((_, _, _, at)) = &self.pending {
            if now.saturating_duration_since(*at) > STALE {
                self.pending = None;
            }
        }
        let stamp = || stamp_from_line(line, tz_min).unwrap_or_else(&fallback);
        if let Some(rest) = line.split("recognizedPhrase='").nth(1) {
            let phrase = rest.split('\'').next().unwrap_or("").trim();
            if !phrase.is_empty() && phrase != "null" {
                let (d, t) = stamp();
                self.pending = Some((phrase.to_string(), d, t, now));
            }
            return None;
        }
        if let Some(rest) = line.split("Got AliceDeferred Response message:").nth(1) {
            let rest = rest.trim_start().strip_prefix("Text=")?;
            let (text, last) = rest.rsplit_once(", IsLast=").or_else(|| rest.rsplit_once(",IsLast="))?;
            if last.trim() != "1" || text.trim().is_empty() {
                return None;
            }
            let (d0, t0) = stamp();
            let (user, d, t) = match self.pending.take() {
                Some((u, d, t, _)) => (u, d, t),
                None => ("— (Голосовой запрос к Алисе)".to_string(), d0, t0),
            };
            return Some(Event { date: d, time: t, user, alice: text.trim().to_string(), kind: "voice" });
        }
        if line.contains("track_start") || line.contains("Music session changed to player_start") {
            if let Some((u, d, t, at)) = self.pending.take() {
                if now.saturating_duration_since(at) < MUSIC_WINDOW {
                    return Some(Event { date: d, time: t, user: u, alice: "Включаю Яндекс Музыку 🎵".to_string(), kind: "music" });
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fb() -> (String, String) {
        ("01.01.26".into(), "00:00:00".into())
    }

    #[test]
    fn civil_roundtrip_and_stamp_with_timezone() {
        for (y, m, d) in [(1970, 1, 1), (2000, 2, 29), (2026, 12, 31), (2024, 3, 1), (1999, 12, 31)] {
            assert_eq!(civil_from_days(days_from_civil(y, m, d)), (y, m, d));
        }
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        let l = "[2040:2073] [2026-10-27 05:16:34.788] onRecognized recognizedPhrase='x'";
        assert_eq!(stamp_from_line(l, 0), Some(("27.10.26".into(), "05:16:34".into())));
        assert_eq!(stamp_from_line(l, 240), Some(("27.10.26".into(), "09:16:34".into())));
        let late = "[1] [2026-12-31 22:30:00.000] x";
        assert_eq!(stamp_from_line(late, 240), Some(("01.01.27".into(), "02:30:00".into())), "через полночь и новый год");
        assert_eq!(stamp_from_line(late, -23 * 60), Some(("30.12.26".into(), "23:30:00".into())), "большой отрицательный пояс");
        assert_eq!(stamp_from_line("без времени", 0), None);
        assert_eq!(stamp_from_unix(0, 0), ("01.01.70".to_string(), "00:00:00".to_string()));
        assert_eq!(stamp_from_unix(1_800_000_000, 240).1.len(), 8);
        assert_eq!(stamp_from_line("[2026-13-45 99:99:99] x", 0), None);
    }

    #[test]
    fn question_then_answer_makes_one_event() {
        let mut t = Tracker::default();
        let now = Instant::now();
        assert_eq!(t.feed("[1] [2026-10-27 05:16:34.788] recognizedPhrase='сколько времени'", now, 0, fb), None);
        let e = t.feed("[1] [2026-10-27 05:16:36.000] Got AliceDeferred Response message: Text=Сейчас пять часов, IsLast=1", now, 0, fb).unwrap();
        assert_eq!((e.user.as_str(), e.alice.as_str(), e.kind, e.time.as_str()), ("сколько времени", "Сейчас пять часов", "voice", "05:16:34"));
        let e2 = t.feed("Got AliceDeferred Response message: Text=Привет, как дела, IsLast=1", now, 0, fb).unwrap();
        assert_eq!(e2.user, "— (Голосовой запрос к Алисе)", "ответ без вопроса");
        assert_eq!(e2.alice, "Привет, как дела", "запятая внутри текста не режет ответ");
    }

    #[test]
    fn partial_answers_and_noise_are_ignored() {
        let mut t = Tracker::default();
        let now = Instant::now();
        assert_eq!(t.feed("Got AliceDeferred Response message: Text=Сейчас, IsLast=0", now, 0, fb), None);
        assert_eq!(t.feed("Got AliceDeferred Response message: Text=, IsLast=1", now, 0, fb), None);
        assert_eq!(t.feed("recognizedPhrase='null'", now, 0, fb), None);
        assert_eq!(t.feed("просто строка", now, 0, fb), None);
    }

    #[test]
    fn music_start_after_request_and_stale_questions() {
        let mut t = Tracker::default();
        let t0 = Instant::now();
        t.feed("recognizedPhrase='включи музыку'", t0, 0, fb);
        let e = t.feed("Music session changed to player_start", t0 + Duration::from_secs(3), 0, fb).unwrap();
        assert_eq!((e.kind, e.alice.as_str()), ("music", "Включаю Яндекс Музыку 🎵"));
        t.feed("recognizedPhrase='включи музыку'", t0, 0, fb);
        assert_eq!(t.feed("track_start", t0 + Duration::from_secs(7), 0, fb), None, "слишком поздно");
        t.feed("recognizedPhrase='старое'", t0, 0, fb);
        let e = t.feed("Got AliceDeferred Response message: Text=ответ, IsLast=1", t0 + Duration::from_secs(20), 0, fb).unwrap();
        assert_eq!(e.user, "— (Голосовой запрос к Алисе)", "вопрос старше 15 секунд забыт");
    }

    fn store(tag: &str) -> HistoryFile {
        let d = std::env::temp_dir().join(format!("zhist-{tag}-{}", std::process::id()));
        let _ = fs::create_dir_all(&d);
        let _ = fs::remove_file(d.join("dialog_history.json"));
        HistoryFile::new(d.join("dialog_history.json"))
    }

    fn ev(date: &str, n: usize) -> Event {
        Event { date: date.into(), time: "10:00:00".into(), user: format!("q{n}"), alice: format!("a{n}"), kind: "voice" }
    }

    #[test]
    fn store_dedupes_sorts_and_prunes() {
        let h = store("a");
        h.add(&ev("27.10.26", 1));
        h.add(&ev("27.10.26", 1));
        h.add(&ev("28.10.26", 2));
        h.add(&ev("01.01.27", 3));
        assert_eq!(h.dates(), vec![("01.01.27".to_string(), 1), ("28.10.26".to_string(), 1), ("27.10.26".to_string(), 1)], "новые даты первыми, повтор не записан");
        assert_eq!(h.day("27.10.26")[0].user, "q1");
        assert!(h.day("нет").is_empty());
        let big = store("b");
        for n in 0..(KEEP_PER_DAY + 20) {
            big.add(&ev("05.05.26", n));
        }
        assert_eq!(big.day("05.05.26").len(), KEEP_PER_DAY);
        let many = store("c");
        for d in 1..=(KEEP_DAYS + 5) {
            many.add(&ev(&format!("{:02}.12.26", d.min(31)), d));
            many.add(&ev(&format!("{:02}.11.26", d.min(30)), d + 1000));
        }
        assert!(many.dates().len() <= KEEP_DAYS);
    }

    #[test]
    fn python_file_is_read() {
        let h = store("py");
        fs::write(&h.path, r#"{"27.10.26":[{"time":"05:16:34","user":"привет","alice":"здравствуйте","type":"voice"}]}"#).unwrap();
        let d = h.day("27.10.26");
        assert_eq!((d[0].user.as_str(), d[0].kind.as_str()), ("привет", "voice"));
        fs::write(&h.path, "{не json").unwrap();
        assert!(h.dates().is_empty());
    }
}
