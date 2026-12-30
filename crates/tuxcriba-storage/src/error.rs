//! Storage-layer errors.

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error(transparent)]
    Core(#[from] tuxcriba_core::Error),

    #[error("invalid project: {0}")]
    Format(String),

    #[error("recovery failed: {0}")]
    Recovery(String),
}

pub type Result<T> = std::result::Result<T, StorageError>;
