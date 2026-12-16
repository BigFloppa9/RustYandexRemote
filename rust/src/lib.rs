//! Experimental LUNA HTTP adapter. This is not yet a Telegram bot.
pub mod assets;
pub mod assistant;
pub mod audio;
pub mod backup;
pub mod bot;
pub mod config;
pub mod discovery;
pub mod display;
pub mod errors;
pub mod gate;
pub mod instance;
pub mod interactions;
pub mod legacy_history;
pub mod logging;
pub mod modmeta;
pub mod modules;
pub mod presentation;
pub mod service;
pub mod store;
pub mod telegram_api;
pub mod ui;
use futures_util::StreamExt;
use serde::Deserialize;
use std::{collections::HashSet, net::IpAddr, time::Duration};
use thiserror::Error;
use url::Url;

const JSON_LIMIT: usize = 1024 * 1024;
const RECORDING_LIMIT: usize = 12 * 1024 * 1024;
const RETRY_GET: &[&str] = &[
    "device",
    "clock",
    "sensors",
    "volume",
    "plugins",
    "media",
    "microphone/devices",
];

#[derive(Debug, Error)]
pub enum Error {
    #[error("invalid configuration")]
    Config,
    #[error("LUNA unavailable")]
    Transport,
    #[error("LUNA rejected operation (HTTP {0})")]
    Status(u16),
    #[error("response exceeds limit")]
    TooLarge,
    #[error("invalid LUNA response")]
    Response,
    #[error("unexpected station model")]
    Model,
    #[error("capability unavailable")]
    Capability,
    #[error("invalid input")]
    Input,
    #[error("operation result unknown after transport failure")]
    Unknown,
}

#[derive(Debug, Deserialize)]
pub struct Topology {
    #[serde(default)]
    pub ring_count: u16,
    #[serde(default)]
    pub logo_count: u16,
}

#[derive(Debug, Deserialize)]
pub struct Device {
    pub model: String,
    pub architecture: String,
    pub features: HashSet<String>,
    #[serde(default)]
    pub led: Option<Topology>,
}

#[derive(Debug, Deserialize)]
pub struct Clock {
    pub available: bool,
    #[serde(default)]
    pub text_available: bool,
    #[serde(default)]
    pub segments: Vec<String>,
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub struct AudioJob {
    pub id: String,
    pub state: String,
    pub cleanup: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station_volume_percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback_volume_percent: Option<u8>,
}

fn scale_pcm16(wav: &[u8], percent: u8) -> Result<Vec<u8>, Error> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).map_err(|_| Error::Input)?;
    let spec = reader.spec();
    if spec.bits_per_sample != 16
        || spec.sample_format != hound::SampleFormat::Int
        || !matches!(spec.channels, 1 | 2)
        || spec.sample_rate == 0
    {
        return Err(Error::Input);
    }
    let mut output = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut output, spec).map_err(|_| Error::Input)?;
        for sample in reader.samples::<i16>() {
            let sample = sample.map_err(|_| Error::Input)?;
            let scaled = (i32::from(sample) * i32::from(percent)) / 100;
            writer
                .write_sample(scaled as i16)
                .map_err(|_| Error::Input)?;
        }
        writer.finalize().map_err(|_| Error::Input)?;
    }
    let result = output.into_inner();
    if result.len() > 64 * 1024 * 1024 {
        return Err(Error::Input);
    }
    Ok(result)
}

