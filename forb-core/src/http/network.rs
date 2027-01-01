//! The HTTP client, with the player's proxy, user agent and keys.

use crate::{
    ApiKey, ForbError, ForbResult, NetworkSettings,
    download::MAX_DOWNLOADS,
    http::{
        ApiBody, ApiRequest, ApiResponse, CURSEFORGE_HEADER, NetworkError, api::send_api_request,
        error::NetworkResult,
    },
};
use serde::de::DeserializeOwned;
use std::{
    fmt,
    io::Read,
    sync::{PoisonError, RwLock},
    time::{Duration, SystemTime},
};
use ureq::{
    RequestBuilder,
    config::Config,
    http::{Response, StatusCode, Uri},
    typestate::WithoutBody,
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
};
use url::Url;

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(10);

/// The HTTP client every request goes through.
#[derive(Debug)]
pub(crate) struct Network {
    agent: ureq::Agent,
    /// The current ones, though the agent keeps the proxy and the number of connections that it
    /// started with.
    settings: RwLock<NetworkSettings>,
}

/// A key for CurseForge that every copy of Forb brings along, if whoever built it has one.
const BUILT_IN_KEY: Option<&str> = option_env!("FORB_CURSEFORGE_KEY");

/// Where the key for CurseForge may go, with every host below these.
const CURSEFORGE_HOSTS: [&str; 2] = ["curseforge.com", "forgecdn.net"];

/// Whether `origin` belongs to CurseForge and is encrypted, so that the key may go there.
fn is_curseforge(origin: &str) -> bool {
    let host = host_of(origin);
    let is_at = |domain: &str| {
        let rest = host.strip_suffix(domain);
        rest.is_some_and(|it| it.is_empty() || it.ends_with('.'))
    };
    origin.starts_with("https://") && CURSEFORGE_HOSTS.into_iter().any(is_at)
}

/// ureq's resolver, which looks up the address of a host, with a clearer error.
#[derive(Debug, Default)]
struct LookupResolver(DefaultResolver);

impl Resolver for LookupResolver {
    /// Looks up a host, failing with `HostNotFound` where ureq only has an I/O error.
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

/// What Forb calls itself, which the player can change in `settings`.
fn user_agent(settings: &NetworkSettings) -> &str {
    let chosen = settings.user_agent.as_deref();
    chosen.unwrap_or(NetworkSettings::USER_AGENT)
}

/// How long to wait by the value of a `Retry-After`, which has seconds or a date.
fn parse_retry_after(value: &str) -> Option<Duration> {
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
    /// A client with the player's settings, which refuses addresses without encryption.
    pub(crate) fn new(settings: &NetworkSettings) -> Self {
        Self::with_https_only(true, settings)
    }

    /// A client that can talk to a server on this computer without encryption.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self::with_https_only(false, &NetworkSettings::default())
    }

    /// A client that allows addresses without encryption only if `https_only` is off.
    fn with_https_only(https_only: bool, settings: &NetworkSettings) -> Self {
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
            .user_agent(user_agent(settings)) // For the proxy, as requests bring their own.
            .http_status_as_error(false) // Checked in `sort_response` or by the caller.
            .build();
        Self {
            agent: ureq::Agent::with_parts(
                agent_config,
                DefaultConnector::default(),
                LookupResolver::default(),
            ),
            settings: RwLock::new(settings.clone()),
        }
    }

    /// Uses what changed in `settings` from now on, except for the proxy and the downloads.
    pub(crate) fn use_settings(&self, settings: &NetworkSettings) {
        let current = self.settings.write();
        *current.unwrap_or_else(PoisonError::into_inner) = settings.clone();
    }

