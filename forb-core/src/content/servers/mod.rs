//! The game's list of servers.

use std::{collections::HashMap, fs, io, path::Path, pin::pin, time::Duration};

use fastnbt::Value;
use futures::future::select;
use tracing::info;

use super::{
    nbt::{self, get, number, text},
    packs::without_formats,
};
use crate::{Forb, ForbError, ForbResult, InstanceId, if_there::IfThere};
pub(crate) use address::{DEFAULT_PORT, host_and_port};
pub use status::ServerStatus;

mod address;
mod status;

/// How long everything together can take.
const LONGEST: Duration = Duration::from_secs(12);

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

    /// Reads an entry of the list, or returns `None` for one that the game hides too.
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

    /// Changes the entry `value` to this server, keeping what Forb doesn't know, but not the
    /// picture of another address.
    fn write(&self, value: Value) -> Value {
        let mut values = match value {
            Value::Compound(values) => values,
            _ => HashMap::new(),
        };
        let old_address = values.get("ip").and_then(text);
        if old_address.is_some_and(|it| it != self.address) {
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

/// Every entry in the game's list of servers, also hidden ones, blocking.
fn load_entries(path: &Path) -> ForbResult<Vec<Value>> {
    let Some(list) = nbt::read(path).if_there()? else {
        return Ok(Vec::new());
    };
    match get(&list, "servers") {
        Some(Value::List(servers)) => Ok(servers.clone()),
        _ => Ok(Vec::new()),
    }
}

/// Writes the game's list of servers, blocking.
fn save_entries(path: &Path, servers: Vec<Value>) -> ForbResult<()> {
    let list = HashMap::from([("servers".to_owned(), Value::List(servers))]);
    nbt::write(path, &Value::Compound(list), false)
}

/// The servers in the game's list, without hidden ones, blocking.
pub(super) fn list(minecraft: &Path) -> ForbResult<Vec<Server>> {
    let entries = load_entries(&minecraft.join("servers.dat"))?;
    Ok(entries.iter().filter_map(Server::read).collect())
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
                let (visible, hidden): (Vec<_>, Vec<_>) = load_entries(&path)?
                    .into_iter()
                    .partition(|it| Server::read(it).is_some());
                let new = servers.iter().map(|(place, server)| {
                    let before = place.and_then(|it| visible.get(it)).cloned();
                    server.write(before.unwrap_or(Value::Compound(HashMap::new())))
                });
                save_entries(&path, new.chain(hidden).collect())
            })
        })
        .await?;
        info!("saved the servers of '{id}'");
        Ok(())
    }

    /// Asks a server what it says about itself, e.g., who's playing.
    pub async fn ask_server(&self, address: &str) -> ForbResult<ServerStatus> {
        let address = address.to_owned();
        let answer = blocking::unblock({
            let address = address.clone();
            move || status::ask(&address)
        });
        let too_long = async {
            async_io::Timer::after(LONGEST).await;
            Err(io::ErrorKind::TimedOut.into())
        };
        let (status, _) = select(pin!(answer), pin!(too_long)).await.factor_first();
        status.map_err(|error| ForbError::NoAnswer {
            address,
            reason: error.to_string(),
        })
    }
}

#[cfg(test)]
mod test_servers {
    use std::collections::HashMap;

    use fastnbt::Value;
    use futures::executor::block_on;

    use super::{Server, load_entries, save_entries};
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
            save_entries(&to.join("servers.dat"), servers)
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
        let all = load_entries(&path).unwrap();
        assert_eq!(get(&all[0], "other"), Some(&Value::Int(7)));
        assert_eq!(get(&all[3], "hidden"), Some(&Value::Byte(1)));
    }
}
