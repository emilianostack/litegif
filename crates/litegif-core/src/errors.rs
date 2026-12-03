use thiserror::Error;

/// Domain error with a translatable i18n message key.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{code}: {details}")]
pub struct LiteGifError {
    pub code: &'static str,
    pub details: String,
}

impl LiteGifError {
    pub fn new(code: &'static str, details: impl Into<String>) -> Self {
        Self {
            code,
            details: details.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        self.code
    }
}

pub type Result<T> = std::result::Result<T, LiteGifError>;
