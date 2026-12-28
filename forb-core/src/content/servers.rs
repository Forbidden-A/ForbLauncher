//! The list of servers in the game, and what each one says about itself.

use std::{
    collections::HashMap,
    fs,
    io::{self, Read, Write},
    net::{IpAddr, TcpStream, ToSocketAddrs},
    path::Path,
    pin::pin,
    time::{Duration, Instant},
};

use fastnbt::Value;
use futures::future::select;
use serde::Deserialize;
use tracing::info;

use super::{
    nbt::{self, get, number, text},
    packs::{plain_text, without_formats},
};
use crate::{Forb, ForbError, ForbResult, InstanceId, if_there::IfThere};

/// Where servers are if their address doesn't say it.
pub(crate) const USUAL_PORT: u16 = 25565;
const TIMEOUT: Duration = Duration::from_secs(5);
/// How long everything together can take.
const LONGEST: Duration = Duration::from_secs(12);
/// The type of a DNS record that says where a service is.
#[cfg(any(unix, test))]
const SRV: u16 = 33;
/// Servers can send their picture with it.
const MAX_ANSWER: usize = 2 * 1024 * 1024;

/// A server in the game's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub address: String,
    /// Whether its resource pack is used without asking, where `None` lets the game ask.
    pub takes_packs: Option<bool>,
    /// The PNG that it had last, in Base64.
    pub icon: Option<String>,
}

impl Server {
    /// Its name without formats, or its address if it has none.
    pub fn shown_name(&self) -> String {
        let name = without_formats(&self.name);
        if name.trim().is_empty() {
            self.address.clone()
        } else {
            name
        }
    }
}

/// What a server says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerStatus {
    /// The text in the game's list, without colours.
    pub text: String,
    pub players: u32,
    pub most_players: u32,
    /// The names of some who are playing.
    pub names: Vec<String>,
    pub version: String,
    pub ping: Duration,
    /// Its PNG, in Base64.
    pub icon: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    description: serde_json::Value,
    #[serde(default)]
    players: Players,
    version: Option<Version>,
    favicon: Option<String>,
}

#[derive(Default, Deserialize)]
struct Players {
    max: i64,
    online: i64,
    #[serde(default)]
    sample: Vec<Player>,
}

#[derive(Deserialize)]
struct Player {
    name: String,
}

#[derive(Deserialize)]
struct Version {
    name: String,
}

/// Everything in `servers.dat`, blocking.
fn load(path: &Path) -> ForbResult<Vec<Value>> {
    let Some(list) = nbt::read(path).if_there()? else {
        return Ok(Vec::new());
    };
    match get(&list, "servers") {
        Some(Value::List(servers)) => Ok(servers.clone()),
        _ => Ok(Vec::new()),
    }
}

fn save(path: &Path, servers: Vec<Value>) -> ForbResult<()> {
    let list = HashMap::from([("servers".to_owned(), Value::List(servers))]);
    nbt::write(path, &Value::Compound(list), false)
}

impl Server {
    /// `None` for the game's own entries, which it hides from its list too.
    fn read(value: &Value) -> Option<Self> {
        if get(value, "hidden").and_then(number) == Some(1) {
            return None;
        }
        Some(Self {
            name: get(value, "name").and_then(text).unwrap_or_default(),
            address: get(value, "ip").and_then(text)?,
            takes_packs: get(value, "acceptTextures")
                .and_then(number)
                .map(|it| it == 1),
            icon: get(value, "icon").and_then(text),
        })
    }

    /// Changes `value`, and keeps what Forb doesn't know.
    fn write(&self, value: Value) -> Value {
        let mut values = match value {
            Value::Compound(values) => values,
            _ => HashMap::new(),
        };
        let had = values.get("ip").and_then(text);
        if had.is_some_and(|it| it != self.address) {
            values.remove("icon");
        }
        values.insert("name".into(), Value::String(self.name.clone()));
        values.insert("ip".into(), Value::String(self.address.clone()));
        match self.takes_packs {
            Some(takes) => values.insert("acceptTextures".into(), Value::Byte(takes.into())),
            None => values.remove("acceptTextures"),
        };
        Value::Compound(values)
    }
}