fn validate_recording(data: &[u8], seconds: u8) -> Result<(), Error> {
    if data.len() < 12 || &data[..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(Error::Response);
    }
    let read_u16 = |offset: usize| -> Option<u16> {
        Some(u16::from_le_bytes(
            data.get(offset..offset + 2)?.try_into().ok()?,
        ))
    };
    let read_u32 = |offset: usize| -> Option<u32> {
        Some(u32::from_le_bytes(
            data.get(offset..offset + 4)?.try_into().ok()?,
        ))
    };
    let mut at = 12usize;
    let mut format = None;
    while at.checked_add(8).is_some_and(|end| end <= data.len()) {
        let length = read_u32(at + 4).ok_or(Error::Response)? as usize;
        let start = at + 8;
        let end = start.checked_add(length).ok_or(Error::Response)?;
        if end > data.len() {
            return Err(Error::Response);
        }
        if &data[at..at + 4] == b"fmt " {
            if length < 16 || read_u16(start) != Some(1) {
                return Err(Error::Response);
            }
            let channels = read_u16(start + 2).ok_or(Error::Response)?;
            let rate = read_u32(start + 4).ok_or(Error::Response)?;
            let bits = read_u16(start + 14).ok_or(Error::Response)?;
            if !matches!(channels, 1 | 2) || rate == 0 || !matches!(bits, 8 | 16 | 24 | 32) {
                return Err(Error::Response);
            }
            format = Some((channels as usize, rate as usize, bits as usize / 8));
        } else if &data[at..at + 4] == b"data" {
            let (channels, rate, width) = format.ok_or(Error::Response)?;
            let frame = channels * width;
            if length == 0
                || !length.is_multiple_of(frame)
                || length / frame > rate.saturating_mul(seconds as usize + 2)
            {
                return Err(Error::Response);
            }
            return Ok(());
        }
        at = end.checked_add(length % 2).ok_or(Error::Response)?;
    }
    Err(Error::Response)
}

impl AudioJob {
    fn validate(self) -> Result<Self, Error> {
        uuid::Uuid::parse_str(&self.id).map_err(|_| Error::Response)?;
        if !matches!(
            self.state.as_str(),
            "queued" | "playing" | "succeeded" | "failed" | "cancelled" | "interrupted"
        ) || !matches!(self.cleanup.as_str(), "pending" | "complete" | "failed")
        {
            return Err(Error::Response);
        }
        Ok(self)
    }
}

pub struct Luna {
    http: reqwest::Client,
    base: Url,
    expected_model: String,
    token: Option<String>,
    allow_owner_tools: bool,
    allow_packages: bool,
}

enum Body {
    Json(serde_json::Value),
    Bytes(Vec<u8>),
}

