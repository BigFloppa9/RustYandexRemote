//! Short-lived user- and station-bound callbacks; independent from Telegram.
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};
use thiserror::Error;

const MAX_BUTTONS: usize = 2048;
const BUTTON_TTL: Duration = Duration::from_secs(1800);
const PROMPT_TTL: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Intent {
    pub user: i64,
    pub station: String,
    pub mode: String,
    pub action: String,
    pub args: Vec<String>,
    pub once: bool,
}

#[derive(Debug, Error)]
pub enum IntentError {
    #[error("button is expired or invalid")]
    Expired,
    #[error("button belongs to another user or station")]
    Mismatch,
}

struct Entry {
    intent: Intent,
    expires: Instant,
}

#[derive(Default)]
pub struct Intents {
    buttons: HashMap<String, Entry>,
    order: VecDeque<String>,
    pending: HashMap<i64, Entry>,
}

impl Intents {
    pub fn button(&mut self, intent: Intent, now: Instant) -> String {
        while let Some(first) = self.order.front() {
            if self.buttons.len() < MAX_BUTTONS
                && self.buttons.get(first).is_some_and(|e| e.expires > now)
            {
                break;
            }
            if let Some(old) = self.order.pop_front() {
                self.buttons.remove(&old);
            }
        }
        let token = uuid::Uuid::new_v4().simple().to_string();
        self.order.push_back(token.clone());
        self.buttons.insert(
            token.clone(),
            Entry {
                intent,
                expires: now + BUTTON_TTL,
            },
        );
        format!("u:{token}")
    }

    pub fn resolve(
        &mut self,
        callback: &str,
        user: i64,
        station: &str,
        now: Instant,
    ) -> Result<Intent, IntentError> {
        let token = callback.strip_prefix("u:").ok_or(IntentError::Expired)?;
        let entry = self.buttons.get(token).ok_or(IntentError::Expired)?;
        if entry.expires <= now {
            return Err(IntentError::Expired);
        }
        if entry.intent.user != user || entry.intent.station != station {
            return Err(IntentError::Mismatch);
        }
        let intent = entry.intent.clone();
        if intent.once {
            self.buttons.remove(token);
            self.order.retain(|entry| entry != token);
        }
        Ok(intent)
    }

    pub fn prompt(&mut self, intent: Intent, now: Instant) {
        self.pending.insert(
            intent.user,
            Entry {
                intent,
                expires: now + PROMPT_TTL,
            },
        );
    }

    pub fn take_input(
        &mut self,
        user: i64,
        station: &str,
        now: Instant,
    ) -> Result<Option<Intent>, IntentError> {
        match self.pending.remove(&user) {
            None => Ok(None),
            Some(entry) if entry.expires <= now => Err(IntentError::Expired),
            Some(entry) if entry.intent.station != station => Err(IntentError::Mismatch),
            Some(entry) => Ok(Some(entry.intent)),
        }
    }
}
