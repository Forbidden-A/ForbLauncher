//! What a server says about itself, asked like the game's list does.

use std::{
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

use serde::Deserialize;

use super::{super::packs::plain_text, address::resolve};

/// How long each step can take.
const TIMEOUT: Duration = Duration::from_secs(5);
/// The biggest packet that Forb reads, in bytes, as servers can send their picture with it.
const MAX_ANSWER: usize = 2 * 1024 * 1024;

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
    /// How long it took to answer, or zero if it didn't.
    pub ping: Duration,
    /// Its PNG, in Base64.
    pub icon: Option<String>,
}

/// What a server answers in JSON.
#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    description: serde_json::Value,
    #[serde(default)]
    players: Players,
    version: Option<Version>,
    favicon: Option<String>,
}

/// Who plays on a server.
#[derive(Default, Deserialize)]
struct Players {
    max: i64,
    online: i64,
    #[serde(default)]
    sample: Vec<Player>,
}

/// One of the players that a server names.
#[derive(Deserialize)]
struct Player {
    name: String,
}

/// What a server calls its version.
#[derive(Deserialize)]
struct Version {
    name: String,
}

/// Connects to the first IP address of `host` that answers, blocking.
fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    let addresses: Vec<_> = (host, port).to_socket_addrs()?.collect();
    // One that's silent leaves time for the others.
    let wait = TIMEOUT / addresses.len().clamp(1, 4) as u32;
    let mut last_error = io::ErrorKind::HostUnreachable.into();
    for address in addresses {
        match TcpStream::connect_timeout(&address, wait) {
            Ok(stream) => {
                stream.set_read_timeout(Some(TIMEOUT))?;
                stream.set_write_timeout(Some(TIMEOUT))?;
                stream.set_nodelay(true)?;
                return Ok(stream);
            }
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

/// Asks the server at `address` about itself like the game's list does, blocking:
/// <https://minecraft.wiki/w/Java_Edition_protocol/Server_List_Ping>.
pub(super) fn ask(address: &str) -> io::Result<ServerStatus> {
    let (host, port) = resolve(address);
    let mut stream = connect(&host, port)?;

    let answer = ask_for_status(&mut stream, &host, port)?;
    let ping = measure_ping(&mut stream);

    let icon = answer.favicon.and_then(|address| {
        let (_, bytes) = address.split_once("base64,")?;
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

/// Says hello as the game does for its list, and reads what the server answers, blocking.
fn ask_for_status(stream: &mut TcpStream, host: &str, port: u16) -> io::Result<Answer> {
    // Any version may ask.
    let mut hello = vec![0];
    push_number(&mut hello, -1);
    push_number(&mut hello, host.len() as i32);
    hello.extend(host.bytes());
    hello.extend(port.to_be_bytes());
    hello.push(1);
    send(stream, &hello)?;
    send(stream, &[0])?;
    let packet = receive(stream)?;
    let mut rest = packet.get(1..).unwrap_or_default();
    let length = read_number(&mut rest)? as usize;
    let json = rest.get(..length).ok_or(io::ErrorKind::InvalidData)?;
    Ok(serde_json::from_slice(json)?)
}

/// How long a server takes to answer, or zero if it hangs up instead, blocking.
fn measure_ping(stream: &mut TcpStream) -> Duration {
    let start = Instant::now();
    let mut ping = vec![1];
    ping.extend(0_i64.to_be_bytes());
    let answer = send(stream, &ping).and_then(|()| receive(stream));
    answer.map_or(Duration::ZERO, |_| start.elapsed())
}

/// Adds a number in the format of the game's protocol, with seven bits in each byte.
fn push_number(bytes: &mut Vec<u8>, number: i32) {
    let mut rest = number as u32;
    while rest >= 0x80 {
        bytes.push(rest as u8 | 0x80);
        rest >>= 7;
    }
    bytes.push(rest as u8);
}

/// Reads a number in the format of the game's protocol, blocking.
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

/// Sends a packet with its length in front, blocking.
fn send(stream: &mut TcpStream, packet: &[u8]) -> io::Result<()> {
    let mut bytes = Vec::new();
    push_number(&mut bytes, packet.len() as i32);
    bytes.extend(packet);
    stream.write_all(&bytes)
}

/// Reads a packet, failing if it's bigger than `MAX_ANSWER`, blocking.
fn receive(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let length = usize::try_from(read_number(stream)?).unwrap_or(usize::MAX);
    if length > MAX_ANSWER {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut packet = vec![0; length];
    stream.read_exact(&mut packet)?;
    Ok(packet)
}

#[cfg(test)]
mod test_status {
    use super::{super::address::service, ask, push_number, read_number};

    #[test]
    #[ignore = "needs the internet"]
    fn asks_a_real_server() {
        assert!(service("hypixel.net").is_some());
        let status = ask("hypixel.net").unwrap();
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
}