    /// The settings that are used now.
    pub(crate) fn settings(&self) -> NetworkSettings {
        let current = self.settings.read();
        current.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The player's key for CurseForge, or the built-in one.
    pub(crate) fn curseforge_key(&self) -> Option<ApiKey> {
        let players_key = self.settings().curseforge_key;
        players_key.or_else(|| ApiKey::new(BUILT_IN_KEY?))
    }

    /// Sends a GET that fails with any status other than 2xx, except for a 304 as
    /// `NotModified` if there's an `etag`, with the key for CurseForge if it goes there.
    pub(crate) async fn get(
        &self,
        origin: String,
        etag: Option<String>,
    ) -> ForbResult<NetworkResponse> {
        let agent = self.agent.clone();
        let key = self.curseforge_key().filter(|_| is_curseforge(&origin));
        let user_agent = user_agent(&self.settings()).to_owned();
        let send = move || -> ForbResult<_> {
            let request = |address: &str| {
                let request = agent.get(address).header("User-Agent", &user_agent);
                match &etag {
                    Some(etag) => request.header("If-None-Match", etag),
                    None => request,
                }
            };
            let sent = match &key {
                Some(key) => call_with_key(&origin, key, request, is_curseforge),
                None => request(&origin).call(),
            };

            let response = sent.map_err(|error| NetworkError::from_ureq(error, origin.clone()))?;
            Ok(sort_response(response, origin, etag.is_some())?)
        };

        blocking::unblock(send).await
    }

    /// Sends `request` to an API and reads the whole answer, whatever its status is.
    pub(crate) async fn call(&self, mut request: ApiRequest) -> ForbResult<ApiResponse> {
        let agent = self.agent.clone();
        let user_agent = user_agent(&self.settings()).to_owned();
        request.headers.push(("User-Agent", user_agent));
        let send = move || {
            let origin = request.origin.clone();
            send_api_request(&agent, request)
                .map_err(|error| ForbError::from(NetworkError::from_ureq(error, origin)))
        };

        blocking::unblock(send).await
    }

    /// Asks an API that needs no headers, e.g., for a key or an account, failing with any status
    /// other than 2xx.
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

/// What the `response` to a GET means, where a 304 is only fine if the request `had_etag`.
fn sort_response(
    response: Response<ureq::Body>,
    origin: String,
    had_etag: bool,
) -> NetworkResult<NetworkResponse> {
    let status = response.status();
    if had_etag && status == StatusCode::NOT_MODIFIED {
        return Ok(NetworkResponse::NotModified);
    }
    if status.is_success() {
        let body = NetworkBody::from_response(response, origin);
        return Ok(NetworkResponse::Body(body));
    }

    let status = status.as_u16();
    if matches!(status, 429 | 503)
        && let Some(header) = response.headers().get("Retry-After")
        && let Ok(value) = header.to_str()
        && let Some(retry_after) = parse_retry_after(value)
    {
        return Err(NetworkError::RateLimited {
            origin,
            status,
            retry_after,
        });
    }
    Err(NetworkError::BadStatus { origin, status })
}

/// Sends a GET and follows its redirects, with the key only for addresses where it `may_go`,
/// as ureq would send it anywhere, blocking.
fn call_with_key(
    origin: &str,
    key: &ApiKey,
    request: impl Fn(&str) -> RequestBuilder<WithoutBody>,
    may_go: impl Fn(&str) -> bool,
) -> Result<Response<ureq::Body>, ureq::Error> {
    const MAX_REDIRECTS: usize = 10;

    let mut address = origin.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        if !may_go(&address) {
            return request(&address).call();
        }
        let request = request(&address).header(CURSEFORGE_HEADER, key.expose());
        let response = request.config().max_redirects(0).build().call()?;
        let location = response.headers().get("Location");
        let Some(location) = location.filter(|_| response.status().is_redirection()) else {
            return Ok(response);
        };
        // It can be relative to the last address.
        let location = location.to_str().ok();
        let next = location.and_then(|it| Url::parse(&address).ok()?.join(it).ok());
        address = next.ok_or(ureq::Error::RedirectFailed)?.into();
    }
    Err(ureq::Error::TooManyRedirects)
}

/// Who answers `origin`, e.g., "cdn.modrinth.com", empty if it isn't an address.
pub(crate) fn host_of(origin: &str) -> String {
    let uri = origin.parse::<Uri>().ok();
    let host = uri.as_ref().and_then(Uri::host);
    host.unwrap_or_default().to_ascii_lowercase()
}

/// What the server said to a GET.
#[derive(Debug)]
pub(crate) enum NetworkResponse {
    /// The file with the etag that was sent is still current.
    NotModified,
    Body(NetworkBody),
}

/// A response body read in chunks.
pub(crate) struct NetworkBody {
    /// How many bytes it has, if the server said so.
    pub(crate) length: Option<u64>,
    /// The server's name for this version of the file.
    pub(crate) etag: Option<String>,
    /// The address it comes from, for errors.
    origin: String,
    /// Missing while a chunk is being read, and after that failed.
    reader: Option<ureq::BodyReader<'static>>,
}

impl fmt::Debug for NetworkBody {
    /// Leaves out the reader, which has nothing to print.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetworkBody")
            .field("length", &self.length)
            .field("etag", &self.etag)
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

impl NetworkBody {
    /// Up to the next 64 KiB of the body, or `None` at the end and after an error.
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

