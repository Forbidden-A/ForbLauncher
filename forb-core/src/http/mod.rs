mod error;
#[cfg(test)]
mod fake_server;
mod network;
pub use error::{NetworkError, TimeoutKind};
#[cfg(test)]
pub(crate) use fake_server::FakeServer;
pub(crate) use network::{ApiBody, ApiRequest, ApiResponse, Network, NetworkResponse, host_of};
