//! One explicitly invoked test polling iteration. Not a service entry point.
use crate::{
    engine::Engine,
    telegram_api::{TelegramClient, TelegramError},
    telegram_update,
};
use std::time::Instant;

pub async fn poll_once(
    engine: &Engine,
    telegram: &TelegramClient,
    offset: i64,
    wall_now: f64,
) -> Result<i64, TelegramError> {
    let updates = telegram.updates(offset).await?;
    let mut next = offset;
    for update in updates {
        let Some(id) = update.get("update_id").and_then(|v| v.as_i64()) else {
            continue;
        };
        if id < next {
            continue;
        }
        next = id.saturating_add(1);
        if let Some(reply) =
            telegram_update::dispatch(engine, &update, Instant::now(), wall_now).await
        {
            if let Some(id) = &reply.callback_id {
                telegram.answer_callback(id).await?;
            }
            telegram
                .send_message(reply.chat_id, &reply.text, reply.keyboard)
                .await?;
        }
    }
    Ok(next)
}