        self.reader = Some(limited.into_inner());

        Ok(bytes)
    }

    /// The body of `response`, which wasn't read yet.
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
    use std::{
        assert_matches,
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    use futures::executor::block_on;

    use super::{call_with_key, is_curseforge};
    use crate::{
        ApiKey, ForbError, NetworkError, NetworkSettings,
        http::{ApiBody, Network},
    };

    #[test]
    fn every_request_says_who_asks() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let names = thread::spawn(move || {
            let name = |_| {
                let (mut stream, _) = listener.accept().unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let head = lines.map(Result::unwrap).take_while(|it| !it.is_empty());
                let names = head.filter_map(|it| {
                    let (header, value) = it.split_once(": ")?;
                    let is_name = header.eq_ignore_ascii_case("user-agent");
                    is_name.then(|| value.to_owned())
                });
                let names: Vec<_> = names.collect();
                let answer = "HTTP/1.1 200 X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
                stream.write_all(answer.as_bytes()).unwrap();
                names.join(", ")
            };
            [0; 3].map(name)
        });

        let network = Network::for_tests();
        block_on(network.get(url.clone(), None)).unwrap();
        network.use_settings(&NetworkSettings {
            user_agent: Some("someone/else 1.0".into()),
            ..NetworkSettings::default()
        });
        block_on(network.get(url.clone(), None)).unwrap();
        block_on(network.ask(url, ApiBody::None)).unwrap();
        let own = "someone/else 1.0";
        let expected = [NetworkSettings::USER_AGENT, own, own];
        assert_eq!(names.join().unwrap(), expected);
    }

    #[test]
    fn the_key_stays_with_curseforge() {
        let serve = |answers: Vec<String>| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let got_key = thread::spawn(move || {
                let got_key = answers.into_iter().map(|answer| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    let mut head = lines.map(Result::unwrap).take_while(|it| !it.is_empty());
                    let got_key = head.by_ref().any(|it| it == "x-api-key: secret");
                    head.for_each(drop);
                    let end = "Content-Length: 0\r\nConnection: close\r\n\r\n";
                    write!(stream, "HTTP/1.1 {answer}{end}").unwrap();
                    got_key
                });
                got_key.collect::<Vec<_>>()
            });
            (url, got_key)
        };
        let to = |address: &str| format!("302 Found\r\nLocation: {address}\r\n");
        let ok = || "200 OK\r\n".to_owned();

        let (elsewhere, others) = serve(vec![ok()]);
        let (theirs, own) = serve(vec![to("/b"), to(&elsewhere)]);
        let agent = Network::for_tests().agent;
        let key = ApiKey::new("secret").unwrap();
        let may_go = |it: &str| it.starts_with(&theirs);
        let response = call_with_key(&theirs, &key, |it| agent.get(it), may_go);
        assert_eq!(response.unwrap().status(), 200);
        assert_eq!(own.join().unwrap(), [true, true]);
        assert_eq!(others.join().unwrap(), [false]);
    }

    #[test]
    fn unknown_host_is_host_not_found() {
        let result = block_on(Network::for_tests().get("https://forb.invalid/".into(), None));
        assert_matches!(
            result,
            Err(ForbError::Network(NetworkError::HostNotFound { .. }))
        );
    }

    #[test]
    fn only_curseforge_gets_its_key() {
        for (origin, expected) in [
            ("https://api.curseforge.com/v1/mods/1", true),
            ("https://edge.forgecdn.net/files/1/2/a.jar", true),
            ("http://edge.forgecdn.net/files/1/2/a.jar", false),
            ("https://api.modrinth.com/v2", false),
            ("https://notforgecdn.net/a", false),
            ("https://edge.forgecdn.net.example.com/a", false),
            ("https://example.com/?x=edge.forgecdn.net", false),
            ("https://edge.forgecdn.net@example.com/a", false),
        ] {
            assert_eq!(is_curseforge(origin), expected, "{origin}");
        }
    }
}
