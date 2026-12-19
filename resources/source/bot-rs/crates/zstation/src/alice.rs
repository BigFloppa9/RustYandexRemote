//! Канал к Алисе: отладочный CLI `maind --cli`. Команда `q`, затем текст запроса строкой, `x` выход.
//! Запрос уходит в облако Алисы как обычная текстовая фраза: «Повтори за мной: …» озвучивает текст, «пауза» ставит
//! музыку на паузу. Протокол сверен с yapanel-web (device/assistant/alice.go, alarmd.sh).
use crate::shell::run_sh;

const QUASAR: &str = "/system/vendor/quasar";
const MAX_TEXT: usize = 300;

/// Тема звуков события: имена файлов в `sounds/` для «обращение к Алисе» и «ответ Алисы».
pub const THEMES: [(&str, &str, &str, &str); 5] = [
    ("yandex", "🟣 Яндекс Станция", "call_connected", "call_ended"),
    ("windows", "💻 Windows XP/11", "winxp", "win_error"),
    ("cyberpunk", "🤖 Cyberpunk / Discord", "discord", "vine_boom"),
    ("portal", "☢️ Half-Life / Portal", "what", "metal_pipe"),
    ("retro", "🍄 Ретро 8-bit Mario", "airhorn", "bruh"),
];

/// Звук темы: `ask` = при обращении к Алисе, иначе при ответе. Неизвестная тема = «Яндекс».
pub fn theme_sound(theme: &str, ask: bool) -> &'static str {
    let t = THEMES.iter().find(|t| t.0 == theme).unwrap_or(&THEMES[0]);
    if ask { t.2 } else { t.3 }
}

pub fn theme_name(theme: &str) -> &'static str {
    THEMES.iter().find(|t| t.0 == theme).unwrap_or(&THEMES[0]).1
}

/// Кнопки плеера и фраза, которую услышит Алиса.
pub fn media_phrase(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "play" => "включи музыку",
        "pause" => "пауза",
        "prev" => "предыдущий трек",
        "next" => "следующий трек",
        "stop" => "стоп",
        "wave" => "включи Мою волну",
        _ => return None,
    })
}

/// Текст для запроса: без управляющих символов, одной строкой, 1-300 знаков.
pub fn clean_text(text: &str) -> Option<String> {
    let t: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty() && t.chars().count() <= MAX_TEXT).then_some(t)
}

/// Команда оболочки: текст берётся из файла (в команду он не попадает), затем CLI получает `q`, текст, `x`.
fn cli_cmd(file: &str) -> String {
    format!(
        "[ -x {QUASAR}/maind ] || {{ echo no_maind; exit 3; }}; t=$(cat '{file}'); rm -f '{file}'; \
         {{ sleep 2; printf 'q\\n'; sleep 0.5; printf '%s\\n' \"$t\"; sleep 3; printf 'x\\n'; sleep 1; }} \
         | LD_LIBRARY_PATH={QUASAR}/libs {QUASAR}/maind --cli >/dev/null 2>&1; echo sent"
    )
}

/// Есть ли на колонке CLI Алисы.
pub fn cli_present() -> bool {
    crate::target::is_file(&format!("{QUASAR}/maind"))
}

/// Отправить Алисе текстовый запрос. Ошибка: понятная причина.
pub async fn query(text: &str) -> Result<(), String> {
    let t = clean_text(text).ok_or("текст пустой или длиннее 300 знаков")?;
    if !cli_present() {
        return Err("на колонке нет отладочного CLI Алисы (maind): озвучка и команды Алисе недоступны".into());
    }
    let file = format!("/tmp/zbot_alice_{}.txt", std::process::id());
    if !crate::target::write(&file, t.as_bytes()) {
        return Err("не удалось записать запрос на колонку".into());
    }
    let r = run_sh(&cli_cmd(&file), 25).await;
    let _ = crate::target::remove(&file);
    if r.out.contains("sent") {
        Ok(())
    } else if r.out.contains("no_maind") {
        Err("CLI Алисы не найден".into())
    } else {
        Err("CLI Алисы не ответил за отведённое время".into())
    }
}

/// Произнести текст голосом Алисы.
pub async fn say(text: &str) -> Result<(), String> {
    let t = clean_text(text).ok_or("текст пустой или длиннее 300 знаков")?;
    query(&format!("Повтори за мной: {t}")).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_cleaned_and_limited() {
        assert_eq!(clean_text("  привет\n\tмир \u{7} ").as_deref(), Some("привет мир"));
        assert_eq!(clean_text("   "), None);
        assert_eq!(clean_text(&"я".repeat(301)), None);
        assert!(clean_text(&"я".repeat(300)).is_some());
    }

    #[test]
    fn command_does_not_embed_the_text() {
        let c = cli_cmd("/tmp/x.txt");
        assert!(c.contains("cat '/tmp/x.txt'") && c.contains("maind --cli") && c.contains("printf 'q\\n'"));
        assert!(!c.contains("привет"), "текст идёт файлом, а не в команде");
    }

    #[test]
    fn themes_and_media() {
        assert_eq!(theme_sound("windows", true), "winxp");
        assert_eq!(theme_sound("retro", false), "bruh");
        assert_eq!(theme_sound("нет такой", true), "call_connected");
        assert_eq!(media_phrase("wave"), Some("включи Мою волну"));
        assert_eq!(media_phrase("x"), None);
    }
}
