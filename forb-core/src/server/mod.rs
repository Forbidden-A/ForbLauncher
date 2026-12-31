//! Servers that play an instance's mods, for friends in the same network.

mod setup;

use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    fs, io,
    net::UdpSocket,
    path::{Path, PathBuf},
    sync::Mutex,
};

use async_process::{Child, Command, ExitStatus, Stdio};
use futures::{
    AsyncRead, AsyncWriteExt, StreamExt,
    channel::mpsc,
    future::{Either, join, select},
    io::BufReader,
    pin_mut,
};
use serde::Deserialize;
use tracing::{info, warn};

use crate::{
    Forb, ForbError, ForbResult, GameSettings, Instance, InstanceId, Loader, LoaderKind,
    content::{ModInfo, jars},
    dir::inside,
    download::{RemoteFile, sha1_of},
    game::GameFolder,
    if_there::IfThere,
    java,
    lines::next_line,
    lock::lock,
    platform::copy_safe,
    sandbox,
    walk::real_files_in,
    write::replace,
};

pub use setup::{ServerSetup, ServerStart};

/// How much memory a server has if nobody chose any.
const DEFAULT_MEMORY: u32 = 4096;
/// How many lines of its log a server keeps.
const MAX_LINES: usize = 5_000;
/// Where Fabric has its versions and servers.
const FABRIC: &str = "https://meta.fabricmc.net/v2/versions";
/// How many of its last lines say why a server failed.
const SHOWN_LINES: usize = 20;
/// The command that makes a server save and stop.
const STOP: &str = "stop";
/// The folders with settings of mods that servers use too.
const SETTINGS_FOLDERS: [&str; 3] = ["config", "defaultconfigs", "kubejs"];
const EULA: &str = "eula=true\n";
const NO_EULA: &str = "eula=false\n";

/// A server that's starting or running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningServer {
    pub instance_id: InstanceId,
    /// `false` while its files are being prepared.
    pub started: bool,
    pub stopping: bool,
}

/// A server in the snapshot, with its log.
#[derive(Debug)]
struct ServerState {
    server: RunningServer,
    lines: VecDeque<String>,
    /// The number of the first line in `lines`.
    first: u64,
    order_sender: mpsc::UnboundedSender<Order>,
}

/// What the player wants from a running server.
#[derive(Debug)]
enum Order {
    /// Runs a command.
    Tell(String),
    /// Ends without saving.
    End,
}

/// Every running server.
#[derive(Debug, Default)]
pub(crate) struct RunningServers(Mutex<Vec<ServerState>>);

/// A version of what makes Fabric's servers.
#[derive(Deserialize)]
struct FabricInstaller {
    version: String,
    stable: bool,
}

/// A server in the snapshot, removed on drop.
struct ServerHandle {
    forb: Forb,
    id: InstanceId,
}

impl Drop for ServerHandle {
    /// Removes the server from the snapshot.
    fn drop(&mut self) {
        self.forb
            .update_servers(|servers| servers.retain(|it| it.server.instance_id != self.id));
    }
}

impl ServerHandle {
    /// Changes the server in the snapshot, if it's still there.
    fn update(&self, change: impl FnOnce(&mut ServerState)) {
        self.forb.update_servers(|servers| {
            let mut servers = servers.iter_mut();
            if let Some(state) = servers.find(|it| it.server.instance_id == self.id) {
                change(state);
            }
        });
    }

    /// Adds a line to the server's log, forgetting the oldest ones.
    fn push(&self, line: String) {
        self.update(|state| {
            state.lines.push_back(line);
            while state.lines.len() > MAX_LINES {
                state.lines.pop_front();
                state.first += 1;
            }
        });
    }

    /// Passes orders on and reads what `child` prints until it ends, or returns `None` if the
    /// player ended it.
    async fn watch(
        &self,
        child: Child,
        mut order_receiver: mpsc::UnboundedReceiver<Order>,
    ) -> io::Result<Option<ExitStatus>> {
        let mut process = Process(child);
        let status = self
            .watch_process(&mut process.0, &mut order_receiver)
            .await?;
        if status.is_none() {
            // Until then, its port and world are in use.
            sandbox::end(process.0.id());
            process.0.kill()?;
            process.0.status().await?;
        }
        Ok(status)
    }

