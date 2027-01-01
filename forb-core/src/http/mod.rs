//! HTTP requests, which all go through one client.

mod api;
mod error;
#[cfg(test)]
mod fake_server;
mod network;

pub(crate) use api::{ApiBody, ApiRequest, ApiResponse, CURSEFORGE_HEADER};
pub use error::{NetworkError, TimeoutKind};
#[cfg(test)]
pub(crate) use fake_server::FakeServer;
pub(crate) use network::{Network, NetworkBody, NetworkResponse, host_of};