/// The servers in the game's list, blocking.
pub(super) fn list(minecraft: &Path) -> ForbResult<Vec<Server>> {
    let servers = load(&minecraft.join("servers.dat"))?;
    Ok(servers.iter().filter_map(Server::read).collect())
}

impl Forb {
    /// The servers in the instance's list, in the game's order.
    pub async fn servers(&self, id: &InstanceId) -> ForbResult<Vec<Server>> {
        let minecraft = self.find_instance(id).await?.minecraft_folder();
        blocking::unblock(move || list(&minecraft)).await
    }

    /// Changes the instance's list, where each server says where it was before or `None`
    /// for a new one, failing while a game runs.
    pub async fn save_servers(
        &self,
        id: &InstanceId,
        servers: Vec<(Option<usize>, Server)>,
    ) -> ForbResult<()> {
        let folder = self.find_instance(id).await?.game_folder();
        blocking::unblock(move || {
            folder.while_unused(|| {
                let path = folder.minecraft().join("servers.dat");
                fs::create_dir_all(folder.minecraft())?;
                let (known, hidden): (Vec<_>, Vec<_>) = load(&path)?
                    .into_iter()
                    .partition(|it| Server::read(it).is_some());
                let new = servers.iter().map(|(place, server)| {
                    let before = place.and_then(|it| known.get(it)).cloned();
                    server.write(before.unwrap_or(Value::Compound(HashMap::new())))
                });
                save(&path, new.chain(hidden).collect())
            })
        })
        .await?;
        info!("saved the servers of '{id}'");
        Ok(())
    }

    /// Asks a server who's playing.
    pub async fn ask_server(&self, address: &str) -> ForbResult<ServerStatus> {
        let address = address.to_owned();
        let status = blocking::unblock({
            let address = address.clone();
            move || ask(&address)
        });
        let too_long = async {
            async_io::Timer::after(LONGEST).await;
            Err(io::ErrorKind::TimedOut.into())
        };
        let (status, _) = select(pin!(status), pin!(too_long)).await.factor_first();
        status.map_err(|error| ForbError::NoAnswer {
            address,
            reason: error.to_string(),
        })
    }
}

/// Splits "a.net:1234" or "[::1]:1234".
pub(crate) fn host_and_port(address: &str) -> (&str, Option<u16>) {
    let address = address.trim();
    match address.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') || host.ends_with(']') => {
            (host, port.parse().ok())
        }
        _ => (address, None),
    }
}

