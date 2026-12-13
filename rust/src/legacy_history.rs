//! Read-only access to the owner's previous action journal; never import executable code.
use crate::errors::{BotError, BotResult};
use std::path::Path;

pub fn read(root: Option<&Path>, station: &str) -> BotResult<String> {
    let root = root.ok_or_else(|| BotError::unavailable("Каталог прежней истории не настроен"))?;
    let broken = || {
        BotError::unavailable(
            "Прежняя история недоступна или повреждена; файл сохранён без изменений",
        )
    };
    if !station
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err(BotError::invalid("Некорректная станция"));
    }
    let path = root.join(format!("history-{station}.json"));
    let meta = match std::fs::metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok("У прежнего бота нет сохранённой истории этой станции".into());
        }
        Err(_) => return Err(broken()),
    };
    if meta.len() > 1024 * 1024 {
        return Err(BotError::invalid(
            "Прежний журнал слишком большой для просмотра",
        ));
    }
    let data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).map_err(|_| broken())?)
            .map_err(|_| broken())?;
    let days = data.as_object().ok_or_else(broken)?;
    let mut lines = Vec::new();
    for (date, entries) in days {
        for event in entries.as_array().ok_or_else(broken)? {
            let event = event.as_object().ok_or_else(broken)?;
            let field = |key: &str| {
                event
                    .get(key)
                    .map(crate::presentation::text_of)
                    .unwrap_or_default()
            };
            lines.push(format!(
                "{date} {}\n{}\n{}",
                field("time"),
                field("user"),
                field("alice")
            ));
        }
    }
    let tail = lines[lines.len().saturating_sub(10)..].join("\n\n");
    let chars: Vec<char> = tail.chars().collect();
    let shown: String = chars[chars.len().saturating_sub(3400)..].iter().collect();
    Ok(format!(
        "История действий прежнего бота (не полная история диалогов Алисы):\n\n{shown}"
    ))
}