    /// Passes commands on until the server ends, returning `None` once the player wants to end it.
    async fn watch_process(
        &self,
        child: &mut Child,
        order_receiver: &mut mpsc::UnboundedReceiver<Order>,
    ) -> io::Result<Option<ExitStatus>> {
        let mut input = child.stdin.take();
        let output = join(
            self.read(child.stdout.take()),
            self.read(child.stderr.take()),
        );
        let tell = async {
            while let Some(Order::Tell(command)) = order_receiver.next().await {
                self.push(format!("> {command}"));
                if let Some(input) = &mut input {
                    let line = format!("{command}\n");
                    if let Err(error) = input.write_all(line.as_bytes()).await {
                        warn!("the server doesn't listen anymore: {error}");
                    }
                    let _ = input.flush().await;
                }
            }
        };
        let ended = async {
            output.await;
            child.status().await
        };
        pin_mut!(ended, tell);
        match select(ended, tell).await {
            Either::Left((status, _)) => status.map(Some),
            Either::Right(_) => Ok(None),
        }
    }

    /// Adds every line of `output` to the log until it ends.
    async fn read(&self, output: Option<impl AsyncRead + Unpin>) {
        let Some(output) = output else {
            return;
        };
        let mut output = BufReader::new(output);
        let mut line = Vec::new();
        while let Ok(true) = next_line(&mut output, &mut line).await {
            self.push(String::from_utf8_lossy(&line).trim_end().to_owned());
        }
    }
}

/// A server's process, which ends on drop.
struct Process(Child);

impl Drop for Process {
    /// Ends the server if it still runs.
    fn drop(&mut self) {
        if matches!(self.0.try_status(), Ok(None)) {
            sandbox::end(self.0.id());
            let _ = self.0.kill();
        }
    }
}

/// This computer's address in its network for friends there, found without sending
/// anything.
pub fn own_address() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    // Nobody has this address, but the OS says which network would lead there.
    socket.connect("192.0.2.1:9").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

impl Forb {
    /// Whether the player already agreed to Minecraft's EULA for this server.
    pub async fn has_agreed_to_eula(&self, id: &InstanceId) -> ForbResult<bool> {
        let path = self.server_folder(id).await?.minecraft().join("eula.txt");
        let text = async_fs::read_to_string(path).await.unwrap_or_default();
        Ok(text.lines().any(|it| it.trim() == "eula=true"))
    }

    /// Writes down whether the player agrees to <https://aka.ms/MinecraftEULA>.
    pub async fn agree_to_eula(&self, id: &InstanceId, agrees: bool) -> ForbResult<()> {
        let folder = self.server_folder(id).await?.minecraft();
        async_fs::create_dir_all(&folder).await?;
        let text = if agrees { EULA } else { NO_EULA };
        async_fs::write(folder.join("eula.txt"), text).await?;
        let says = if agrees { "agrees" } else { "doesn't agree" };
        info!("the player {says} to the EULA for the server of '{id}'");
        Ok(())
    }

    /// Where the server's worlds and settings are, which is there from now on.
    pub async fn server_files(&self, id: &InstanceId) -> ForbResult<PathBuf> {
        let folder = self.server_folder(id).await?;
        blocking::unblock(move || {
            folder.prepare_server()?;
            Ok(folder.minecraft())
        })
        .await
    }

    /// The folder of the instance's server.
    async fn server_folder(&self, id: &InstanceId) -> ForbResult<GameFolder> {
        let instance = self.find_instance(id).await?;
        Ok(GameFolder::new(instance.server_folder()))
    }

    /// Every server that's starting or running.
    pub fn running_servers(&self) -> Vec<RunningServer> {
        let servers = lock(&self.inner.servers.0);
        servers.iter().map(|it| it.server.clone()).collect()
    }

