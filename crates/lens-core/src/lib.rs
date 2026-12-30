pub mod storage;
pub use storage::json::Value;
pub mod analysis;
pub mod layout;
pub mod metrics;
pub mod model;
pub mod query;

use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
    pub details: Value,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: Value::object(),
        }
    }
    pub fn report(message: impl Into<String>) -> Self {
        Self::new("invalid_report", message)
    }
    pub fn request(message: impl Into<String>) -> Self {
        Self::new("invalid_request", message)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::new("io_error", e.to_string())
    }
}
