//! Decode Telegram updates and generate replies without sending them.
use crate::engine::{Callback, Engine, EngineError, Message, View};
use serde_json::{json, Value};
use std::time::Instant;

pub struct Reply {
    pub chat_id: i64,
    pub text: String,
    pub keyboard: Option<Value>,
    pub callback_id: Option<String>,
}

fn render(view: View) -> (String, Value) {
    let rows: Vec<Vec<Value>> = view
        .buttons
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|b| json!({"text":b.text,"callback_data":b.callback}))
                .collect()
        })
        .collect();
    (view.text, json!({"inline_keyboard":rows}))
}

fn error_text(error: &EngineError) -> &'static str {
    match error {
        EngineError::Forbidden => "⚠️ Доступ к действию не предоставлен.",
        EngineError::Duplicate => "⚠️ Эта команда уже обработана.",
        EngineError::Busy => "⏳ Дождитесь завершения предыдущей команды.",
        EngineError::Invalid => "⚠️ Действие недоступно или кнопка устарела. Откройте /menu.",
        EngineError::Unknown | EngineError::Device(crate::Error::Unknown) => {
            "⚠️ Результат действия неизвестен. Проверьте состояние станции перед повтором."
        }
        EngineError::Device(_) => {
            "⚠️ Не удалось выполнить действие. Проверьте связь и доступность функции."
        }
    }
}

pub async fn dispatch(
    engine: &Engine,
    update: &Value,
    now: Instant,
    wall_now: f64,
) -> Option<Reply> {
    let started_at = engine.started_at();
    if let Some(message) = update.get("message") {
        let user = message.pointer("/from/id")?.as_i64()?;
        let chat_id = message.pointer("/chat/id")?.as_i64()?;
        let chat_type = message.pointer("/chat/type")?.as_str()?;
        let date = message.get("date")?.as_i64()?;
        let message_id = message.get("message_id")?.as_i64()?;
        let text = message.get("text")?.as_str()?;
        if chat_type != "private" || user != chat_id || date < started_at {
            return None;
        }
        let command = text
            .split_whitespace()
            .next()
            .unwrap_or("")
            .split('@')
            .next()
            .unwrap_or("");
        let request_id = format!("m:{chat_id}:{message_id}");
        let result = if matches!(command, "/start" | "/menu") {
            engine
                .menu(user, chat_id, chat_type, now)
                .await
                .map(|view| {
                    let (text, keyboard) = render(view);
                    (text, Some(keyboard))
                })
        } else {
            engine
                .handle(Message {
                    user,
                    chat: chat_id,
                    chat_type,
                    date,
                    request_id: &request_id,
                    text,
                    now: wall_now,
                })
                .await
                .map(|text| (text, None))
        };
        let (text, keyboard) = match result {
            Ok(value) => value,
            Err(EngineError::Forbidden) => return None,
            Err(error) => (error_text(&error).to_owned(), None),
        };
        return Some(Reply {
            chat_id,
            text,
            keyboard,
            callback_id: None,
        });
    }
    if let Some(callback) = update.get("callback_query") {
        let user = callback.pointer("/from/id")?.as_i64()?;
        let chat_id = callback.pointer("/message/chat/id")?.as_i64()?;
        let chat_type = callback.pointer("/message/chat/type")?.as_str()?;
        let data = callback.get("data")?.as_str()?;
        let id = callback.get("id")?.as_str()?;
        if chat_type != "private" || user != chat_id {
            return None;
        }
        let request_id = format!("c:{id}");
        let result = engine
            .callback(Callback {
                user,
                chat: chat_id,
                chat_type,
                data,
                request_id: &request_id,
                now,
                wall_now,
            })
            .await;
        let text = match result {
            Ok(text) => text,
            Err(EngineError::Forbidden) => return None,
            Err(error) => error_text(&error).to_owned(),
        };
        return Some(Reply {
            chat_id,
            text,
            keyboard: None,
            callback_id: Some(id.to_owned()),
        });
    }
    None
}