    /// The instance's server, if it runs.
    pub fn running_server(&self, id: &InstanceId) -> Option<RunningServer> {
        let mut servers = self.running_servers().into_iter();
        servers.find(|it| it.instance_id == *id)
    }

    /// What a server printed from line number `from` on, and the number of the next line.
    pub fn server_log(&self, id: &InstanceId, from: u64) -> (Vec<String>, u64) {
        let servers = lock(&self.inner.servers.0);
        let Some(state) = servers.iter().find(|it| it.server.instance_id == *id) else {
            return (Vec::new(), from);
        };
        let skipped = from.saturating_sub(state.first) as usize;
        let lines = state.lines.iter().skip(skipped).cloned().collect();
        (lines, state.first + state.lines.len() as u64)
    }

    /// Sends a command to a running server, e.g., "op Steve".
    pub fn tell_server(&self, id: &InstanceId, command: &str) {
        let command = command.trim_start_matches('/').to_owned();
        self.update_servers(|servers| {
            let mut servers = servers.iter_mut();
            if let Some(state) = servers.find(|it| it.server.instance_id == *id) {
                state.server.stopping |= command == STOP;
                // Closed if it just ended.
                let _ = state.order_sender.unbounded_send(Order::Tell(command));
            }
        });
    }

    /// Ends a server that doesn't stop, where everything since its last save is lost.
    pub fn end_server(&self, id: &InstanceId) {
        let servers = lock(&self.inner.servers.0);
        if let Some(state) = servers.iter().find(|it| it.server.instance_id == *id) {
            let _ = state.order_sender.unbounded_send(Order::End);
        }
    }

    /// Asks a server to save and stop, after which `run_server` returns.
    pub fn stop_server(&self, id: &InstanceId) {
        self.tell_server(id, STOP);
    }

    /// Changes the snapshot of the servers.
    fn update_servers(&self, change: impl FnOnce(&mut Vec<ServerState>)) {
        self.inner.change(&self.inner.servers.0, change);
    }

    /// Adds a server to the snapshot that lasts until the handle is dropped.
    fn add_server(
        &self,
        id: &InstanceId,
        order_sender: mpsc::UnboundedSender<Order>,
    ) -> ServerHandle {
        self.update_servers(|servers| {
            servers.push(ServerState {
                server: RunningServer {
                    instance_id: id.clone(),
                    started: false,
                    stopping: false,
                },
                lines: VecDeque::new(),
                first: 0,
                order_sender,
            });
        });
        ServerHandle {
            forb: self.clone(),
            id: id.clone(),
        }
    }

    /// Starts a server with the instance's version and mods after `agree_to_eula`,
    /// returning once it stops.
    pub async fn run_server(&self, id: &InstanceId, start: ServerStart) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let kind = instance.loader.as_ref().map(|it| it.kind);
        if !kind.is_none_or(can_host) {
            return Err(ForbError::UnsupportedLoader("Quilt".into()));
        }
        let folder = self.server_folder(id).await?;
        blocking::unblock({
            let folder = folder.clone();
            move || folder.prepare_server()
        })
        .await?;
        // One server at a time, even one from an earlier Forb.
        let lock = blocking::unblock({
            let folder = folder.clone();
            move || folder.lock()
        })
        .await?;
        let (order_sender, order_receiver) = mpsc::unbounded();
        let handle = self.add_server(id, order_sender);
        let own_memory = start.memory_mb;
        self.set_up_server(id, &folder, start).await?;

        let mut settings = self.merged_settings(id).await?;
        let version = self.version_json(&instance.version_id).await?;
        let java = self.java_for(&version.java_version, &settings).await?;
        let files = folder.minecraft();
        let loader = instance.loader.as_ref();
        let arguments = self
            .install_server(&instance.version_id, loader, &java, &files)
            .await?;
        if loader.is_some() {
            copy_from_instance(&instance, &folder).await?;
        }

