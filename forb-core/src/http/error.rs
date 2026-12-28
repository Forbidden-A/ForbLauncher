use std::{io::ErrorKind, time::Duration};
use ureq::{Error as UreqError, Timeout as UreqTimeout};

pub(super) type NetworkResult<T> = Result<T, NetworkError>;

#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum NetworkError {
    #[error("http connections not allowed: {origin}")]
    PlainHttpRefused { origin: String },
    #[error("could not find '{origin}'")]
    HostNotFound { origin: String },
    #[error("bad uri '{origin}'")]
    BadUri { origin: String },
    #[error("connection failed: {origin}")]
    ConnectionFailed { origin: String },
    #[error("connection '{origin}' timed out")]
    Timeout {
        origin: String,
        timeout: TimeoutKind,
    },
    #[error("origin '{origin}' responded with bad status code: {status}")]
    BadStatus { origin: String, status: u16 },
    #[error("connection reset")]
    ConnectionReset { origin: String },
    #[error("'{origin}' rate-limited, retry after {retry_after:?}")]
    RateLimited {
        origin: String,
        status: u16,
        retry_after: Duration,
    },
    #[error("unknown error occurred: {0}")]
    Other(String),
}

/// Which timeout ran out.
#[derive(Debug, Clone)]
pub enum TimeoutKind {
    Connect,
    Read,
    Other,
}

impl NetworkError {
    pub(super) fn from_ureq(value: UreqError, origin: String) -> Self {
        match value {
            UreqError::BadUri(_) => Self::BadUri { origin },
            UreqError::RequireHttpsOnly(_) => Self::PlainHttpRefused { origin },
            UreqError::HostNotFound => Self::HostNotFound { origin },
            UreqError::ConnectionFailed => Self::ConnectionFailed { origin },
            UreqError::StatusCode(code) => Self::BadStatus {
                origin,
                status: code,
            },
            UreqError::Timeout(timeout) => Self::Timeout {
                origin,
                timeout: match timeout {
                    UreqTimeout::Connect => TimeoutKind::Connect,
                    UreqTimeout::PerRead => TimeoutKind::Read,
                    _ => TimeoutKind::Other,
                },
            },
            UreqError::Io(e) => match e.kind() {
                // Body read errors from next_chunk end up here.
                ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::BrokenPipe
                | ErrorKind::UnexpectedEof => Self::ConnectionReset { origin },
                ErrorKind::TimedOut => Self::Timeout {
                    origin,
                    timeout: TimeoutKind::Read,
                },
                _ => Self::Other(e.to_string()),
            },
            other => Self::Other(other.to_string()),
        }
    }
}
