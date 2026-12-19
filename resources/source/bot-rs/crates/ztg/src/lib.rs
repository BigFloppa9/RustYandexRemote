//! Путь в Telegram для колонки: локальный SOCKS5-мост, который сам выбирает, как дойти до дата-центра:
//! WebSocket к web.telegram.org (как tg-ws-proxy), Cloudflare-домены, запасной SOCKS5 из config.ini, свой Worker, прямое TCP.
#![forbid(unsafe_code)]

pub mod bridge;
pub mod cf;
pub mod dc;
pub mod dns;
pub mod split;
pub mod health;
pub mod obf;
pub mod socks;
pub mod tls;
pub mod ws;

pub use bridge::{Bridge, BridgeCfg};
pub use health::{Health, UpState};