        // The world of a server isn't the game's.
        settings.start_in = None;
        let memory_mb = own_memory.or(settings.memory_mb).unwrap_or(DEFAULT_MEMORY);
        let child = self
            .spawn_server(id, &folder, &settings, &java, memory_mb, arguments)
            .await?;
        info!("started a server for '{}'", instance.name);
        handle.update(|state| state.server.started = true);

        let status = handle.watch(child, order_receiver).await?;
        drop(lock);
        let Some(status) = status else {
            info!("the player ended the server of '{}'", instance.name);
            return Ok(());
        };
        info!("the server of '{}' ended: {status}", instance.name);
        if status.success() {
            Ok(())
        } else {
            let (lines, _) = self.server_log(id, 0);
            let last = lines.len().saturating_sub(SHOWN_LINES);
            Err(ForbError::ServerFailed(lines[last..].join("\n")))
        }
    }

    /// Starts the program of the server in `folder` with `arguments`.
    async fn spawn_server(
        &self,
        id: &InstanceId,
        folder: &GameFolder,
        settings: &GameSettings,
        java: &Path,
        memory_mb: u32,
        arguments: Vec<String>,
    ) -> ForbResult<Child> {
        let sandbox = self.sandbox(id, folder, settings, java, Vec::new()).await?;
        let child = sandbox::command(sandbox.as_ref(), java, &settings.environment)?
            .arg(format!("-Xmx{memory_mb}M"))
            .args(arguments)
            .arg("nogui")
            .current_dir(folder.minecraft())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        Ok(child)
    }

    /// Downloads the server's program to the folder `to`, returning the arguments that start it.
    async fn install_server(
        &self,
        version_id: &str,
        loader: Option<&Loader>,
        java: &Path,
        to: &Path,
    ) -> ForbResult<Vec<String>> {
        let Some(loader) = loader else {
            return self.install_vanilla_server(version_id, to).await;
        };
        match loader.kind {
            LoaderKind::Fabric => {
                self.install_fabric_server(version_id, &loader.version, to)
                    .await
            }
            LoaderKind::NeoForge | LoaderKind::Forge => {
                self.install_forge_server(version_id, loader, java, to)
                    .await
            }
            LoaderKind::Quilt => Err(ForbError::UnsupportedLoader("Quilt".into())),
        }
    }

    /// Like `install_server`, without a mod loader.
    async fn install_vanilla_server(&self, version_id: &str, to: &Path) -> ForbResult<Vec<String>> {
        let version = self.version_json(version_id).await?;
        let missing = || ForbError::NoServer(version_id.into());
        let server = version.downloads.server.ok_or_else(missing)?;
        let file = RemoteFile::new("server.jar", server.url, to.join("server.jar"))
            .with_sha1(server.sha1, Some(server.size));
        self.ensure(&file).await?;
        Ok(start_jar("server.jar"))
    }

    /// Like `install_server`, with Fabric in `loader_version` and its newest installer.
    async fn install_fabric_server(
        &self,
        version_id: &str,
        loader_version: &str,
        to: &Path,
    ) -> ForbResult<Vec<String>> {
        let installers_json = self.fetch(&format!("{FABRIC}/installer")).await?;
        let installers: Vec<FabricInstaller> = serde_json::from_str(&installers_json)?;
        let newest = installers
            .iter()
            .find(|it| it.stable)
            .or(installers.first())
            .map(|it| it.version.as_str())
            .unwrap_or_default();
        let name = format!("fabric-server-{version_id}-{loader_version}-{newest}.jar");
        let dest = to.join(&name);
        if !dest.exists() {
            let file = RemoteFile::new(
                &name,
                format!("{FABRIC}/loader/{version_id}/{loader_version}/{newest}/server/jar"),
                dest,
            );
            self.ensure(&file).await?;
        }
        Ok(start_jar(&name))
    }

    /// Like `install_server`, with the installer of Forge or NeoForge unless it already ran.
    async fn install_forge_server(
        &self,
        version_id: &str,
        loader: &Loader,
        java: &Path,
        to: &Path,
    ) -> ForbResult<Vec<String>> {
        if let Some(arguments) = forge_start(to, loader, version_id) {
            return Ok(arguments);
        }
        let installer = self.installer_jar(loader, version_id).await?;
        let status = Command::from(java::command(java))
            .arg("-jar")
            .arg(installer)
            .arg("--installServer")
            .current_dir(to)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status()
            .await?;
        let failed = || ForbError::ServerFailed(format!("the installer ended: {status}"));
        forge_start(to, loader, version_id).ok_or_else(failed)
    }
}

