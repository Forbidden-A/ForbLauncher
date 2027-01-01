//! Where the server behind an address is.

use std::{io, net::IpAddr};

use forb_blackmagic::dns;
use tracing::warn;

/// Where servers are if their address doesn't say it.
pub(crate) const DEFAULT_PORT: u16 = 25565;
/// The type of a DNS record that says where a service is.
#[cfg(any(unix, test))]
const SRV: u16 = 33;

/// The host and port in an address, e.g., "a.net:1234" or "[::1]:1234".
pub(crate) fn host_and_port(address: &str) -> (&str, Option<u16>) {
    let address = address.trim();
    match address.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') || host.ends_with(']') => {
            (host, port.parse().ok())
        }
        _ => (address, None),
    }
}

/// The host and port to connect to for `address`, whose name can lead to another one like in the
/// game, blocking.
pub(super) fn resolve(address: &str) -> (String, u16) {
    let (host, port) = host_and_port(address);
    let host = host.trim_matches(['[', ']']).to_owned();
    if let Some(port) = port {
        return (host, port);
    }
    let is_name = host.parse::<IpAddr>().is_err();
    let service = if is_name { service(&host) } else { None };
    service.unwrap_or((host, DEFAULT_PORT))
}

/// Where the DNS says that the Minecraft server of the name `host` is (an SRV record), blocking.
pub(super) fn service(host: &str) -> Option<(String, u16)> {
    match first_service(&format!("_minecraft._tcp.{host}")) {
        Ok(found) => found,
        // Most servers have none.
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            warn!("can't ask the DNS about '{host}': {error}");
            None
        }
    }
}

/// The first host and port that DNS lists for a service, blocking.
#[cfg(windows)]
fn first_service(name: &str) -> io::Result<Option<(String, u16)>> {
    let first = dns::services(name)?.into_iter().next();
    let first = first.map(|(host, port)| (host.trim_end_matches('.').to_owned(), port));
    Ok(first.filter(|(host, _)| !host.is_empty()))
}

/// The first host and port that DNS lists for a service, blocking.
#[cfg(unix)]
fn first_service(name: &str) -> io::Result<Option<(String, u16)>> {
    Ok(service_in(&dns::answer(name, SRV)?))
}

/// The host and port of the first service in a DNS answer: <https://www.rfc-editor.org/rfc/rfc1035#section-4>.
#[cfg(any(unix, test))]
fn service_in(answer: &[u8]) -> Option<(String, u16)> {
    let number = |at: usize| Some(u16::from_be_bytes([*answer.get(at)?, *answer.get(at + 1)?]));
    let mut at = 12;
    for _ in 0..number(4)? {
        // The question, with its type and class.
        at = name_at(answer, at)?.1 + 4;
    }
    for _ in 0..number(6)? {
        at = name_at(answer, at)?.1;
        let (kind, length) = (number(at)?, usize::from(number(at + 8)?));
        let data = at + 10;
        if kind == SRV {
            let port = number(data + 4)?;
            let (target, _) = name_at(answer, data + 6)?;
            return Some((target, port));
        }
        at = data + length;
    }
    None
}

/// The name at a place in a DNS answer, and where it ends.
#[cfg(any(unix, test))]
fn name_at(answer: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut name = Vec::new();
    let mut end = None;
    // A broken answer could point in circles.
    for _ in 0..128 {
        let length = usize::from(*answer.get(at)?);
        if length & 0xc0 == 0xc0 {
            // The rest is somewhere else.
            end.get_or_insert(at + 2);
            at = (length & 0x3f) << 8 | usize::from(*answer.get(at + 1)?);
        } else if length == 0 {
            let name = name.join(".");
            return Some((name, end.unwrap_or(at + 1)));
        } else {
            let part = answer.get(at + 1..at + 1 + length)?;
            name.push(String::from_utf8_lossy(part).into_owned());
            at += 1 + length;
        }
    }
    None
}

#[cfg(test)]
mod test_address {
    use super::{host_and_port, service_in};

    #[test]
    fn finds_the_server_behind_a_name() {
        let mut answer = vec![0, 7, 0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 0];
        let name = b"\x0a_minecraft\x04_tcp\x01a\x03net\0";
        answer.extend(name);
        answer.extend([0, 33, 0, 1]);
        // Another kind of record comes first, and both point back to the question's name.
        answer.extend([0xc0, 12, 0, 16, 0, 1, 0, 0, 0, 60, 0, 2, 1, b'x']);
        answer.extend([0xc0, 12, 0, 33, 0, 1, 0, 0, 0, 60, 0, 11]);
        answer.extend([0, 1, 0, 1, 0x63, 0xde]);
        // "mc", and the rest of "a.net" in the question.
        answer.extend([2, b'm', b'c', 0xc0, 12 + 16]);
        assert_eq!(service_in(&answer), Some(("mc.a.net".into(), 25566)));
        assert_eq!(service_in(&answer[..40]), None);
        assert_eq!(service_in(&[]), None);
    }

    #[test]
    fn addresses() {
        assert_eq!(host_and_port("a.net"), ("a.net", None));
        assert_eq!(host_and_port(" a.net:1234 "), ("a.net", Some(1234)));
        assert_eq!(host_and_port("[::1]:5"), ("[::1]", Some(5)));
        assert_eq!(host_and_port("[::1]"), ("[::1]", None));
        assert_eq!(host_and_port("::1"), ("::1", None));
    }
}
