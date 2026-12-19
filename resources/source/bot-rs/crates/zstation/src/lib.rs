//! Управление колонкой: запуск sh-команд, оформление вывода для чата, системные сведения, звуки, подсветка.
#![forbid(unsafe_code)]

pub mod alice;
pub mod audio;
pub mod clock;
pub mod display;
pub mod hardware;
pub mod playback;
pub mod record;
pub mod shell;
pub mod system;
pub mod target;
pub mod terminal;

#[cfg(test)]
mod tests;
