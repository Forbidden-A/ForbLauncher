//! What the player's friends see in Discord while a game runs.

use std::{
    convert::Infallible,
    env,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use async_io::Timer;
use futures::future::pending;
use serde_json::{Value, json};
use tracing::{debug, info};

use crate::{
    Forb, ForbResult, GameSettings, GameSwitch, Instance, NetworkSettings,
    content::{ModCache, ModInfo, jars},
    sandbox::DISCORD_SOCKETS,
};

/// How often to look whether Discord is there, and still knows about the game.
const REPEAT: Duration = Duration::from_secs(60);
/// How long Discord can take for an answer.
#[cfg(unix)]
const PATIENCE: Duration = Duration::from_secs(5);
/// Longer answers aren't from Discord.
const LONGEST_ANSWER: u32 = 1024 * 1024;
/// How many letters Discord wants for a line.
const SHORTEST_LINE: usize = 2;
const LONGEST_LINE: usize = 128;
/// Shows the instance's name where Discord would only show the application's.
const DETAILS_AS_NAME: u8 = 2;
/// Mods that tell Discord about the game themselves, by their IDs.
const MODS: [&str; 4] = ["craftpresence", "drpc", "sdrp", "simplerpc"];

// What a message is for.
const HELLO: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

/// Whether this Forb can show games in Discord at all.
pub fn can_show_on_discord() -> bool {
    NetworkSettings::DISCORD_APP.is_some()
}

/// What friends see.
#[derive(Debug, Clone)]
struct Activity {
    name: String,
    /// "Fabric 1.21.1".
    version: String,
    since: SystemTime,
}

impl Activity {
    /// The activity as Discord wants it.
    fn to_json(&self) -> Value {
        let since = self.since.duration_since(SystemTime::UNIX_EPOCH);
        let mut activity = json!({
            "type": 0,
            "state": self.version,
            "timestamps": { "start": since.unwrap_or_default().as_secs() },
        });
        let name: String = self.name.chars().take(LONGEST_LINE).collect();
        if name.chars().count() >= SHORTEST_LINE {
            activity["details"] = name.into();
            activity["status_display_type"] = DETAILS_AS_NAME.into();
        }
        activity
    }
}

#[cfg(unix)]
type Pipe = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Pipe = std::fs::File;

/// Connects to Discord, waiting for it only as long as `PATIENCE`.
#[cfg(unix)]
fn connect(path: &Path) -> io::Result<Pipe> {
    let pipe = Pipe::connect(path)?;
    pipe.set_read_timeout(Some(PATIENCE))?;
    pipe.set_write_timeout(Some(PATIENCE))?;
    Ok(pipe)
}

/// Connects to Discord, blocking shortly.
#[cfg(windows)]
fn connect(path: &Path) -> io::Result<Pipe> {
    std::fs::File::options().read(true).write(true).open(path)
}

/// Where Discord can be reached, where the first one counts.
fn places() -> Vec<PathBuf> {
    let folders = if cfg!(windows) {
        vec![PathBuf::from(r"\\.\pipe")]
    } else {
        let runtime = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let mut folders: Vec<_> = runtime.into_iter().chain([env::temp_dir()]).collect();
        if cfg!(target_os = "linux") {
            // From Flathub and Snap.
            let others = ["app/com.discordapp.Discord", "snap.discord"];
            let inside: Vec<_> = folders
                .iter()
                .flat_map(|it| others.map(|other| it.join(other)))
                .collect();
            folders.extend(inside);
        }
        folders
    };
    let names = |folder: PathBuf| {
        (0..DISCORD_SOCKETS).map(move |number| folder.join(format!("discord-ipc-{number}")))
    };
    folders.into_iter().flat_map(names).collect()
}

/// A connection to Discord, which forgets the game once it's closed.
struct Connection<P = Pipe>(P);

impl Connection {
    /// Connects to the first Discord that answers, blocking shortly.
    fn open(places: &[PathBuf], app: &str) -> Option<Self> {
        places.iter().find_map(|path| {
            let mut connection = Self(connect(path).ok()?);
            let hello = json!({ "v": 1, "client_id": app });
            match connection.ask(HELLO, &hello) {
                Ok(_) => Some(connection),
                Err(error) => {
                    debug!("Discord doesn't want to hear about games: {error}");
                    None
                }
            }
        })
    }
}

impl<P: Read + Write> Connection<P> {
    /// Tells Discord what the player does, blocking shortly.
    fn show(&mut self, activity: &Activity) -> io::Result<()> {
        let nonce = fastrand::u64(..).to_string();
        let message = json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": activity.to_json() },
            "nonce": nonce,
        });
        let answer = self.ask(FRAME, &message)?;
        if answer["evt"] == "ERROR" {
            debug!("Discord doesn't like the activity: {}", answer["data"]);
        }
        Ok(())
    }

    /// Sends a message and waits for the answer.
    fn ask(&mut self, kind: u32, message: &Value) -> io::Result<Value> {
        self.send(kind, &serde_json::to_vec(message)?)?;
        loop {
            let mut head = [0; 8];
            self.0.read_exact(&mut head)?;
            let [kind, length] = [&head[..4], &head[4..]].map(|part| {
                let bytes = part.try_into().unwrap_or_default();
                u32::from_le_bytes(bytes)
            });
            if length > LONGEST_ANSWER {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut answer = vec![0; length as usize];
            self.0.read_exact(&mut answer)?;
            match kind {
                PING => self.send(PONG, &answer)?,
                CLOSE => return Err(io::Error::other(String::from_utf8_lossy(&answer))),
                _ => return Ok(serde_json::from_slice(&answer)?),
            }
        }
    }

    /// Sends a message with its kind and length in front, blocking.
    fn send(&mut self, kind: u32, message: &[u8]) -> io::Result<()> {
        let length = u32::try_from(message.len()).map_err(io::Error::other)?;
        // In one piece, as Windows keeps the pieces apart.
        let bytes = [&kind.to_le_bytes(), &length.to_le_bytes(), message].concat();
        self.0.write_all(&bytes)
    }
}

