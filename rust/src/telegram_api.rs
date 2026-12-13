//! Minimal Bot API transport. Does not start a poller or grant permissions.
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::{net::IpAddr, time::Duration};
use thiserror::Error;
use url::Url;

const LIMIT: usize = 1024 * 1024;

#[derive(Debug, Error)]
pub enum TelegramError {
    #[error("invalid Telegram configuration")]
    Config,
    #[error("Telegram request failed; result may be unknown")]
    Transport,
    #[error("Telegram rejected the request")]
    Api,
    #[error("invalid Telegram response")]
    Response,
}

pub struct TelegramClient {
    http: reqwest::Client,
    base: Url,
    token: String,
}

impl TelegramClient {
    pub fn new(token: String, proxy: Option<&str>, base: &str) -> Result<Self, TelegramError> {
        let (prefix, suffix) = token.split_once(':').ok_or(TelegramError::Config)?;
        if !(5..=15).contains(&prefix.len())
            || !prefix.bytes().all(|c| c.is_ascii_digit())
            || suffix.len() < 20
            || !suffix
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Err(TelegramError::Config);
        }
        let base = Url::parse(base).map_err(|_| TelegramError::Config)?;
        let host = base.host_str().ok_or(TelegramError::Config)?;
        let loopback = host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<IpAddr>()
                .map(|ip| ip.is_loopback())
                .unwrap_or(false);
        if !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || base.path() != "/"
            || !(base.scheme() == "https" && host == "api.telegram.org"
                || base.scheme() == "http" && loopback)
        {
            return Err(TelegramError::Config);
        }
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(40));
        if let Some(proxy) = proxy {
            let parsed = Url::parse(proxy).map_err(|_| TelegramError::Config)?;
            if !matches!(parsed.scheme(), "http" | "socks5") || parsed.host_str().is_none() {
                return Err(TelegramError::Config);
            }
            builder = builder.proxy(reqwest::Proxy::all(proxy).map_err(|_| TelegramError::Config)?);
        }
        let http = builder.build().map_err(|_| TelegramError::Config)?;
        Ok(Self { http, base, token })
    }

    async fn call(&self, method: &str, body: Value) -> Result<Value, TelegramError> {
        if !matches!(method, "getUpdates" | "sendMessage" | "answerCallbackQuery") {
            return Err(TelegramError::Config);
        }
        let url = self
            .base
            .join(&format!("/bot{}/{method}", self.token))
            .map_err(|_| TelegramError::Config)?;
        // Do not retain or log reqwest errors: they include the token-bearing URL.
        let response = self
            .http
            .post(url)
            .json(&body)
            .send()
            .await
            .map_err(|_| TelegramError::Transport)?;
        if !response.status().is_success() {
            return Err(TelegramError::Api);
        }
        if response.content_length().is_some_and(|n| n > LIMIT as u64) {
            return Err(TelegramError::Response);
        }
        let mut bytes = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| TelegramError::Transport)?;
            if chunk.len() > LIMIT.saturating_sub(bytes.len()) {
                return Err(TelegramError::Response);
            }
            bytes.extend_from_slice(&chunk);
        }
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| TelegramError::Response)?;
        if value.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(TelegramError::Api);
        }
        value.get("result").cloned().ok_or(TelegramError::Response)
    }

    pub async fn updates(&self, offset: i64) -> Result<Vec<Value>, TelegramError> {
        let value = self
            .call(
                "getUpdates",
                json!({"offset":offset,"timeout":25,
            "allowed_updates":["message","callback_query"]}),
            )
            .await?;
        value.as_array().cloned().ok_or(TelegramError::Response)
    }

    pub async fn send_message(
        &self,
        chat_id: i64,
        text: &str,
        keyboard: Option<Value>,
    ) -> Result<Value, TelegramError> {
        if text.is_empty() || text.chars().count() > 4096 {
            return Err(TelegramError::Config);
        }
        let mut body = json!({"chat_id":chat_id,"text":text,"parse_mode":"HTML"});
        if let Some(keyboard) = keyboard {
            body["reply_markup"] = keyboard;
        }
        self.call("sendMessage", body).await
    }

    pub async fn answer_callback(&self, id: &str) -> Result<(), TelegramError> {
        if id.is_empty() || id.len() > 256 {
            return Err(TelegramError::Config);
        }
        self.call("answerCallbackQuery", json!({"callback_query_id":id}))
            .await?;
        Ok(())
    }
}
