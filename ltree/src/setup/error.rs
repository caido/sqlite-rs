use sqlite_ffi::SqliteError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SetupError {
    #[error(transparent)]
    Sqlite(#[from] SqliteError),

    #[error("invalid setup config: {0}")]
    InvalidConfig(String),
}