/// The arguments that make Java start the jar `name`.
fn start_jar(name: &str) -> Vec<String> {
    vec!["-jar".into(), name.into()]
}

/// Whether Forb can host a server with this mod loader.
pub fn can_host(kind: LoaderKind) -> bool {
    kind != LoaderKind::Quilt
}

/// The arguments that start what Forge's or NeoForge's installer made, if it's there.
fn forge_start(folder: &Path, loader: &Loader, version_id: &str) -> Option<Vec<String>> {
    let version = &loader.version;
    let args = if cfg!(windows) {
        "win_args.txt"
    } else {
        "unix_args.txt"
    };
    let path = if loader.kind == LoaderKind::NeoForge {
        format!("libraries/net/neoforged/neoforge/{version}/{args}")
    } else {
        format!("libraries/net/minecraftforge/forge/{version_id}-{version}/{args}")
    };
    if folder.join(&path).is_file() {
        return Some(vec![format!("@{path}")]);
    }
    // Before 1.17.
    let names = [
        format!("forge-{version_id}-{version}.jar"),
        format!("forge-{version_id}-{version}-universal.jar"),
        format!("forge-{version_id}-{version}-{version_id}-universal.jar"),
    ];
    let name = names.into_iter().find(|it| folder.join(it).is_file())?;
    Some(start_jar(&name))
}

/// Gives the server in `folder` the mods and settings of its instance.
async fn copy_from_instance(instance: &Instance, folder: &GameFolder) -> ForbResult<()> {
    let (from, to) = (instance.game_folder().minecraft(), folder.minecraft());
    let (mods_list, settings_list) = (folder.server_mods(), folder.server_settings());
    blocking::unblock(move || {
        copy_mods(&from.join("mods"), &to.join("mods"), &mods_list)?;
        copy_settings(&from, &to, &settings_list)
    })
    .await
}

/// The files that Forb copied to a server and their hashes, or none if `list` is missing or
/// broken, blocking.
fn read_copied(list: &Path) -> ForbResult<BTreeMap<String, String>> {
    let text = fs::read(list).if_there()?;
    let copied = text.and_then(|it| serde_json::from_slice(&it).ok());
    Ok(copied.unwrap_or_default())
}

/// Gives a server the instance's mods, without the ones that only a player needs, keeping
/// what the player added or replaced there since Forb wrote names and hashes to `list`,
/// blocking.
fn copy_mods(from: &Path, to: &Path, list: &Path) -> ForbResult<()> {
    fs::create_dir_all(to)?;
    for (name, sha1) in read_copied(list)? {
        let old = inside(to, &name)?;
        if old.is_file() && sha1_of(&old)? == sha1 {
            fs::remove_file(old)?;
        }
    }

    let own = jars(to)?;
    let own_ids: HashSet<_> = own
        .iter()
        .filter_map(|it| ModInfo::read(&it.path).id)
        .collect();
    let mut copied = BTreeMap::new();
    for jar in jars(from)?.iter().filter(|it| it.on) {
        let info = ModInfo::read(&jar.path);
        let is_there = own.iter().any(|it| it.file == jar.file)
            || info.id.is_some_and(|id| own_ids.contains(&id));
        if !info.is_only_for_players && !is_there {
            copied.insert(jar.file.clone(), sha1_of(&jar.path)?);
            // First, so that a copy that fails halfway is still known as Forb's.
            fs::write(list, serde_json::to_vec_pretty(&copied)?)?;
            copy_safe(&jar.path, &to.join(&jar.file))?;
        }
    }
    Ok(fs::write(list, serde_json::to_vec_pretty(&copied)?)?)
}

