use thiserror::Error;

#[derive(Debug, Error)]
pub enum LqueryError {
    #[error("elements can't be empty)")]
    EmptyElement,
}
