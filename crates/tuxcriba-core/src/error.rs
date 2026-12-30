/// Unified error type shared across Tuxcriba crates.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("configuration error: {0}")]
    Config(String),

    #[error("theme error: {0}")]
    Theme(String),

    #[error("invalid document format: {0}")]
    Format(String),
}

pub type Result<T> = std::result::Result<T, Error>;