impl Luna {
    pub fn new(url: &str, expected_model: &str, token: Option<String>) -> Result<Self, Error> {
        let mut base = Url::parse(url).map_err(|_| Error::Config)?;
        let host = base.host_str().ok_or(Error::Config)?;
        let loopback = host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<IpAddr>()
                .map(|ip| ip.is_loopback())
                .unwrap_or(false);
        if !matches!(base.scheme(), "http" | "https")
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || base.path().trim_end_matches('/') != "/api"
            || (!loopback
                && (base.scheme() != "https" || token.as_deref().unwrap_or("").is_empty()))
            || expected_model.is_empty()
            || expected_model.len() > 80
            || !expected_model
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return Err(Error::Config);
        }
        base.set_path("/api/");
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| Error::Config)?;
        Ok(Self {
            http,
            base,
            expected_model: expected_model.into(),
            token,
            allow_owner_tools: false,
            allow_packages: false,
        })
    }

    pub fn with_owner_tools(mut self, enabled: bool) -> Self {
        self.allow_owner_tools = enabled;
        self
    }

    pub fn with_packages(mut self, enabled: bool) -> Self {
        self.allow_packages = enabled;
        self
    }

    async fn get(&self, path: &str) -> Result<Vec<u8>, Error> {
        let job_path = path
            .strip_prefix("audio/jobs/")
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok());
        if !RETRY_GET.contains(&path)
            && path != "audio/jobs"
            && !job_path
            && !matches!(
                path,
                "owner/system" | "owner/phase" | "owner/files" | "alice/command?timeout_ms=1000"
            )
        {
            return Err(Error::Config);
        }
        let url = self.base.join(path).map_err(|_| Error::Config)?;
        let attempts = if RETRY_GET.contains(&path) { 2 } else { 1 };
        for attempt in 0..attempts {
            let mut request = self.http.get(url.clone());
            if let Some(token) = &self.token {
                request = request.bearer_auth(token);
            }
            match request.send().await {
                Ok(response) => {
                    if response.status().is_server_error() && attempt + 1 < attempts {
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        continue;
                    }
                    let code = response.status().as_u16();
                    if !matches!(code, 200 | 201 | 202 | 204) {
                        return Err(Error::Status(code));
                    }
                    if response
                        .content_length()
                        .is_some_and(|n| n > JSON_LIMIT as u64)
                    {
                        return Err(Error::TooLarge);
                    }
                    let mut data = Vec::new();
                    let mut stream = response.bytes_stream();
                    while let Some(chunk) = stream.next().await {
                        let chunk = chunk.map_err(|_| Error::Transport)?;
                        if chunk.len() > JSON_LIMIT.saturating_sub(data.len()) {
                            return Err(Error::TooLarge);
                        }
                        data.extend_from_slice(&chunk);
                    }
                    return Ok(data);
                }
                Err(_) if attempt + 1 < attempts => {
                    tokio::time::sleep(Duration::from_millis(150)).await
                }
                Err(_) => return Err(Error::Transport),
            }
        }
        Err(Error::Transport)
    }

    pub async fn device(&self) -> Result<Device, Error> {
        let device: Device =
            serde_json::from_slice(&self.get("device").await?).map_err(|_| Error::Response)?;
        if device.model != self.expected_model {
            return Err(Error::Model);
        }
        if let Some(led) = &device.led {
            if led.ring_count > 256 || led.logo_count > 256 {
                return Err(Error::Response);
            }
        }
        Ok(device)
    }

    pub async fn volume(&self) -> Result<u8, Error> {
        let device = self.device().await?;
        if !device.features.contains("audio.volume.alsa")
            && !device.features.contains("audio.volume.android")
        {
            return Err(Error::Capability);
        }
        #[derive(Deserialize)]
        struct Volume {
            percent: u8,
        }
        let result: Volume =
            serde_json::from_slice(&self.get("volume").await?).map_err(|_| Error::Response)?;
        if result.percent > 100 {
            return Err(Error::Response);
        }
        Ok(result.percent)
    }

    async fn post(
        &self,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, Error> {
        self.post_timeout(path, body, Duration::from_secs(10)).await
    }

    async fn post_timeout(
        &self,
        path: &str,
        body: Option<serde_json::Value>,
        timeout: Duration,
    ) -> Result<serde_json::Value, Error> {
        self.send(reqwest::Method::POST, path, body.map(Body::Json), timeout)
            .await
    }

    async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Body>,
        timeout: Duration,
    ) -> Result<serde_json::Value, Error> {
        let url = self.base.join(path).map_err(|_| Error::Config)?;
        let mut request = self.http.request(method, url).timeout(timeout);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        match body {
            Some(Body::Json(value)) => request = request.json(&value),
            Some(Body::Bytes(bytes)) => request = request.body(bytes),
            None => {}
        }
        // A timeout may happen after a physical action. Never retry a mutation.
        let response = request.send().await.map_err(|_| Error::Unknown)?;
        let code = response.status().as_u16();
        if !matches!(code, 200 | 201 | 202 | 204) {
            return Err(Error::Status(code));
        }
        if response
            .content_length()
            .is_some_and(|n| n > JSON_LIMIT as u64)
        {
            return Err(Error::TooLarge);
        }
        let mut data = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| Error::Unknown)?;
            if chunk.len() > JSON_LIMIT.saturating_sub(data.len()) {
                return Err(Error::TooLarge);
            }
            data.extend_from_slice(&chunk);
        }
        if data.is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_slice(&data).map_err(|_| Error::Response)
    }

    pub async fn set_volume(&self, percent: u8) -> Result<u8, Error> {
        if percent > 100 {
            return Err(Error::Input);
        }
        let device = self.device().await?;
        if !device.features.contains("audio.volume.alsa")
            && !device.features.contains("audio.volume.android")
        {
            return Err(Error::Capability);
        }
        let value = self
            .post("volume", Some(serde_json::json!({"percent": percent})))
            .await?;
        let result = value
            .get("percent")
            .and_then(|v| v.as_u64())
            .ok_or(Error::Response)?;
        if result > 100 {
            return Err(Error::Response);
        }
        Ok(result as u8)
    }

    pub async fn led(&self, zone: &str, color: Option<&str>) -> Result<serde_json::Value, Error> {
        if !matches!(zone, "ring" | "logo") {
            return Err(Error::Input);
        }
        if let Some(color) = color {
            if color.len() != 7
                || !color.starts_with('#')
                || !color[1..].bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(Error::Input);
            }
        }
        let device = self.device().await?;
        let topology = device.led.ok_or(Error::Capability)?;
        let (capability, count) = if zone == "ring" {
            ("led.ring.rgb", topology.ring_count)
        } else {
            ("led.logo", topology.logo_count)
        };
        if count == 0 || !device.features.contains(capability) {
            return Err(Error::Capability);
        }
        match color {
            Some(color) => {
                self.post(
                    &format!("led/{zone}"),
                    Some(serde_json::json!({"colors": [color]})),
                )
                .await
            }
            None => self.post(&format!("led/off/{zone}"), None).await,
        }
    }

    pub async fn clock(&self) -> Result<Clock, Error> {
        self.device().await?;
        let clock: Clock =
            serde_json::from_slice(&self.get("clock").await?).map_err(|_| Error::Response)?;
        if !clock.available {
            return Err(Error::Capability);
        }
        Ok(clock)
    }

    /// Live clock status exactly as LUNA reports it.
    pub async fn clock_status(&self) -> Result<serde_json::Value, Error> {
        self.clock().await?;
        serde_json::from_slice(&self.get("clock").await?).map_err(|_| Error::Response)
    }

    /// Wait up to one second for a spoken command addressed to Alice (owner speech tools).
    pub async fn alice_command(&self) -> Result<serde_json::Value, Error> {
        self.device().await?;
        serde_json::from_slice(&self.get("alice/command?timeout_ms=1000").await?)
            .map_err(|_| Error::Response)
    }

    pub async fn set_clock(&self, time: Option<&str>) -> Result<serde_json::Value, Error> {
        if let Some(time) = time {
            let bytes = time.as_bytes();
            if bytes.len() != 5
                || bytes[2] != b':'
                || ![bytes[0], bytes[1], bytes[3], bytes[4]]
                    .iter()
                    .all(u8::is_ascii_digit)
                || (bytes[0] - b'0') * 10 + bytes[1] - b'0' > 23
                || (bytes[3] - b'0') * 10 + bytes[4] - b'0' > 59
            {
                return Err(Error::Input);
            }
        }
        self.clock().await?;
        match time {
            Some(time) => {
                self.post(
                    "clock",
                    Some(serde_json::json!({"time":time,"brightness":100})),
                )
                .await
            }
            None => self.post("clock/off", None).await,
        }
    }

    pub async fn screen(&self, text: &str, brightness: u8) -> Result<serde_json::Value, Error> {
        let clock = self.clock().await?;
        if clock.text_available {
            if text.is_empty() || text.chars().count() > 64 {
                return Err(Error::Input);
            }
            self.post(
                "clock/text",
                Some(serde_json::json!({"text": text, "brightness": brightness})),
            )
            .await
        } else {
            let frame = display::segment_frame(text, brightness, &clock.segments)?;
            self.post("clock", Some(serde_json::json!({"segments": frame})))
                .await
        }
    }

    pub async fn sensors(&self) -> Result<Vec<serde_json::Value>, Error> {
        self.device().await?;
        serde_json::from_slice(&self.get("sensors").await?).map_err(|_| Error::Response)
    }

    pub async fn plugins(&self) -> Result<Vec<serde_json::Value>, Error> {
        self.device().await?;
        serde_json::from_slice(&self.get("plugins").await?).map_err(|_| Error::Response)
    }

    pub async fn media(&self, action: Option<&str>) -> Result<serde_json::Value, Error> {
        self.device().await?;
        match action {
            None => serde_json::from_slice(&self.get("media").await?).map_err(|_| Error::Response),
            Some(action) if matches!(action, "pause" | "resume" | "next" | "previous") => Ok(
                serde_json::json!({"status":"accepted","operation":self.post("media/command", Some(serde_json::json!({"action":action}))).await?}),
            ),
            _ => Err(Error::Input),
        }
    }

    pub async fn play(&self, mut wav: Vec<u8>, idempotency_key: &str) -> Result<AudioJob, Error> {
        let device = self.device().await?;
        if !device.features.contains("audio.jobs.v1") {
            return Err(Error::Capability);
        }
        if !(44..=64 * 1024 * 1024).contains(&wav.len())
            || idempotency_key.is_empty()
            || idempotency_key.len() > 128
            || !idempotency_key.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(Error::Input);
        }
        let mut applied_volume = None;
        if device.model == "yandexplum" || device.model == "yandexstation_max" {
            let volume = self.volume().await?;
            if volume == 0 {
                return Err(Error::Capability);
            }
            if device.model == "yandexplum" {
                applied_volume = Some(volume);
                wav = tokio::task::spawn_blocking(move || scale_pcm16(&wav, volume))
                    .await
                    .map_err(|_| Error::Response)??;
            }
        }
        let url = self.base.join("audio/jobs").map_err(|_| Error::Config)?;
        let mut request = self
            .http
            .post(url)
            .timeout(Duration::from_secs(60))
            .header("Content-Type", "audio/wav")
            .header("Idempotency-Key", idempotency_key)
            .body(wav);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(|_| Error::Unknown)?;
        let code = response.status().as_u16();
        if !matches!(code, 200..=202) {
            return Err(Error::Status(code));
        }
        if response
            .content_length()
            .is_some_and(|n| n > JSON_LIMIT as u64)
        {
            return Err(Error::TooLarge);
        }
        let mut data = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| Error::Unknown)?;
            if chunk.len() > JSON_LIMIT.saturating_sub(data.len()) {
                return Err(Error::TooLarge);
            }
            data.extend_from_slice(&chunk);
        }
        let job: AudioJob = serde_json::from_slice(&data).map_err(|_| Error::Response)?;
        let mut job = job.validate()?;
        job.station_volume_percent = applied_volume;
        job.playback_volume_percent = applied_volume;
        Ok(job)
    }

    pub async fn audio_jobs(&self) -> Result<Vec<AudioJob>, Error> {
        if !self.device().await?.features.contains("audio.jobs.v1") {
            return Err(Error::Capability);
        }
        let jobs: Vec<AudioJob> =
            serde_json::from_slice(&self.get("audio/jobs").await?).map_err(|_| Error::Response)?;
        jobs.into_iter().map(AudioJob::validate).collect()
    }

    pub async fn audio_status(&self, id: &str) -> Result<AudioJob, Error> {
        let id = uuid::Uuid::parse_str(id).map_err(|_| Error::Input)?;
        let data = self.get(&format!("audio/jobs/{id}")).await?;
        let job: AudioJob = serde_json::from_slice(&data).map_err(|_| Error::Response)?;
        job.validate()
    }

    pub async fn cancel_audio(&self, id: &str) -> Result<AudioJob, Error> {
        let id = uuid::Uuid::parse_str(id).map_err(|_| Error::Input)?;
        let value = self.post(&format!("audio/jobs/{id}/cancel"), None).await?;
        let job: AudioJob = serde_json::from_value(value).map_err(|_| Error::Response)?;
        job.validate()
    }

    pub async fn stop_audio(&self) -> Result<Vec<AudioJob>, Error> {
        let jobs = self.audio_jobs().await?;
        let mut results = Vec::new();
        for job in jobs {
            if matches!(job.state.as_str(), "queued" | "playing") {
                results.push(self.cancel_audio(&job.id).await?);
            }
        }
        Ok(results)
    }

    pub async fn microphone_devices(&self) -> Result<Vec<serde_json::Value>, Error> {
        if !self.device().await?.features.contains("microphone.capture") {
            return Err(Error::Capability);
        }
        serde_json::from_slice(&self.get("microphone/devices").await?).map_err(|_| Error::Response)
    }

    pub async fn record(&self, seconds: u8, selected: Option<&str>) -> Result<Vec<u8>, Error> {
        if !(1..=30).contains(&seconds) {
            return Err(Error::Input);
        }
        let devices = self.microphone_devices().await?;
        if !devices.iter().any(|d| {
            d.get("id")
                .and_then(|id| id.as_str())
                .is_some_and(|id| selected.is_none_or(|selected| selected == id))
        }) {
            return Err(Error::Capability);
        }
        let mut payload = serde_json::json!({"seconds": seconds});
        if let Some(selected) = selected {
            payload["device"] = serde_json::json!(selected);
        }
        let mut request = self
            .http
            .post(
                self.base
                    .join("microphone/record")
                    .map_err(|_| Error::Config)?,
            )
            .timeout(Duration::from_secs(u64::from(seconds) + 15))
            .json(&payload);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(|_| Error::Unknown)?;
        let code = response.status().as_u16();
        if !matches!(code, 200 | 201 | 202 | 204) {
            return Err(Error::Status(code));
        }
        if response
            .content_length()
            .is_some_and(|n| n > RECORDING_LIMIT as u64)
        {
            return Err(Error::TooLarge);
        }
        let mut data = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| Error::Unknown)?;
            if chunk.len() > RECORDING_LIMIT.saturating_sub(data.len()) {
                return Err(Error::TooLarge);
            }
            data.extend_from_slice(&chunk);
        }
        validate_recording(&data, seconds)?;
        Ok(data)
    }

    pub async fn shell(&self, command: &str) -> Result<serde_json::Value, Error> {
        if command.is_empty() || command.chars().count() > 4096 {
            return Err(Error::Input);
        }
        if !self.allow_owner_tools {
            return Err(Error::Capability);
        }
        if !self.device().await?.features.contains("owner.tools.v1") {
            return Err(Error::Capability);
        }
        self.post_timeout(
            "owner/execute",
            Some(serde_json::json!({"command":command,"timeout":15})),
            Duration::from_secs(20),
        )
        .await
    }

    async fn owner_gate(&self) -> Result<(), Error> {
        if !self.allow_owner_tools {
            return Err(Error::Capability);
        }
        if !self.device().await?.features.contains("owner.tools.v1") {
            return Err(Error::Capability);
        }
        Ok(())
    }

    fn owner_file_path(kind: &str, name: &str) -> Result<String, Error> {
        let valid = assets::filename(name).is_ok() && matches!(kind, "scripts" | "firmware");
        if valid {
            Ok(format!("owner/files/{kind}/{name}"))
        } else {
            Err(Error::Input)
        }
    }

    pub async fn owner_files(&self) -> Result<Vec<serde_json::Value>, Error> {
        self.owner_gate().await?;
        serde_json::from_slice(&self.get("owner/files").await?).map_err(|_| Error::Response)
    }

    pub async fn owner_upload(
        &self,
        kind: &str,
        name: &str,
        data: Vec<u8>,
    ) -> Result<serde_json::Value, Error> {
        let path = Self::owner_file_path(kind, name)?;
        if data.is_empty() || data.len() > 64 * 1024 * 1024 {
            return Err(Error::Input);
        }
        self.owner_gate().await?;
        self.send(
            reqwest::Method::POST,
            &path,
            Some(Body::Bytes(data)),
            Duration::from_secs(60),
        )
        .await
    }

    pub async fn owner_delete(&self, kind: &str, name: &str) -> Result<(), Error> {
        let path = Self::owner_file_path(kind, name)?;
        self.owner_gate().await?;
        self.send(
            reqwest::Method::DELETE,
            &path,
            None,
            Duration::from_secs(10),
        )
        .await
        .map(|_| ())
    }

    pub async fn run_script(&self, name: &str, source: &str) -> Result<serde_json::Value, Error> {
        assets::filename(name).map_err(|_| Error::Input)?;
        if source.is_empty() || source.len() > 1024 * 1024 || source.contains('\0') {
            return Err(Error::Input);
        }
        self.owner_gate().await?;
        self.post_timeout(
            "owner/scripts/run",
            Some(serde_json::json!({"name": name, "source": source})),
            Duration::from_secs(35),
        )
        .await
    }

    pub async fn audio_test(&self) -> Result<serde_json::Value, Error> {
        let device = self.device().await?;
        if !device.features.contains("audio.play.aplay")
            && !device.features.contains("audio.play.mediad")
            && !device.features.contains("audio.play.android")
        {
            return Err(Error::Capability);
        }
        self.post_timeout("audio/test", None, Duration::from_secs(20))
            .await
    }

    pub async fn invoke_plugin(&self, plugin: &str) -> Result<serde_json::Value, Error> {
        if !self.allow_packages {
            return Err(Error::Capability);
        }
        if plugin.is_empty()
            || plugin.len() > 80
            || !plugin
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
        {
            return Err(Error::Input);
        }
        let entry = self
            .plugins()
            .await?
            .into_iter()
            .find(|p| p.pointer("/manifest/id").and_then(|v| v.as_str()) == Some(plugin));
        let usable = entry.is_some_and(|p| {
            p.get("enabled") == Some(&serde_json::json!(true))
                && p.get("compatible") == Some(&serde_json::json!(true))
        });
        if !usable {
            return Err(Error::Capability);
        }
        self.post(
            &format!("plugins/{plugin}/invoke"),
            Some(serde_json::json!({"args": []})),
        )
        .await?;
        Ok(serde_json::json!({"status": "accepted", "plugin": plugin}))
    }

    pub async fn owner_status(&self, phase: bool) -> Result<serde_json::Value, Error> {
        if !self.allow_owner_tools {
            return Err(Error::Capability);
        }
        let device = self.device().await?;
        if !device.features.contains("owner.tools.v1")
            || (phase && !device.features.contains("owner.speech.phase.v1"))
        {
            return Err(Error::Capability);
        }
        let path = if phase { "owner/phase" } else { "owner/system" };
        serde_json::from_slice(&self.get(path).await?).map_err(|_| Error::Response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_volume_scales_positive_and_negative_samples_toward_zero() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut output = std::io::Cursor::new(Vec::new());
        {
            let mut writer = hound::WavWriter::new(&mut output, spec).unwrap();
            for sample in [-32767i16, -101, 101, 32767] {
                writer.write_sample(sample).unwrap();
            }
            writer.finalize().unwrap();
        }
        let scaled = scale_pcm16(output.get_ref(), 30).unwrap();
        let mut reader = hound::WavReader::new(std::io::Cursor::new(scaled)).unwrap();
        assert_eq!(
            reader
                .samples::<i16>()
                .map(Result::unwrap)
                .collect::<Vec<_>>(),
            vec![-9830, -30, 30, 9830]
        );
        assert!(scale_pcm16(b"not wav", 30).is_err());
    }
}
