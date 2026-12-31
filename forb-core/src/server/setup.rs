//! What the player sets before a server starts.

use std::{fs, path::Path};

use serde::{Deserialize, Serialize};
use tracing::info;

use super::DEFAULT_MEMORY;
use crate::{
    Forb, ForbResult, InstanceId,
    content::{self, LEVEL},
    dir::ensure_is_relative,
    game::{GameFolder, copy_with_links_except},
    if_there::IfThere,
    options::changed,
    write::replace,
};

const PROPERTIES: &str = "server.properties";
const PORT: &str = "server-port";
const WORLD: &str = "level-name";

/// How a server starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerStart {
    pub port: u16,
    /// `None` for as much as the instance's game has.
    pub memory_mb: Option<u32>,
    /// The folder of one of the instance's worlds, which a server without a world gets a
    /// copy of.
    pub world: Option<String>,
}

impl ServerStart {
    /// Where games look for a server.
    pub const DEFAULT_PORT: u16 = content::DEFAULT_PORT;
}

/// What a server started with the last time, or would without any changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSetup {
    pub port: u16,
    pub memory_mb: Option<u32>,
    /// What it has without `memory_mb`.
    pub default_memory_mb: u32,
    pub has_world: bool,
}

/// What Forb remembers about a server, everything else is in Minecraft's own files.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    memory_mb: Option<u32>,
}

/// The value of `name` in `text`.
fn property<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = text.lines().filter_map(|it| it.split_once('='));
    let (_, value) = lines.find(|(it, _)| it.trim() == name)?;
    Some(value.trim())
}

/// `text` where `name` has another value.
fn with_property(text: &str, name: &str, value: &str) -> String {
    if property(text, name).is_some() {
        return changed(PROPERTIES, text, |it, _| {
            (it == name).then(|| value.to_owned())
        });
    }
    // Minecraft adds everything that's missing.
    let end = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{text}{end}{name}={value}\n")
}

/// Reads `server.properties`, or nothing if it isn't there, blocking.
fn read_properties(folder: &GameFolder) -> ForbResult<String> {
    let text = fs::read_to_string(folder.minecraft().join(PROPERTIES)).if_there()?;
    Ok(text.unwrap_or_default())
}

/// The folder of the server's world.
fn world_name(properties: &str) -> &str {
    let name = property(properties, WORLD).filter(|it| !it.is_empty());
    name.unwrap_or("world")
}

/// How much memory the player chose, blocking.
fn chosen_memory(folder: &GameFolder) -> ForbResult<Option<u32>> {
    let saved = fs::read(folder.server_setup()).if_there()?;
    // A broken one only means the default memory.
    let saved: Option<Saved> = saved.and_then(|it| serde_json::from_slice(&it).ok());
    Ok(saved.unwrap_or_default().memory_mb)
}

/// Saves the memory and port of `start` for the stopped server in `folder`, blocking.
fn save_start(folder: &GameFolder, start: &ServerStart) -> ForbResult<()> {
    let saved = Saved {
        memory_mb: start.memory_mb,
    };
    replace(&folder.server_setup(), &serde_json::to_vec(&saved)?)?;
    let text = read_properties(folder)?;
    let port = start.port.to_string();
    // Without the line, it's the default one already.
    if start.port != ServerStart::DEFAULT_PORT || property(&text, PORT).is_some() {
        let new = with_property(&text, PORT, &port);
        if new != text {
            replace(&folder.minecraft().join(PROPERTIES), new.as_bytes())?;
        }
    }
    Ok(())
}

/// Whether the server in `folder` has a world, blocking.
fn has_world(folder: &GameFolder) -> ForbResult<bool> {
    let text = read_properties(folder)?;
    let world = folder.minecraft().join(world_name(&text));
    Ok(world.join(LEVEL).is_file())
}

/// Copies the player's `world` for the server in `folder`, which has none, blocking.
fn copy_world(folder: &GameFolder, world: &Path) -> ForbResult<()> {
    let text = read_properties(folder)?;
    let name = world_name(&text);
    ensure_is_relative(name)?;
    let files = folder.minecraft();
    let staged = tempfile::Builder::new()
        .prefix(".new-world.")
        .tempdir_in(&files)?;
    let new = staged.path().join("world");
    // That one only says that a game has the world open.
    copy_with_links_except(world, &new, &["session.lock".to_owned()])?;
    let to = files.join(name);
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    // An empty folder is in the way on Windows.
    let _ = fs::remove_dir(&to);
    fs::rename(new, to)?;
    Ok(())
}

