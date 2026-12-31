//! HTTP requests, which all go through one client.

mod error;
#[cfg(test)]
mod fake_server;
mod network;
pub use error::{NetworkError, TimeoutKind};
#[cfg(test)]
pub(crate) use fake_server::FakeServer;
pub(crate) use network::{
    ApiBody, ApiRequest, ApiResponse, CURSEFORGE_HEADER, Network, NetworkBody, NetworkResponse,
    host_of,
};