/// Shows `activity` until the future is dropped, also if Discord starts later.
async fn show(places: Vec<PathBuf>, app: String, activity: Activity) -> Infallible {
    let mut connection: Option<Connection> = None;
    loop {
        let (places, app, activity) = (places.clone(), app.clone(), activity.clone());
        connection = blocking::unblock(move || {
            let mut connection = connection.or_else(|| Connection::open(&places, &app))?;
            connection.show(&activity).ok()?;
            Some(connection)
        })
        .await;
        Timer::after(REPEAT).await;
    }
}

/// Whether a mod tells Discord about the game itself.
fn is_for_discord(id: &str, name: &str) -> bool {
    let (id, name) = (id.to_lowercase(), name.to_lowercase());
    let sounds_so = |it: &str| {
        it.contains("discord") && ["rpc", "presence"].iter().any(|word| it.contains(word))
    };
    MODS.contains(&id.as_str()) || sounds_so(&id) || sounds_so(&name)
}

/// The first mod in `folder` that `is_for_discord`, blocking.
fn mod_for_discord(cache: &ModCache, folder: &Path) -> ForbResult<Option<String>> {
    for jar in jars(folder)?.into_iter().filter(|it| it.on) {
        let ModInfo { id, name, .. } = cache.info(&jar)?;
        if is_for_discord(&id.unwrap_or_default(), &name.unwrap_or_default()) {
            return Ok(Some(jar.file));
        }
    }
    Ok(None)
}

impl Forb {
    /// Shows in Discord that the player plays `instance` until the future is dropped, unless
    /// they don't want that or a mod does it.
    pub(crate) async fn show_on_discord(
        &self,
        instance: &Instance,
        settings: &GameSettings,
    ) -> Infallible {
        let own = self.inner.network.settings().discord_app;
        let app = own.or_else(|| NetworkSettings::DISCORD_APP.map(Into::into));
        let app = app.filter(|_| settings.is_on(GameSwitch::Discord, None));
        let activity = match app {
            Some(_) => self.activity(instance).await,
            None => None,
        };
        match app.zip(activity) {
            Some((app, activity)) => show(places(), app, activity).await,
            None => pending().await,
        }
    }

    /// What friends see while `instance` runs, or `None` if a mod tells them.
    async fn activity(&self, instance: &Instance) -> Option<Activity> {
        let since = SystemTime::now();
        let (forb, mods) = (self.clone(), instance.minecraft_folder().join("mods"));
        let found = blocking::unblock(move || mod_for_discord(&forb.inner.mods, &mods)).await;
        match found {
            Ok(None) => {}
            Ok(Some(file)) => {
                info!("'{file}' tells Discord about the game");
                return None;
            }
            Err(error) => debug!("can't look for mods that use Discord: {error}"),
        }
        let version = match instance.loader_kind() {
            Some(kind) => format!("{kind} {}", instance.version_id),
            None => format!("Minecraft {}", instance.version_id),
        };
        Some(Activity {
            name: instance.name.clone(),
            version,
            since,
        })
    }
}

