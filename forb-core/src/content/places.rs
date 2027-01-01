//! The worlds and servers that the player was in last, in every instance.

use std::{
    cmp::Reverse,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde::Deserialize;
use tracing::debug;

use super::{entries, servers, worlds};
use crate::{Dir, Forb, ForbResult, InstanceId, StartIn, if_there::IfThere};

/// Where Minecraft notes the place that it was in last, one file for each game.
const NOTES: &str = "quickPlay/java";
/// How the names of the files start that Forb lets the game write.
const NOTE_PREFIX: &str = "forb-";
/// How many files stay for each instance.
const KEPT_NOTES: usize = 20;
/// What the arguments of versions have that can start right in a world.
const STARTS_IN_WORLD: &str = "quickPlaySingleplayer";

/// A world or server that the player can go back to.
#[derive(Debug, Clone, PartialEq)]
pub struct LastPlace {
    pub instance: InstanceId,
    pub name: String,
    pub place: StartIn,
    /// The picture of a world.
    pub picture: Option<PathBuf>,
    /// The PNG of a server, in Base64.
    pub icon: Option<String>,
    pub played_at: SystemTime,
}

/// What Minecraft writes about a place.
#[derive(Deserialize)]
struct Note {
    #[serde(rename = "type")]
    kind: String,
    /// The folder of a world, or the address of a server.
    id: String,
    name: String,
}

/// The path of the note for the next game in the `minecraft` folder, after deleting the oldest
/// ones, blocking.
pub(crate) fn next_note(minecraft: &Path) -> ForbResult<String> {
    let folder = minecraft.join(NOTES);
    let mut notes: Vec<_> = entries(&folder)?
        .into_iter()
        .filter(|(_, name)| name.starts_with(NOTE_PREFIX))
        .collect();
    notes.sort_by(|(_, one), (_, other)| other.cmp(one));
    for (path, _) in notes.into_iter().skip(KEPT_NOTES - 1) {
        fs::remove_file(path).if_there()?;
    }
    fs::create_dir_all(&folder)?;
    let since_epoch = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = since_epoch.unwrap_or_default().as_millis();
    Ok(format!("{NOTES}/{NOTE_PREFIX}{now}.json"))
}

/// The newest note about each server that the player was on, with when it was written, the newest
/// first, blocking.
fn visited_servers(minecraft: &Path) -> ForbResult<Vec<(Note, SystemTime)>> {
    let mut visited: Vec<(Note, SystemTime)> = Vec::new();
    for (path, _) in entries(&minecraft.join(NOTES))? {
        let Ok(changed) = fs::metadata(&path).and_then(|it| it.modified()) else {
            continue;
        };
        let bytes = fs::read(&path).unwrap_or_default();
        // The game can be writing it right now.
        let Ok(notes) = serde_json::from_slice::<Vec<Note>>(&bytes) else {
            debug!("'{}' isn't about a place", path.display());
            continue;
        };
        let servers = notes.into_iter().filter(|it| it.kind == "multiplayer");
        visited.extend(servers.map(|it| (it, changed)));
    }
    visited.sort_by_key(|(_, changed)| Reverse(*changed));
    let mut seen = Vec::new();
    visited.retain(|(note, _)| {
        let is_new = !seen.contains(&note.id);
        seen.push(note.id.clone());
        is_new
    });
    Ok(visited)
}

/// Whether a version of Minecraft can start right in a world, only going by its name if it isn't
/// downloaded, blocking.
pub(super) fn starts_in_worlds(dir: &Dir, version_id: &str) -> bool {
    if let Ok(version) = fs::read_to_string(dir.version_json(version_id)) {
        return version.contains(STARTS_IN_WORLD);
    }
    let is_old = version_id.strip_prefix("1.").and_then(|rest| {
        let minor = rest.split(|it: char| !it.is_ascii_digit()).next()?;
        Some(minor.parse::<u32>().ok()? < 20)
    });
    !is_old.unwrap_or(false)
}

/// The worlds of an instance that were played last, at most `count`, blocking.
fn last_worlds(id: &InstanceId, minecraft: &Path, count: usize) -> ForbResult<Vec<LastPlace>> {
    let worlds = worlds::list(minecraft)?.into_iter().take(count);
    let places = worlds.map(|world| LastPlace {
        instance: id.clone(),
        name: world.name,
        place: StartIn::World(world.folder),
        picture: world.icon,
        icon: None,
        played_at: world.last_played,
    });
    Ok(places.collect())
}

/// The servers that the player was on last in an instance, at most `count`, called like in the
/// game's list, blocking.
fn last_servers(id: &InstanceId, minecraft: &Path, count: usize) -> ForbResult<Vec<LastPlace>> {
    let visited = visited_servers(minecraft)?;
    if visited.is_empty() {
        return Ok(Vec::new());
    }
    let listed = servers::list(minecraft).unwrap_or_default();
    let places = visited.into_iter().take(count).map(|(note, played_at)| {
        let server = listed.iter().find(|it| it.address == note.id);
        let name = server.map_or(&note.name, |it| &it.name).trim();
        LastPlace {
            instance: id.clone(),
            name: if name.is_empty() { &note.id } else { name }.to_owned(),
            icon: server.and_then(|it| it.icon.clone()),
            place: StartIn::Server(note.id),
            picture: None,
            played_at,
        }
    });
    Ok(places.collect())
}

impl Forb {
    /// The worlds and servers that the player was in last, at most `count`, the newest first.
    pub async fn last_places(&self, count: usize) -> ForbResult<Vec<LastPlace>> {
        let instances = self.instances().instances;
        let dir = self.inner.dir.clone();
        blocking::unblock(move || {
            let mut places = Vec::new();
            for instance in instances {
                let minecraft = instance.minecraft_folder();
                if starts_in_worlds(&dir, &instance.version_id) {
                    places.extend(last_worlds(&instance.id, &minecraft, count)?);
                }
                places.extend(last_servers(&instance.id, &minecraft, count)?);
            }
            places.sort_by_key(|it| Reverse(it.played_at));
            places.truncate(count);
            Ok(places)
        })
        .await
    }
}

#[cfg(test)]
mod test_places {
    use std::{
        fs,
        time::{Duration, SystemTime},
    };

    use futures::executor::block_on;

    use super::{KEPT_NOTES, NOTES, next_note, starts_in_worlds};
    use crate::{
        StartIn,
        testing::{add, forb},
    };

    #[test]
    fn finds_the_last_places() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |to| {
            fs::create_dir_all(to.join("saves/Old world"))?;
            fs::write(to.join("saves/Old world/level.dat"), "")?;
            fs::create_dir_all(to.join(NOTES))?;
            let note = |address: &str| {
                format!(
                    r#"[{{"type":"multiplayer","id":"{address}","name":"Fun","lastPlayedTime":"2026-12-27T01:00:00Z","gamemode":"survival"}}]"#
                )
            };
            fs::write(to.join(NOTES).join("forb-1.json"), note("a.net"))?;
            fs::write(to.join(NOTES).join("forb-2.json"), note("a.net"))?;
            fs::write(to.join(NOTES).join("forb-3.json"), "")?;
            Ok(())
        });
        let level = mine.minecraft_folder().join("saves/Old world/level.dat");
        let before = SystemTime::now() - Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(level)
            .unwrap()
            .set_modified(before)
            .unwrap();

        let places = block_on(forb.last_places(5)).unwrap();
        let places: Vec<_> = places.into_iter().map(|it| (it.name, it.place)).collect();
        let expected = [
            ("Fun".into(), StartIn::Server("a.net".into())),
            ("Old world".into(), StartIn::World("Old world".into())),
        ];
        assert_eq!(places, expected);
        assert_eq!(block_on(forb.last_places(1)).unwrap().len(), 1);
    }

    #[test]
    fn forgets_old_notes() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |_| Ok(()));
        let minecraft = mine.minecraft_folder();
        fs::create_dir_all(minecraft.join(NOTES)).unwrap();
        for index in 0..30 {
            let name = format!("{NOTES}/forb-1{index:02}.json");
            fs::write(minecraft.join(name), "[]").unwrap();
        }
        fs::write(minecraft.join(NOTES).join("mine.json"), "[]").unwrap();
        let next = next_note(&minecraft).unwrap();
        assert!(next.starts_with(NOTES), "{next}");
        let left = fs::read_dir(minecraft.join(NOTES)).unwrap().count();
        assert_eq!(left, KEPT_NOTES);
        assert!(minecraft.join(NOTES).join("forb-129.json").exists());
    }

    #[test]
    fn knows_versions_by_their_names() {
        let (_root, forb) = forb();
        let starts = |version: &str| starts_in_worlds(&forb.inner.dir, version);
        for version in ["1.20", "1.21.1", "26.4.1", "25w14craftmine"] {
            assert!(starts(version), "{version}");
        }
        for version in ["1.19.4", "1.8.9", "1.7.10", "1.19-pre1"] {
            assert!(!starts(version), "{version}");
        }
    }
}
