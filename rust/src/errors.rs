//! User-facing failures. Messages never contain tokens, URLs or request bodies.
use crate::{assets::AssetError, audio::AudioError, store::StoreError, Error};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BotError {
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Unavailable(String),
    /// The device did not answer; a mutating request may or may not have taken effect.
    #[error("{0}")]
    Transport(String),
    #[error("Внутренняя ошибка; результат действия неизвестен")]
    Internal,
}

impl BotError {
    pub fn invalid(message: &str) -> Self {
        Self::Invalid(message.to_owned())
    }
    pub fn unavailable(message: &str) -> Self {
        Self::Unavailable(message.to_owned())
    }
    pub fn forbidden(message: &str) -> Self {
        Self::Forbidden(message.to_owned())
    }
}

impl From<Error> for BotError {
    fn from(error: Error) -> Self {
        match error {
            Error::Config => Self::Invalid("Некорректная конфигурация станции".into()),
            Error::Transport => {
                Self::Transport("Нет ответа LUNA; проверьте runtime и защищённый туннель".into())
            }
            Error::Unknown => {
                Self::Transport("Связь с LUNA прервалась; результат действия неизвестен".into())
            }
            Error::Status(code) => {
                Self::Unavailable(format!("LUNA отклонила операцию (HTTP {code})"))
            }
            Error::TooLarge => Self::Transport("Ответ LUNA превышает допустимый размер".into()),
            Error::Response => Self::Transport("LUNA вернула некорректный ответ".into()),
            Error::Model => Self::Unavailable(
                "Модель LUNA не совпадает с expected_model; управление заблокировано".into(),
            ),
            Error::Capability => Self::Unavailable(
                "Станция не объявляет нужную возможность или она выключена владельцем".into(),
            ),
            Error::Input => Self::Invalid("Некорректное значение или формат".into()),
        }
    }
}

impl From<StoreError> for BotError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Forbidden => Self::Forbidden("Недостаточно прав".into()),
            StoreError::Invalid => Self::Invalid("Некорректный запрос".into()),
            StoreError::Version => Self::Invalid("База создана более новой версией бота".into()),
            StoreError::Database(_) => Self::Internal,
        }
    }
}

impl From<AssetError> for BotError {
    fn from(error: AssetError) -> Self {
        match error {
            AssetError::Invalid(message) => Self::Invalid(message.to_owned()),
            AssetError::Io(_) => Self::Internal,
        }
    }
}

impl From<AudioError> for BotError {
    fn from(error: AudioError) -> Self {
        match error {
            AudioError::Unavailable => Self::Unavailable(
                "На хосте не установлен нужный аудио-конвертер (ffmpeg / espeak-ng)".into(),
            ),
            AudioError::Invalid => Self::Invalid("Не удалось обработать файл или текст".into()),
            AudioError::Failed => Self::Invalid("Не удалось обработать файл или текст".into()),
        }
    }
}

pub type BotResult<T> = Result<T, BotError>;
