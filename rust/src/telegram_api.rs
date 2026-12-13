//! Minimal Bot API transport. Does not start a poller or grant permissions.
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::{net::IpAddr, time::Duration};
use thiserror::Error;
use url::Url;

const LIMIT: usize = 1024 * 1024;
const FILE_LIMIT: usize = 20 * 1024 * 1024;
const SEND_LIMIT: usize = 50 * 1024 * 1024;

async fn bounded(response: reqwest::Response, limit: usize) -> Result<Vec<u8>, TelegramError> {
    if !response.status().is_success() {
        return Err(TelegramError::Api);
    }
    read_limited(response, limit).await
}

async fn read_limited(response: reqwest::Response, limit: usize) -> Result<Vec<u8>, TelegramError> {
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(TelegramError::Response);
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| TelegramError::Transport)?;
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err(TelegramError::Response);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn api_result(response: reqwest::Response) -> Result<Value, TelegramError> {
    let success = response.status().is_success();
    let bytes = read_limited(response, LIMIT).await?;
    let value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) if !success => return Err(TelegramError::Api),
        Err(_) => return Err(TelegramError::Response),
    };
    if value.get("ok").and_then(Value::as_bool) != Some(true) {
        if value
            .get("description")
            .and_then(Value::as_str)
            .is_some_and(|d| d.contains("message is not modified"))
        {
            return Err(TelegramError::NotModified);
        }
        return Err(TelegramError::Api);
    }
    value.get("result").cloned().ok_or(TelegramError::Response)
}

fn valid_file_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.starts_with('/')
        && path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
        })
}

/// Telegram upload type; each maps to a dedicated Bot API method and form field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Document,
    Audio,
    Photo,
    Video,
}

impl FileKind {
    fn method(self) -> &'static str {
        match self {
            Self::Document => "sendDocument",
            Self::Audio => "sendAudio",
            Self::Photo => "sendPhoto",
            Self::Video => "sendVideo",
        }
    }
    fn field(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Audio => "audio",
            Self::Photo => "photo",
            Self::Video => "video",
        }
    }
}

#[derive(Debug, Error)]
pub enum TelegramError {
    #[error("invalid Telegram configuration")]
    Config,
    #[error("Telegram request failed; result may be unknown")]
    Transport,
    #[error("Telegram request timed out; result may be unknown")]
    Timeout,
    #[error("could not connect to Telegram or its proxy")]
    Connect,
    #[error("Telegram rejected the request")]
    Api,
    #[error("message content is unchanged")]
    NotModified,
    #[error("invalid Telegram response")]
    Response,
}

