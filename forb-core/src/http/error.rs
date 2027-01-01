//! What can go wrong with a request.

use std::{io::ErrorKind, time::Duration};
use ureq::{Error as UreqError, Timeout as UreqTimeout};

pub(super) type NetworkResult<T> = Result<T, NetworkError>;

/// Why a request failed, with the address that it went to.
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
    /// The server says when to ask again, which a broken one can do too.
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
    /// Turns the error of the HTTP library into one of Forb's.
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
                ErrorKind::ConnectionRefused
                | ErrorKind::HostUnreachable
                | ErrorKind::NetworkUnreachable
                | ErrorKind::NetworkDown => Self::ConnectionFailed { origin },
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

#[cfg(test)]
mod test_error {
    use std::{
        io::{Error, ErrorKind},
        net::TcpListener,
    };

    use super::NetworkError;

    #[test]
    fn without_a_network_the_connection_failed() {
        for kind in [
            ErrorKind::ConnectionRefused,
            ErrorKind::HostUnreachable,
            ErrorKind::NetworkUnreachable,
            ErrorKind::NetworkDown,
        ] {
            let error = NetworkError::from_ureq(Error::from(kind).into(), "a".into());
            let has_failed = matches!(error, NetworkError::ConnectionFailed { .. });
            assert!(has_failed, "{kind:?}: {error:?}");
        }
    }

    #[test]
    fn refused_connections_failed() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let error = ureq::get(&origin).call().unwrap_err();
        let error = NetworkError::from_ureq(error, origin);
        assert!(
            matches!(error, NetworkError::ConnectionFailed { .. }),
            "{error:?}"
        );
    }
}