#[cfg(all(test, unix))]
mod test_discord {
    use std::{
        fs,
        os::unix::net::UnixListener,
        thread,
        time::{Duration, SystemTime},
    };

    use futures::{executor::block_on, future::select, pin_mut};
    use serde_json::{Value, json};

    use super::{Activity, CLOSE, Connection, FRAME, HELLO, PING, PONG, is_for_discord, show};

    fn activity(name: &str) -> Activity {
        Activity {
            name: name.into(),
            version: "Fabric 1.21.1".into(),
            since: SystemTime::UNIX_EPOCH + Duration::from_secs(5),
        }
    }

    /// Reads one message like Discord does.
    fn read(pipe: &mut impl std::io::Read) -> (u32, Value) {
        let mut head = [0; 8];
        pipe.read_exact(&mut head).unwrap();
        let number = |it: &[u8]| u32::from_le_bytes(it.try_into().unwrap());
        let mut text = vec![0; number(&head[4..]) as usize];
        pipe.read_exact(&mut text).unwrap();
        (number(&head[..4]), serde_json::from_slice(&text).unwrap())
    }

    #[test]
    fn tells_discord_and_hangs_up_after_the_game() {
        let folder = tempfile::tempdir().unwrap();
        let places = [0, 1].map(|it| folder.path().join(format!("discord-ipc-{it}")));
        // One that's left over from a crash.
        drop(UnixListener::bind(&places[0]).unwrap());
        let listener = UnixListener::bind(&places[1]).unwrap();
        let discord = thread::spawn(move || {
            let mut own = Connection(listener.accept().unwrap().0);
            assert_eq!(
                read(&mut own.0),
                (HELLO, json!({ "v": 1, "client_id": "7" }))
            );
            own.send(PING, b"{}").unwrap();
            assert_eq!(read(&mut own.0), (PONG, json!({})));
            own.send(FRAME, br#"{"evt":"READY"}"#).unwrap();
            let (kind, message) = read(&mut own.0);
            own.send(FRAME, br#"{"evt":null}"#).unwrap();
            assert_eq!((kind, &message["cmd"]), (FRAME, &json!("SET_ACTIVITY")));
            // The game is over once nothing comes anymore.
            let left = std::io::copy(&mut own.0, &mut std::io::sink()).unwrap();
            (message["args"]["activity"].clone(), left)
        });

        let shown = show(places.to_vec(), "7".into(), activity("ATM11"));
        let game = async_io::Timer::after(Duration::from_millis(500));
        block_on(async {
            pin_mut!(shown);
            select(shown, game).await;
        });
        let (activity, left) = discord.join().unwrap();
        let expected = json!({
            "type": 0,
            "status_display_type": 2,
            "details": "ATM11",
            "state": "Fabric 1.21.1",
            "timestamps": { "start": 5 },
        });
        assert_eq!((activity, left), (expected, 0));
    }

    #[test]
    fn copes_with_a_discord_that_says_no() {
        let folder = tempfile::tempdir().unwrap();
        let place = folder.path().join("discord-ipc-0");
        let listener = UnixListener::bind(&place).unwrap();
        let discord = thread::spawn(move || {
            let mut own = Connection(listener.accept().unwrap().0);
            read(&mut own.0);
            own.send(CLOSE, br#"{"code":4000}"#).unwrap();
        });
        assert!(Connection::open(&[place], "7").is_none());
        discord.join().unwrap();
        fs::remove_dir_all(folder.path()).unwrap();
    }

    #[test]
    fn names_have_a_length_that_discord_takes() {
        assert_eq!(activity("A").to_json().get("details"), None);
        let long = activity(&"ä".repeat(200)).to_json();
        assert_eq!(long["details"].as_str().unwrap().chars().count(), 128);
    }

    #[test]
    fn knows_mods_that_do_it_themselves() {
        for (id, name) in [
            ("craftpresence", "CraftPresence"),
            ("a", "Discord Rich Presence"),
            ("my-discordrpc", ""),
        ] {
            assert!(is_for_discord(id, name), "{id}");
        }
        for (id, name) in [
            ("sodium", "Sodium"),
            ("dcintegration", "Discord Integration"),
        ] {
            assert!(!is_for_discord(id, name), "{id}");
        }
    }
}
