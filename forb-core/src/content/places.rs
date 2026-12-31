//! Where the player was last, in every instance.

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
/// How the names of the files start that Forb asks for.
const NOTE_PREFIX: &str = "forb-";
/// How many files stay for each instance.
const KEPT_NOTES: usize = 20;
/// Only versions that can start in a world have this in their arguments.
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
    id: String,
    name: String,
}

/// The file for the next game, seen from the `minecraft` folder, without the oldest files from
/// before, blocking.
pub(crate) fn next_note(minecraft: &Path) -> ForbResult<String> {
    let folder = minecraft.join(NOTES);
    let mut old: Vec<_> = entries(&folder)?
        .into_iter()
        .filter(|(_, name)| name.starts_with(NOTE_PREFIX))
        .collect();
    old.sort_by(|(_, one), (_, other)| other.cmp(one));
    for (path, _) in old.into_iter().skip(KEPT_NOTES - 1) {
        fs::remove_file(path).if_there()?;
    }
    fs::create_dir_all(&folder)?;
    let since_epoch = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = since_epoch.unwrap_or_default().as_millis();
    Ok(format!("{NOTES}/{NOTE_PREFIX}{now}.json"))
}

/// The servers that the player was on, by their addresses, the newest first, blocking.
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
    let mut known = Vec::new();
    visited.retain(|(note, _)| {
        let is_new = !known.contains(&note.id);
        known.push(note.id.clone());
        is_new
    });
    Ok(visited)
}

/// Whether a version of Minecraft can start right in a world, blocking.
pub(super) fn starts_in_worlds(dir: &Dir, version_id: &str) -> bool {
    if let Ok(version) = fs::read_to_string(dir.version_json(version_id)) {
        return version.contains(STARTS_IN_WORLD);
    }
    // Nobody played it yet, but its name says enough.
    let old = version_id.strip_prefix("1.").and_then(|rest| {
        let minor = rest.split(|it: char| !it.is_ascii_digit()).next()?;
        Some(minor.parse::<u32>().ok()? < 20)
    });
    !old.unwrap_or(false)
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
                    let worlds = worlds::list(&minecraft)?.into_iter().take(count);
                    places.extend(worlds.map(|world| LastPlace {
                        instance: instance.id.clone(),
                        name: world.name,
                        place: StartIn::World(world.folder),
                        picture: world.icon,
                        icon: None,
                        played_at: world.last_played,
                    }));
                }
                let visited = visited_servers(&minecraft)?;
                if visited.is_empty() {
                    continue;
                }
                let known = servers::list(&minecraft).unwrap_or_default();
                for (note, played_at) in visited.into_iter().take(count) {
                    let server = known.iter().find(|it| it.address == note.id);
                    let name = server.map_or(&note.name, |it| &it.name).trim();
                    places.push(LastPlace {
                        instance: instance.id.clone(),
                        name: if name.is_empty() { &note.id } else { name }.to_owned(),
                        icon: server.and_then(|it| it.icon.clone()),
                        place: StartIn::Server(note.id),
                        picture: None,
                        played_at,
                    });
                }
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
