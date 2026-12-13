//! Configuration parsing. Secrets are referenced by environment variable names only.
use crate::Luna;
use serde::Deserialize;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("cannot read configuration")]
    Read,
    #[error("invalid configuration")]
    Invalid,
}

fn token_env() -> String {
    "TELEGRAM_BOT_TOKEN".into()
}
fn state_dir() -> PathBuf {
    "state".into()
}
fn rate() -> f64 {
    1.0
}
fn audit_days() -> u16 {
    30
}
fn timezone() -> String {
    "UTC".into()
}

#[derive(Deserialize)]
pub struct Config {
    pub bot: BotConfig,
    pub stations: Vec<StationConfig>,
}

#[derive(Deserialize)]
pub struct BotConfig {
    pub owner_id: i64,
    #[serde(default = "token_env")]
    pub token_env: String,
    #[serde(default = "state_dir")]
    pub state_dir: PathBuf,
    #[serde(default = "rate")]
    pub rate_seconds: f64,
    #[serde(default = "audit_days")]
    pub audit_days: u16,
    #[serde(default)]
    pub telegram_proxy_env: String,
    #[serde(default)]
    pub legacy_history_dir: Option<PathBuf>,
    #[serde(default = "timezone")]
    pub timezone: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StationConfig {
    pub id: String,
    pub label: String,
    pub url: String,
    pub expected_model: String,
    #[serde(default)]
    pub token_env: String,
    #[serde(default)]
    pub allow_packages: bool,
    #[serde(default)]
    pub allow_owner_tools: bool,
    #[serde(default)]
    pub camera_input: String,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let content = std::fs::read_to_string(path).map_err(|_| ConfigError::Read)?;
        let mut config: Self = toml::from_str(&content).map_err(|_| ConfigError::Invalid)?;
        config.validate()?;
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        config.bot.state_dir = base.join(&config.bot.state_dir);
        if let Some(legacy) = &config.bot.legacy_history_dir {
            config.bot.legacy_history_dir = Some(base.join(legacy));
        }
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.bot.owner_id <= 0
            || self.stations.is_empty()
            || !(0.1..=60.0).contains(&self.bot.rate_seconds)
            || !(1..=365).contains(&self.bot.audit_days)
            || self.bot.timezone.parse::<chrono_tz::Tz>().is_err()
            || self.bot.token_env.is_empty()
        {
            return Err(ConfigError::Invalid);
        }
        let mut ids = HashSet::new();
        for station in &self.stations {
            if station.id.is_empty()
                || station.id.len() > 24
                || !station
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-')
                || !ids.insert(&station.id)
                || station.label.is_empty()
                || station.label.chars().count() > 64
                || station.label.chars().any(|c| (c as u32) < 32)
                || Luna::new(
                    &station.url,
                    &station.expected_model,
                    if station.token_env.is_empty() {
                        None
                    } else {
                        Some("validation-placeholder".into())
                    },
                )
                .is_err()
            {
                return Err(ConfigError::Invalid);
            }
        }
        Ok(())
    }

    pub fn telegram_proxy(&self) -> Result<Option<String>, ConfigError> {
        if self.bot.telegram_proxy_env.is_empty() {
            return Ok(None);
        }
        let proxy =
            std::env::var(&self.bot.telegram_proxy_env).map_err(|_| ConfigError::Invalid)?;
        let parsed = url::Url::parse(&proxy).map_err(|_| ConfigError::Invalid)?;
        if !matches!(parsed.scheme(), "http" | "socks5") || parsed.host_str().is_none() {
            return Err(ConfigError::Invalid);
        }
        Ok(Some(proxy))
    }

    pub fn telegram_token(&self) -> Result<String, ConfigError> {
        let token = std::env::var(&self.bot.token_env).map_err(|_| ConfigError::Invalid)?;
        let (prefix, suffix) = token.split_once(':').ok_or(ConfigError::Invalid)?;
        if !(5..=15).contains(&prefix.len())
            || !prefix.bytes().all(|c| c.is_ascii_digit())
            || suffix.len() < 20
            || !suffix
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return Err(ConfigError::Invalid);
        }
        Ok(token)
    }
}