impl Forb {
    /// How the instance's server starts without any changes.
    pub async fn server_setup(&self, id: &InstanceId) -> ForbResult<ServerSetup> {
        let folder = self.server_folder(id).await?;
        let memory_of_games = self.merged_settings(id).await?.memory_mb;
        blocking::unblock(move || {
            let port = property(&read_properties(&folder)?, PORT).and_then(|it| it.parse().ok());
            Ok(ServerSetup {
                port: port.unwrap_or(ServerStart::DEFAULT_PORT),
                memory_mb: chosen_memory(&folder)?,
                default_memory_mb: memory_of_games.unwrap_or(DEFAULT_MEMORY),
                has_world: has_world(&folder)?,
            })
        })
        .await
    }

    /// Gives the server in `folder` what the player chose, while nothing uses it.
    pub(super) async fn set_up_server(
        &self,
        id: &InstanceId,
        folder: &GameFolder,
        start: ServerStart,
    ) -> ForbResult<()> {
        let game = self.find_instance(id).await?.game_folder();
        let folder = folder.clone();
        let id = id.clone();
        blocking::unblock(move || {
            save_start(&folder, &start)?;
            let Some(world) = start.world.filter(|_| !has_world(&folder).unwrap_or(true)) else {
                return Ok(());
            };
            ensure_is_relative(&world)?;
            let from = game.minecraft().join("saves").join(&world);
            // A game that's still saving would leave half a world.
            game.while_no_game(|| copy_world(&folder, &from))?;
            info!("the server of '{id}' got a copy of '{world}'");
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod test_setup {
    use std::fs;

    use futures::executor::block_on;

    use super::{ServerStart, property, with_property};
    use crate::testing::{add, forb};

    #[test]
    fn changes_only_one_property() {
        let text = "#Minecraft server properties\nmotd=A = B\nserver-port=25565\n";
        let new = with_property(text, "server-port", "25570");
        assert_eq!(
            new,
            "#Minecraft server properties\nmotd=A = B\nserver-port=25570\n"
        );
        assert_eq!(property(&new, "motd"), Some("A = B"));
        assert_eq!(with_property("", "server-port", "1"), "server-port=1\n");
        assert_eq!(with_property("a=b", "c", "d"), "a=b\nc=d\n");
    }

    #[test]
    fn a_server_starts_with_what_was_chosen() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |_| Ok(()));
        let setup = || block_on(forb.server_setup(&mine.id)).unwrap();
        let first = setup();
        assert_eq!(first.port, ServerStart::DEFAULT_PORT);
        assert_eq!(first.memory_mb, None);
        assert!(!first.has_world);

        let saves = mine.game_folder().minecraft().join("saves/My world");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("level.dat"), "mine").unwrap();
        fs::write(saves.join("session.lock"), "").unwrap();
        let folder = block_on(forb.server_folder(&mine.id)).unwrap();
        folder.prepare_server().unwrap();
        let start = |port, world: &str| ServerStart {
            port,
            memory_mb: Some(2048),
            world: Some(world.into()),
        };
        let set_up = |start| block_on(forb.set_up_server(&mine.id, &folder, start));
        assert!(set_up(start(25565, "../../outside")).is_err());
        set_up(start(25570, "My world")).unwrap();
        let second = setup();
        assert_eq!((second.port, second.memory_mb), (25570, Some(2048)));
        assert!(second.has_world);
        let world = folder.minecraft().join("world");
        assert!(!world.join("session.lock").exists());

        // A world that's there is never replaced.
        fs::write(world.join("level.dat"), "played").unwrap();
        set_up(start(25565, "My world")).unwrap();
        assert_eq!(
            fs::read_to_string(world.join("level.dat")).unwrap(),
            "played"
        );
        assert_eq!(setup().port, 25565);
        assert!(saves.join("level.dat").exists());
    }
}
