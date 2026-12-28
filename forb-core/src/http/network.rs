use crate::{
    ForbError, ForbResult, NetworkSettings,
    download::MAX_DOWNLOADS,
    http::{NetworkError, error::NetworkResult},
};
use serde::de::DeserializeOwned;
use std::{
    fmt,
    io::Read,
    time::{Duration, SystemTime},
};
use ureq::{
    config::Config,
    http::{Response, Uri},
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
};

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(10);
const USER_AGENT: &str = concat!("forbidden-a/forb-launcher/", env!("CARGO_PKG_VERSION"));

/// The HTTP client every request goes through.
#[derive(Debug)]
pub(crate) struct Network {
    agent: ureq::Agent,
}

/// ureq's resolver (with `Io` as `HostNotFound`).
#[derive(Debug, Default)]
struct LookupResolver(DefaultResolver);

impl Resolver for LookupResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        self.0
            .resolve(uri, config, timeout)
            .map_err(|error| match error {
                ureq::Error::Io(_) => ureq::Error::HostNotFound,
                other => other,
            })
    }
}

/// Reads `Retry-After` as seconds or an HTTP date.
fn try_parse_retry(value: &str) -> Option<Duration> {
    let value = value.trim();

    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }

    if let Ok(parsed) = httpdate::parse_http_date(value) {
        return Some(
            parsed
                .duration_since(SystemTime::now())
                .unwrap_or(Duration::ZERO),
        );
    }

    None
}

impl Network {
    pub(crate) fn new(settings: &NetworkSettings) -> Self {
        Self::with(true, settings)
    }

    /// Can talk to a server on this computer without encryption.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self::with(false, &NetworkSettings::default())
    }

    fn with(https_only: bool, settings: &NetworkSettings) -> Self {
        let connections = settings.downloads.map_or(MAX_DOWNLOADS, |it| it as usize);
        let proxy = settings.proxy.as_ref();
        // Checked when the settings were read.
        let proxy = proxy.and_then(|it| ureq::Proxy::new(it).ok());
        let agent_config = ureq::Agent::config_builder()
            .https_only(https_only)
            .timeout_connect(Some(CONNECTION_TIMEOUT))
            .timeout_per_read(Some(READ_TIMEOUT))
            .timeout_resolve(Some(RESOLVE_TIMEOUT))
            .max_idle_connections_per_host(connections)
            .max_idle_connections(connections * 2)
            .proxy(proxy.or_else(ureq::Proxy::try_from_env))
            .user_agent(USER_AGENT)
            .http_status_as_error(false) // I check the status myself.
            .build();
        Self {
            agent: ureq::Agent::with_parts(
                agent_config,
                DefaultConnector::default(),
                LookupResolver::default(),
            ),
        }
    }

    /// Sends a GET that fails with any status other than 2xx, except for a 304 as
    /// `NotModified` if there's an `etag`.
    pub(crate) async fn get(
        &self,
        origin: String,
        etag: Option<String>,
    ) -> ForbResult<NetworkResponse> {
        let agent = self.agent.clone();
        let send = move || {
            let mut request = agent.get(&origin);
            if let Some(etag) = &etag {
                request = request.header("If-None-Match", etag);
            }
            let response = request.call();

            match response {
                Ok(response) if etag.is_some() && response.status().as_u16() == 304 => {
                    Ok(NetworkResponse::NotModified)
                }
                Ok(response)
                    if let status @ (429 | 503) = response.status().as_u16()
                        && let Some(header) = response.headers().get("Retry-After")
                        && let Ok(value) = header.to_str()
                        && let Some(retry_after) = try_parse_retry(value) =>
                {
                    Err(ForbError::from(NetworkError::RateLimited {
                        origin,
                        status,
                        retry_after,
                    }))
                }
                Ok(response) if !response.status().is_success() => {
                    Err(ForbError::from(NetworkError::BadStatus {
                        origin,
                        status: response.status().as_u16(),
                    }))
                }
                Ok(response) => Ok(NetworkResponse::Body(NetworkBody::from_response(
                    response, origin,
                ))),
                Err(error) => Err(ForbError::from(NetworkError::from_ureq(error, origin))),
            }
        };

        blocking::unblock(send).await
    }

    /// Sends `request` to an API and reads the whole answer, whatever its status is.
    pub(crate) async fn call(&self, request: ApiRequest) -> ForbResult<ApiResponse> {
        let agent = self.agent.clone();
        let send = move || {
            let origin = request.origin.clone();
            send_api_request(&agent, request)
                .map_err(|error| ForbError::from(NetworkError::from_ureq(error, origin)))
        };

        blocking::unblock(send).await
    }

    /// Asks an API that doesn't care who's asking, failing with any status other than 2xx.
    pub(crate) async fn ask(&self, origin: impl Into<String>, body: ApiBody) -> ForbResult<String> {
        let origin = origin.into();
        let request = ApiRequest {
            origin: origin.clone(),
            headers: Vec::new(),
            body,
        };
        let answer = self.call(request).await?;
        match answer.status {
            200..300 => Ok(answer.body),
            status => Err(NetworkError::BadStatus { origin, status }.into()),
        }
    }

    /// Like `ask`, for an answer in JSON.
    pub(crate) async fn ask_json<T: DeserializeOwned>(
        &self,
        origin: impl Into<String>,
        body: ApiBody,
    ) -> ForbResult<T> {
        Ok(serde_json::from_str(&self.ask(origin, body).await?)?)
    }
}

/// The list of a big modpack has a few MB.
const MAX_ANSWER: u64 = 64 * 1024 * 1024;

