//! Настройки, которые меняются из бота: `settings.json` (часовой пояс, звук будильника, голосовые команды,
//! поставленный будильник) и `workers.json` (список Cloudflare Worker). Читаются мягко: битый или пустой файл = значения по умолчанию.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// Сдвиг местного времени от UTC в минутах (часы колонки идут по UTC). None = не задан.
    pub tz_min: Option<i32>,
    /// Звук таймера и будильника: имя из `sounds/` без `.wav` или абсолютный путь к wav. Пусто = по умолчанию.
    pub alarm_sound: String,
    /// «Мои функции»: голосовые команды. По умолчанию выключены.
    pub voice_enabled: bool,
    /// Скрипт Reboot уже добавлялся в «Мои функции» (чтобы удалённый не возвращался).
    pub reboot_seeded: bool,
    /// Запись истории диалогов выключена (по умолчанию запись идёт, как в Python-версии).
    pub history_off: bool,
    /// Пользователи, чей первый `/start` оставлен в чате как кнопка (остальные `/start` убираются).
    pub kept_start: Vec<i64>,
    /// Поставленный будильник: момент срабатывания, секунды Unix (переживает перезапуск бота).
    pub alarm_at: Option<u64>,
    /// Предупреждение «удалится и файл звука» уже показано (только один раз).
    pub board_warned: bool,
    /// Звуковая тема событий: `yandex`, `windows`, `cyberpunk`, `portal`, `retro`. Пусто = `yandex`.
    pub theme: String,
    /// Звук темы при обращении к Алисе (по умолчанию выключен: он звучит поверх собственного сигнала колонки).
    pub theme_ask: bool,
    /// Звук темы при ответе Алисы включён (по умолчанию выключен).
    pub theme_reply: bool,
    /// Авто-бан: на любое обращение к Алисе колонка выдаёт «фейковый бан».
    pub fake_ban_auto: bool,
    /// Громкость кнопками меню ставится штатно, как нажатием кнопок колонки (звук и индикация прошивки). По умолчанию тихо через amixer.
    pub volume_native: bool,
}

#[derive(Clone)]
pub struct SettingsFile {
    path: PathBuf,
}

impl SettingsFile {
    pub fn new(path: PathBuf) -> SettingsFile {
        SettingsFile { path }
    }

    pub fn load(&self) -> Settings {
        let mut s = Settings::default();
        let Ok(b) = fs::read(&self.path) else { return s };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else { return s };
        s.tz_min = v.get("tz_min").and_then(|x| x.as_i64()).filter(|m| (-720..=840).contains(m)).map(|m| m as i32);
        if let Some(x) = v.get("alarm_sound").and_then(|x| x.as_str()) {
            s.alarm_sound = x.to_string();
        }
        s.voice_enabled = v.get("voice_enabled").and_then(|x| x.as_bool()).unwrap_or(false);
        s.reboot_seeded = v.get("reboot_seeded").and_then(|x| x.as_bool()).unwrap_or(false);
        s.history_off = v.get("history_off").and_then(|x| x.as_bool()).unwrap_or(false);
        s.kept_start = v.get("kept_start").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
        s.alarm_at = v.get("alarm_at").and_then(|x| x.as_u64());
        s.board_warned = v.get("board_warned").and_then(|x| x.as_bool()).unwrap_or(false);
        s.theme = v.get("theme").and_then(|x| x.as_str()).unwrap_or("").to_string();
        s.theme_ask = v.get("theme_ask").and_then(|x| x.as_bool()).unwrap_or(false);
        s.theme_reply = v.get("theme_reply").and_then(|x| x.as_bool()).unwrap_or(false);
        s.fake_ban_auto = v.get("fake_ban_auto").and_then(|x| x.as_bool()).unwrap_or(false);
        s.volume_native = v.get("volume_native").and_then(|x| x.as_bool()).unwrap_or(false);
        s
    }