/// Whether a link is on the way from `folder` to `path` in it, which could lead anywhere.
fn has_link(folder: &Path, path: &Path) -> bool {
    let parts = path.ancestors().take_while(|it| *it != folder);
    parts
        .filter_map(|it| fs::symlink_metadata(it).ok())
        .any(|it| it.is_symlink())
}

/// Gives a server the settings of the instance's mods, keeping every file that the server or
/// the player changed there since Forb wrote its path and hash to `list`, blocking.
fn copy_settings(from: &Path, to: &Path, list: &Path) -> ForbResult<()> {
    let mut copied = read_copied(list)?;
    for folder in SETTINGS_FOLDERS {
        let files = real_files_in(&from.join(folder)).if_there()?;
        for file in files.unwrap_or_default() {
            let Some(path) = file.strip_prefix(from).ok().and_then(Path::to_str) else {
                continue;
            };
            // The same list on every system.
            let path = path.replace('\\', "/");
            let dest = inside(to, &path)?;
            let sha1 = sha1_of(&file)?;
            let is_free = if dest.is_file() {
                let old = copied.get(&path);
                old != Some(&sha1) && old == Some(&sha1_of(&dest)?)
            } else {
                // The player deleted it if it was there before.
                !copied.contains_key(&path)
            };
            if is_free && !has_link(to, &dest) {
                if let Err(error) = copy_safe(&file, &dest) {
                    // The ones before are still Forb's.
                    replace(list, &serde_json::to_vec_pretty(&copied)?)?;
                    return Err(error);
                }
                copied.insert(path, sha1);
            }
        }
    }
    Ok(replace(list, &serde_json::to_vec_pretty(&copied)?)?)
}

#[cfg(test)]
mod test_server {
    use std::fs;

    use futures::executor::block_on;

    use super::{copy_mods, copy_settings, forge_start};
    use crate::{
        Loader, LoaderKind,
        testing::{add, forb, zip},
    };