/// What an API call sends.
pub(crate) enum ApiBody {
    /// Makes the call a GET, unlike the ones without a hint.
    None,
    Form(Vec<(&'static str, String)>),
    Json(serde_json::Value),
    /// A form with one file: its field, its name and what's in it.
    Files {
        fields: Vec<(&'static str, String)>,
        file: (&'static str, String, Vec<u8>),
    },
    /// Like `Json`, but makes the call a PUT.
    Put(serde_json::Value),
    /// Makes the call a DELETE.
    Delete,
}

/// A call to an API, without `Debug` since it usually holds a secret.
pub(crate) struct ApiRequest {
    pub(crate) origin: String,
    pub(crate) headers: Vec<(&'static str, String)>,
    pub(crate) body: ApiBody,
}

/// An API's answer, without `Debug` too.
pub(crate) struct ApiResponse {
    pub(crate) status: u16,
    pub(crate) body: String,
}

/// A form with a file, and its type with what's between the fields.
fn multipart(
    fields: &[(&str, String)],
    (field, name, bytes): &(&str, String, Vec<u8>),
) -> (String, Vec<u8>) {
    let boundary = format!("forb-{:016x}{:016x}", fastrand::u64(..), fastrand::u64(..));
    let mut body = Vec::new();
    for (field, value) in fields {
        let head = format!("Content-Disposition: form-data; name=\"{field}\"");
        body.extend(format!("--{boundary}\r\n{head}\r\n\r\n{value}\r\n").bytes());
    }
    let name = name.replace(['"', '\r', '\n'], "_");
    let head = format!("Content-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"");
    let kind = "Content-Type: image/png";
    body.extend(format!("--{boundary}\r\n{head}\r\n{kind}\r\n\r\n").bytes());
    body.extend(bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

fn send_api_request(agent: &ureq::Agent, request: ApiRequest) -> Result<ApiResponse, ureq::Error> {
    let ApiRequest {
        origin,
        headers,
        body,
    } = request;
    let mut response = match body {
        ApiBody::None => with_headers(agent.get(&origin), headers).call()?,
        ApiBody::Delete => with_headers(agent.delete(&origin), headers).call()?,
        ApiBody::Form(fields) => with_headers(agent.post(&origin), headers).send_form(fields)?,
        ApiBody::Json(json) => with_headers(agent.post(&origin), headers)
            .header("Content-Type", "application/json")
            .send(json.to_string())?,
        ApiBody::Put(json) => with_headers(agent.put(&origin), headers)
            .header("Content-Type", "application/json")
            .send(json.to_string())?,
        ApiBody::Files { fields, file } => {
            let (kind, body) = multipart(&fields, &file);
            with_headers(agent.post(&origin), headers)
                .header("Content-Type", kind)
                .send(body.as_slice())?
        }
    };

    let body = response.body_mut().with_config().limit(MAX_ANSWER);
    Ok(ApiResponse {
        body: body.read_to_string()?,
        status: response.status().as_u16(),
    })
}

fn with_headers<B>(
    request: ureq::RequestBuilder<B>,
    headers: Vec<(&'static str, String)>,
) -> ureq::RequestBuilder<B> {
    let request = request.header("Accept", "application/json");
    headers.into_iter().fold(request, |request, (name, value)| {
        request.header(name, value)
    })
}

/// Who answers `origin`, e.g., "cdn.modrinth.com", empty if it isn't an address.
pub(crate) fn host_of(origin: &str) -> String {
    let uri = origin.parse::<Uri>().ok();
    let host = uri.as_ref().and_then(Uri::host);
    host.unwrap_or_default().to_ascii_lowercase()
}

/// What a GET got back.
#[derive(Debug)]
pub(crate) enum NetworkResponse {
    NotModified,
    Body(NetworkBody),
}

/// A response body read in chunks.
pub(crate) struct NetworkBody {
    pub(crate) length: Option<u64>,
    pub(crate) etag: Option<String>,
    origin: String,
    reader: Option<ureq::BodyReader<'static>>,
}

impl fmt::Debug for NetworkBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetworkBody")
            .field("length", &self.length)
            .field("etag", &self.etag)
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

impl NetworkBody {
    /// Up to the next 64 KiB of the body, or `None` at the end.
    pub(crate) async fn next_chunk(&mut self) -> NetworkResult<Option<Vec<u8>>> {
        let Some(reader) = self.reader.take() else {
            return Ok(None);
        };
        let mut bytes: Vec<u8> = Vec::with_capacity(64 * 1024);
        let read = move || {
            let mut limited = reader.take(bytes.capacity() as u64);
            let result = limited
                .read_to_end(&mut bytes)
                .map(|size| (size > 0).then_some(bytes));
            (limited, result)
        };

        let (limited, result) = blocking::unblock(read).await;

        let bytes = result.map_err(|e| {
            let e: ureq::Error = e.into();
            NetworkError::from_ureq(e, self.origin.clone())
        })?;

        let _ = self.reader.insert(limited.into_inner());

        Ok(bytes)
    }

    fn from_response(response: Response<ureq::Body>, origin: String) -> Self {
        let length = response.body().content_length();
        let etag = response
            .headers()
            .get("ETag")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let reader = Some(response.into_body().into_reader());
        Self {
            length,
            etag,
            origin,
            reader,
        }
    }
}

#[cfg(test)]
mod test_network {
    use std::assert_matches;

    use futures::executor::block_on;

    use crate::{ForbError, NetworkError, http::Network};

    #[test]
    fn unknown_host_is_host_not_found() {
        let result = block_on(Network::for_tests().get("https://forb.invalid/".into(), None));
        assert_matches!(
            result,
            Err(ForbError::Network(NetworkError::HostNotFound { .. }))
        );
    }
}