    pub(crate) fn save(&self, s: &Settings) -> io::Result<()> {
        let v = serde_json::json!({
            "tz_min": s.tz_min,
            "alarm_sound": s.alarm_sound,
            "voice_enabled": s.voice_enabled,
            "reboot_seeded": s.reboot_seeded,
            "history_off": s.history_off,
            "kept_start": s.kept_start,
            "alarm_at": s.alarm_at,
            "board_warned": s.board_warned,
            "theme": s.theme,
            "theme_ask": s.theme_ask,
            "theme_reply": s.theme_reply,
            "fake_ban_auto": s.fake_ban_auto,
            "volume_native": s.volume_native,
        });
        write_atomic(&self.path, serde_json::to_string_pretty(&v).map_err(io::Error::other)?.as_bytes())
    }

    /// Прочитать, изменить, записать.
    pub fn update(&self, f: impl FnOnce(&mut Settings)) -> Settings {
        let mut s = self.load();
        f(&mut s);
        let _ = self.save(&s);
        s
    }
}

pub(crate) fn unix_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Слово для сравнения: нижний регистр, «ё» как «е», только буквы и цифры.
pub fn norm_word(s: &str) -> String {
    s.to_lowercase().replace('ё', "е").chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Подходит ли распознанная фраза под одно из слов (целиком, не частью фразы).
pub fn phrase_matches(phrase: &str, words: &[String]) -> bool {
    let p = norm_word(phrase);
    !p.is_empty() && words.iter().any(|w| norm_word(w) == p)
}

fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}

/// Список адресов Worker из `workers.json` (массив строк). Нет файла = `None` (тогда берётся `worker_url` из config.ini).
pub fn load_workers(path: &Path) -> Option<Vec<String>> {
    let b = fs::read(path).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&b).ok()?;
    let a = v.as_array().or_else(|| v.get("workers").and_then(|x| x.as_array()))?;
    Some(a.iter().filter_map(|x| x.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
}

pub fn save_workers(path: &Path, urls: &[String]) -> io::Result<()> {
    write_atomic(path, serde_json::to_string_pretty(urls).map_err(io::Error::other)?.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zset-{name}-{}", std::process::id()));
        let _ = fs::create_dir_all(&d);
        d
    }

    #[test]
    fn defaults_when_missing_or_broken() {
        let d = tmp("def");
        let f = SettingsFile::new(d.join("settings.json"));
        let s = f.load();
        assert_eq!(s, Settings::default());
        assert!(!s.voice_enabled, "голосовые команды по умолчанию выключены");
        fs::write(d.join("settings.json"), "{не json").unwrap();
        assert_eq!(f.load(), Settings::default());
    }

    #[test]
    fn roundtrip_and_update() {
        let d = tmp("rt");
        let f = SettingsFile::new(d.join("settings.json"));
        f.update(|s| {
            s.tz_min = Some(240);
            s.alarm_sound = "call_ring".into();
            s.voice_enabled = true;
            s.alarm_at = Some(1_800_000_000);
        });
        let s = f.load();
        assert_eq!((s.tz_min, s.alarm_sound.as_str(), s.voice_enabled, s.alarm_at), (Some(240), "call_ring", true, Some(1_800_000_000)));
        f.update(|s| s.tz_min = Some(5000));
        assert_eq!(f.load().tz_min, None, "нелепый сдвиг отбрасывается");
    }

    #[test]
    fn phrase_matching_is_whole_phrase() {
        let w: Vec<String> = vec!["ребут".into(), "reboot".into()];
        assert!(phrase_matches("Ребут", &w) && phrase_matches("  reboot! ", &w) && phrase_matches("РЕБУТ.", &w));
        assert!(!phrase_matches("ребутни пожалуйста", &w), "часть фразы не считается");
        assert!(!phrase_matches("", &w) && !phrase_matches("перезагрузка", &w));
        assert!(phrase_matches("Ёлка", &["елка".to_string()]));
    }

    #[test]
    fn workers_file() {
        let d = tmp("w");
        let p = d.join("workers.json");
        assert_eq!(load_workers(&p), None);
        save_workers(&p, &["https://a.workers.dev".into(), "https://b.workers.dev".into()]).unwrap();
        assert_eq!(load_workers(&p).unwrap().len(), 2);
        save_workers(&p, &[]).unwrap();
        assert_eq!(load_workers(&p), Some(vec![]), "пустой список — осознанно пустой, config.ini не подмешивается");
    }
}