impl TelegramError {
    /// Static, secret-free label for logs.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Transport => "transport",
            Self::Timeout => "timeout",
            Self::Connect => "connect",
            Self::Api => "api",
            Self::NotModified => "not_modified",
            Self::Response => "response",
        }
    }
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
        if !matches!(
            method,
            "getUpdates"
                | "sendMessage"
                | "editMessageText"
                | "answerCallbackQuery"
                | "getFile"
                | "setMyCommands"
                | "setChatMenuButton"
                | "deleteWebhook"
        ) {
            return Err(TelegramError::Config);
        }
        let url = self
            .base
            .join(&format!("/bot{}/{method}", self.token))
            .map_err(|_| TelegramError::Config)?;
        // Do not retain or log reqwest errors: they include the token-bearing URL.
        let response = self.http.post(url).json(&body).send().await.map_err(|e| {
            if e.is_timeout() {
                TelegramError::Timeout
            } else if e.is_connect() {
                TelegramError::Connect
            } else {
                TelegramError::Transport
            }
        })?;
        api_result(response).await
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

    /// Long polling needs a clean slate if a webhook was configured earlier; pending updates stay.
    pub async fn delete_webhook(&self) -> Result<(), TelegramError> {
        self.call("deleteWebhook", json!({"drop_pending_updates": false}))
            .await?;
        Ok(())
    }

    pub async fn answer_callback(&self, id: &str) -> Result<(), TelegramError> {
        self.answer_callback_text(id, None).await
    }

    /// Answer a callback; text is shown as an alert so the user cannot miss a refusal.
    pub async fn answer_callback_text(
        &self,
        id: &str,
        alert: Option<&str>,
    ) -> Result<(), TelegramError> {
        if id.is_empty() || id.len() > 256 {
            return Err(TelegramError::Config);
        }
        let mut body = json!({"callback_query_id":id});
        if let Some(text) = alert {
            body["text"] = json!(text.chars().take(200).collect::<String>());
            body["show_alert"] = json!(true);
        }
        self.call("answerCallbackQuery", body).await?;
        Ok(())
    }

    pub async fn edit_message(
        &self,
        chat_id: i64,
        message_id: i64,
        text: &str,
        keyboard: Option<Value>,
    ) -> Result<Value, TelegramError> {
        if text.is_empty() || text.chars().count() > 4096 || message_id <= 0 {
            return Err(TelegramError::Config);
        }
        let mut body =
            json!({"chat_id":chat_id,"message_id":message_id,"text":text,"parse_mode":"HTML"});
        if let Some(keyboard) = keyboard {
            body["reply_markup"] = keyboard;
        }
        self.call("editMessageText", body).await
    }

    /// Publish the slash-command list for everyone and for the owner chat, then show it in the menu button.
    pub async fn publish_commands(
        &self,
        commands: &[(&str, &str)],
        owner: i64,
    ) -> Result<(), TelegramError> {
        let list: Vec<Value> = commands
            .iter()
            .map(|(command, description)| json!({"command":command,"description":description}))
            .collect();
        self.call("setMyCommands", json!({"commands":list})).await?;
        self.call(
            "setMyCommands",
            json!({"commands":list,"scope":{"type":"chat","chat_id":owner}}),
        )
        .await?;
        self.call(
            "setChatMenuButton",
            json!({"chat_id":owner,"menu_button":{"type":"commands"}}),
        )
        .await?;
        Ok(())
    }

    pub async fn download_file(&self, id: &str) -> Result<Vec<u8>, TelegramError> {
        if id.is_empty() || id.len() > 512 || !id.bytes().all(|c| c.is_ascii_graphic()) {
            return Err(TelegramError::Config);
        }
        let file = self.call("getFile", json!({"file_id":id})).await?;
        if file
            .get("file_size")
            .and_then(Value::as_u64)
            .is_some_and(|n| n > FILE_LIMIT as u64)
        {
            return Err(TelegramError::Response);
        }
        let path = file
            .get("file_path")
            .and_then(Value::as_str)
            .ok_or(TelegramError::Response)?;
        if !valid_file_path(path) {
            return Err(TelegramError::Response);
        }
        let url = self
            .base
            .join(&format!("/file/bot{}/{path}", self.token))
            .map_err(|_| TelegramError::Config)?;
        let response = self
            .http
            .get(url)
            .timeout(Duration::from_secs(90))
            .send()
            .await
            .map_err(|_| TelegramError::Transport)?;
        bounded(response, FILE_LIMIT).await
    }

    pub async fn send_document(
        &self,
        chat_id: i64,
        data: Vec<u8>,
        filename: &str,
        caption: &str,
    ) -> Result<Value, TelegramError> {
        self.send_file(FileKind::Document, chat_id, data, filename, caption, None)
            .await
    }

    pub async fn send_file(
        &self,
        kind: FileKind,
        chat_id: i64,
        data: Vec<u8>,
        filename: &str,
        caption: &str,
        keyboard: Option<Value>,
    ) -> Result<Value, TelegramError> {
        if data.is_empty()
            || data.len() > SEND_LIMIT
            || filename.is_empty()
            || filename.len() > 128
            || !filename
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
            || matches!(filename, "." | "..")
            || caption.chars().count() > 1024
        {
            return Err(TelegramError::Config);
        }
        let part = reqwest::multipart::Part::bytes(data).file_name(filename.to_owned());
        let mut form = reqwest::multipart::Form::new()
            .text("chat_id", chat_id.to_string())
            .text("caption", caption.to_owned())
            .text("parse_mode", "HTML")
            .part(kind.field(), part);
        if let Some(keyboard) = keyboard {
            form = form.text("reply_markup", keyboard.to_string());
        }
        let url = self
            .base
            .join(&format!("/bot{}/{}", self.token, kind.method()))
            .map_err(|_| TelegramError::Config)?;
        let response = self
            .http
            .post(url)
            .timeout(Duration::from_secs(120))
            .multipart(form)
            .send()
            .await
            .map_err(|_| TelegramError::Transport)?;
        api_result(response).await
    }
}