    #[test]
    fn a_server_gets_the_mods_it_can_use() {
        let root = tempfile::tempdir().unwrap();
        let (from, to) = (root.path().join("mods"), root.path().join("server/mods"));
        fs::create_dir(&from).unwrap();
        let add = |name: &str, side: &str| {
            let about = format!(r#"{{"id":"{side}","version":"1","environment":"{side}"}}"#);
            zip(&from.join(name), &[("fabric.mod.json", &about)]);
        };
        add("both.jar", "*");
        add("looks.jar", "client");
        add("off.jar.disabled", "*");
        fs::create_dir_all(&to).unwrap();
        let copy = || {
            copy_mods(&from, &to, &root.path().join("mods.json")).unwrap();
            let names = fs::read_dir(&to).unwrap();
            let mut names: Vec<_> = names.map(|it| it.unwrap().file_name()).collect();
            names.sort();
            names
        };
        assert_eq!(copy(), ["both.jar"]);

        // What the player added stays, and what the instance lost goes.
        fs::write(to.join("added.jar"), "").unwrap();
        assert_eq!(copy(), ["added.jar", "both.jar"]);
        fs::rename(from.join("both.jar"), from.join("newer.jar")).unwrap();
        assert_eq!(copy(), ["added.jar", "newer.jar"]);

        // The player wants another version of the same mod.
        fs::rename(to.join("newer.jar"), to.join("other.jar")).unwrap();
        assert_eq!(copy(), ["added.jar", "other.jar"]);
    }

    #[test]
    fn a_server_gets_settings_but_keeps_its_own() {
        let root = tempfile::tempdir().unwrap();
        let (from, to) = (root.path().join("game"), root.path().join("server"));
        let [game, server] = [&from, &to].map(|it| it.join("config/deep"));
        fs::create_dir_all(&game).unwrap();
        fs::create_dir(&to).unwrap();
        let write = |text: &str| {
            for name in ["same.toml", "changed.toml", "deleted.toml"] {
                fs::write(game.join(name), text).unwrap();
            }
            fs::write(from.join("options.txt"), text).unwrap();
            copy_settings(&from, &to, &root.path().join("settings.json")).unwrap();
        };
        let read = |name: &str| fs::read_to_string(server.join(name)).ok();

        write("1");
        assert_eq!(read("same.toml").as_deref(), Some("1"));
        assert!(!to.join("options.txt").exists());

        fs::write(server.join("changed.toml"), "own").unwrap();
        fs::remove_file(server.join("deleted.toml")).unwrap();
        write("2");
        assert_eq!(read("same.toml").as_deref(), Some("2"));
        assert_eq!(read("changed.toml").as_deref(), Some("own"));
        assert_eq!(read("deleted.toml"), None);
    }

    #[cfg(unix)]
    #[test]
    fn settings_dont_follow_links_of_a_server() {
        let root = tempfile::tempdir().unwrap();
        let [from, to, other] = ["game", "server", "other"].map(|it| root.path().join(it));
        fs::create_dir_all(from.join("config")).unwrap();
        fs::write(from.join("config/a.toml"), "").unwrap();
        // Links in the game's folder aren't followed either.
        fs::write(other.with_extension("txt"), "secret").unwrap();
        let link = from.join("kubejs");
        fs::create_dir(&link).unwrap();
        std::os::unix::fs::symlink(other.with_extension("txt"), link.join("b.js")).unwrap();
        fs::create_dir(&to).unwrap();
        fs::create_dir(&other).unwrap();
        std::os::unix::fs::symlink(&other, to.join("config")).unwrap();
        copy_settings(&from, &to, &root.path().join("settings.json")).unwrap();
        assert!(!other.join("a.toml").exists());
        assert!(!to.join("kubejs").exists());
    }

    #[test]
    fn finds_what_forge_installed() {
        let root = tempfile::tempdir().unwrap();
        let start = |kind, version: &str, version_id: &str| {
            let version = version.into();
            forge_start(root.path(), &Loader { kind, version }, version_id)
        };
        assert_eq!(start(LoaderKind::Forge, "47.2.0", "1.20.1"), None);

        let make = |path: &str| {
            let path = root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        };
        let args = if cfg!(windows) { "win" } else { "unix" };
        let neoforge = format!("libraries/net/neoforged/neoforge/21.1.0/{args}_args.txt");
        let forge = format!("libraries/net/minecraftforge/forge/1.20.1-47.2.0/{args}_args.txt");
        make(&neoforge);
        make(&forge);
        make("forge-1.12.2-14.23.5.2860.jar");
        assert_eq!(
            start(LoaderKind::NeoForge, "21.1.0", "1.21.1"),
            Some(vec![format!("@{neoforge}")])
        );
        assert_eq!(
            start(LoaderKind::Forge, "47.2.0", "1.20.1"),
            Some(vec![format!("@{forge}")])
        );
        assert_eq!(
            start(LoaderKind::Forge, "14.23.5.2860", "1.12.2"),
            Some(vec!["-jar".into(), "forge-1.12.2-14.23.5.2860.jar".into()])
        );
    }

    /// Only the player can agree to it.
    #[test]
    fn nobody_agreed_to_the_eula_yet() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |_| Ok(()));
        let has_agreed = || block_on(forb.has_agreed_to_eula(&mine.id)).unwrap();
        assert!(!has_agreed());
        // What a server writes when it starts the first time.
        let eula = block_on(forb.server_files(&mine.id))
            .unwrap()
            .join("eula.txt");
        fs::create_dir_all(eula.parent().unwrap()).unwrap();
        fs::write(&eula, "#Fri\neula=false\n").unwrap();
        assert!(!has_agreed());
        block_on(forb.agree_to_eula(&mine.id, true)).unwrap();
        assert!(has_agreed());
    }
}