/// Connects to the first address of `host` that answers, blocking.
fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    let addresses: Vec<_> = (host, port).to_socket_addrs()?.collect();
    // One that's silent leaves time for the others.
    let wait = TIMEOUT / addresses.len().clamp(1, 4) as u32;
    let mut last = io::ErrorKind::HostUnreachable.into();
    for address in addresses {
        match TcpStream::connect_timeout(&address, wait) {
            Ok(stream) => {
                stream.set_read_timeout(Some(TIMEOUT))?;
                stream.set_write_timeout(Some(TIMEOUT))?;
                stream.set_nodelay(true)?;
                return Ok(stream);
            }
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// <https://minecraft.wiki/w/Java_Edition_protocol/Server_List_Ping>, blocking.
fn ask(address: &str) -> io::Result<ServerStatus> {
    let (host, port) = host_and_port(address);
    let host = host.trim_matches(['[', ']']).to_owned();
    let is_name = host.parse::<IpAddr>().is_err();
    let (host, port) = match port {
        Some(port) => (host, port),
        // A name can lead to another one, like the game follows it.
        None if is_name => service(&host).unwrap_or((host, USUAL_PORT)),
        None => (host, USUAL_PORT),
    };
    let mut stream = connect(&host, port)?;

    // Any version may ask.
    let mut hello = vec![0];
    push_number(&mut hello, -1);
    push_number(&mut hello, host.len() as i32);
    hello.extend(host.bytes());
    hello.extend(port.to_be_bytes());
    hello.push(1);
    send(&mut stream, &hello)?;
    send(&mut stream, &[0])?;
    let answer = receive(&mut stream)?;
    let mut rest = answer.get(1..).unwrap_or_default();
    let length = read_number(&mut rest)? as usize;
    let json = rest.get(..length).ok_or(io::ErrorKind::InvalidData)?;
    let answer: Answer = serde_json::from_slice(json)?;

    let start = Instant::now();
    let mut ping = vec![1];
    ping.extend(0_i64.to_be_bytes());
    // Some servers hang up instead of answering.
    let ping = send(&mut stream, &ping)
        .and_then(|()| receive(&mut stream))
        .map_or(Duration::ZERO, |_| start.elapsed());

    let icon = answer.favicon.and_then(|it| {
        let (_, bytes) = it.split_once("base64,")?;
        Some(bytes.replace('\n', ""))
    });
    let players = answer.players;
    Ok(ServerStatus {
        text: plain_text(&answer.description),
        players: players.online.try_into().unwrap_or(0),
        most_players: players.max.try_into().unwrap_or(0),
        names: players.sample.into_iter().map(|it| it.name).collect(),
        version: answer.version.map(|it| it.name).unwrap_or_default(),
        ping,
        icon,
    })
}

/// Adds a number in Minecraft's format, seven bits per byte.
fn push_number(bytes: &mut Vec<u8>, number: i32) {
    let mut rest = number as u32;
    while rest >= 0x80 {
        bytes.push(rest as u8 | 0x80);
        rest >>= 7;
    }
    bytes.push(rest as u8);
}

fn read_number(from: &mut impl Read) -> io::Result<i32> {
    let mut number = 0_u32;
    for place in 0..5 {
        let mut byte = [0];
        from.read_exact(&mut byte)?;
        number |= u32::from(byte[0] & 0x7f) << (7 * place);
        if byte[0] & 0x80 == 0 {
            return Ok(number as i32);
        }
    }
    Err(io::ErrorKind::InvalidData.into())
}

fn send(stream: &mut TcpStream, packet: &[u8]) -> io::Result<()> {
    let mut bytes = Vec::new();
    push_number(&mut bytes, packet.len() as i32);
    bytes.extend(packet);
    stream.write_all(&bytes)
}

fn receive(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let length = usize::try_from(read_number(stream)?).unwrap_or(usize::MAX);
    if length > MAX_ANSWER {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut packet = vec![0; length];
    stream.read_exact(&mut packet)?;
    Ok(packet)
}

/// Where the name `host` says that its Minecraft server is (an SRV record), blocking.
#[cfg(windows)]
fn service(host: &str) -> Option<(String, u16)> {
    use std::ptr;

    use windows::{
        Win32::NetworkManagement::Dns::{
            DNS_QUERY_STANDARD, DNS_RECORDA, DNS_RECORDW, DNS_TYPE_SRV, DnsFree, DnsFreeRecordList,
            DnsQuery_W,
        },
        core::HSTRING,
    };

    let name = HSTRING::from(format!("_minecraft._tcp.{host}"));
    let mut records: *mut DNS_RECORDA = ptr::null_mut();
    // SAFETY: The system makes a list of records, which ends with null and gets freed once,
    // and the type of a record says what's in it.
    unsafe {
        let options = DNS_QUERY_STANDARD;
        let result = DnsQuery_W(&name, DNS_TYPE_SRV, options, None, &raw mut records, None);
        if result.is_err() {
            return None;
        }
        // The function with a W returns these, against its own type.
        let mut next = records.cast::<DNS_RECORDW>();
        let mut found = None;
        while let Some(record) = next.as_ref() {
            if record.wType == DNS_TYPE_SRV.0 {
                let service = record.Data.SRV;
                let host = service.pNameTarget.to_string().ok();
                found = host.map(|it| (it.trim_end_matches('.').to_owned(), service.wPort));
                break;
            }
            next = record.pNext;
        }
        DnsFree(Some(records.cast_const().cast()), DnsFreeRecordList);
        found.filter(|(host, _)| !host.is_empty())
    }
}

/// Where the name `host` says that its Minecraft server is (an SRV record), blocking.
#[cfg(unix)]
fn service(host: &str) -> Option<(String, u16)> {
    let answer = dns_answer(&format!("_minecraft._tcp.{host}"))?;
    service_in(&answer)
}

/// What the system's DNS says about the services of `name`, blocking.
#[cfg(unix)]
fn dns_answer(name: &str) -> Option<Vec<u8>> {
    use std::ffi::{CString, c_char, c_int};

    const INTERNET: c_int = 1;

    #[link(name = "resolv")]
    unsafe extern "C" {
        #[cfg_attr(target_vendor = "apple", link_name = "res_9_query")]
        fn res_query(
            name: *const c_char,
            class: c_int,
            kind: c_int,
            answer: *mut u8,
            size: c_int,
        ) -> c_int;
    }

    let name = CString::new(name).ok()?;
    let mut answer = vec![0; 4096];
    let size = answer.len() as c_int;
    // SAFETY: `name` ends with a zero, and `answer` has space for `size` bytes.
    let length = unsafe {
        res_query(
            name.as_ptr(),
            INTERNET,
            c_int::from(SRV),
            answer.as_mut_ptr(),
            size,
        )
    };
    answer.truncate(usize::try_from(length).ok()?);
    Some(answer)
}

/// The first service in a DNS answer: <https://www.rfc-editor.org/rfc/rfc1035#section-4>.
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
mod test_servers {
    use std::collections::HashMap;

    use fastnbt::Value;
    use futures::executor::block_on;

    use super::{Server, host_and_port, load, push_number, read_number, save, service_in};
    use crate::{
        content::nbt::get,
        testing::{add, forb},
    };

    #[test]
    fn keeps_what_only_the_game_knows() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |to| {
            let server = |name: &str, more: (&str, Value)| {
                let text = |it: &str| Value::String(it.into());
                Value::Compound(HashMap::from([
                    ("name".into(), text(name)),
                    ("ip".into(), text(&format!("{name}.net"))),
                    ("icon".into(), text("picture")),
                    (more.0.into(), more.1),
                ]))
            };
            let servers = vec![
                server("a", ("acceptTextures", Value::Byte(1))),
                server("direct", ("hidden", Value::Byte(1))),
                server("b", ("other", Value::Int(7))),
            ];
            save(&to.join("servers.dat"), servers)
        });
        let servers = || block_on(forb.servers(&mine.id)).unwrap();
        let [a, mut b]: [Server; 2] = servers().try_into().unwrap();
        assert_eq!((a.takes_packs, b.takes_packs), (Some(true), None));

        // The other way round, with a new one between them.
        b.name = "Friends".into();
        let new = Server {
            name: "c".into(),
            address: "c.net".into(),
            takes_packs: None,
            icon: None,
        };
        let moved = Server {
            address: "new.net".into(),
            ..a
        };
        let list = vec![(Some(1), b), (None, new), (Some(0), moved)];
        block_on(forb.save_servers(&mine.id, list)).unwrap();
        let names: Vec<_> = servers().into_iter().map(|it| it.name).collect();
        assert_eq!(names, ["Friends", "c", "a"]);
        let icons: Vec<_> = servers().into_iter().map(|it| it.icon.is_some()).collect();
        // Another server has another picture.
        assert_eq!(icons, [true, false, false]);

        let path = mine.minecraft_folder().join("servers.dat");
        let all = load(&path).unwrap();
        assert_eq!(get(&all[0], "other"), Some(&Value::Int(7)));
        assert_eq!(get(&all[3], "hidden"), Some(&Value::Byte(1)));
    }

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
    #[ignore = "needs the internet"]
    fn asks_a_real_server() {
        assert!(super::service("hypixel.net").is_some());
        let status = super::ask("hypixel.net").unwrap();
        assert!(status.players > 0, "{status:?}");
    }

    #[test]
    fn numbers() {
        for number in [0, 1, 127, 128, 25565, -1] {
            let mut bytes = Vec::new();
            push_number(&mut bytes, number);
            assert_eq!(read_number(&mut bytes.as_slice()).unwrap(), number);
        }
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
