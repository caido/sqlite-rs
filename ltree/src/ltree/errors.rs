use thiserror::Error;

#[derive(Debug, Error)]
pub enum LtreeError {
    #[error("invalid label: {0}")]
    InvalidLabel(String),

    #[error("label is too long ({0} bytes; maximum is 1000)")]
    LabelTooLong(usize),

    #[error("too many labels ({0}; maximum is 65535)")]
    TooManyLabels(usize),
}
