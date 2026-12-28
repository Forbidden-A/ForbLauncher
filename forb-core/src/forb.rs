use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use chrono::NaiveDate;
use event_listener::Event;
use tracing::info;

use crate::{
    Dir, DownloadsSnapshot, ForbError, ForbResult, GameSettings, Java, JavaChoice, JavaVendor,
    Loader, TaskKind, TaskPartKind,
    account::Accounts,
    content::ModCache,
    download::{Downloads, Ensured, MAX_DOWNLOADS, Providers, RemoteFile, max_verifies},
    game::{Games, NamedAssets, ensure_playable},
    http::Network,
    if_there::IfThere,
    instance::Instances,
    java::FutureJava,
    loader::{LoaderSetup, old_window},
    malware::HashCache,
    metadata::read_json,
    mojang::{
        VersionManifestItem,
        models::{AssetObjects, JavaVersion, LoggingKind, Platform, VersionJson},
        new_macs,
    },
    opinions::preferred_java,
    platform::Platforms,
    server::RunningServers,
    settings,
    system::ComputerMeter,
    task::{TaskFile, Tasks},
};

#[derive(Debug)]
pub(crate) struct InnerForb {
    root_lock: fs::File,
    pub(crate) network: Network,
    pub(crate) dir: Dir,

    pub(crate) change_counter: AtomicU64,
    pub(crate) change_event: Event,

    pub(crate) downloads: Downloads,
    pub(crate) tasks: Tasks,
    pub(crate) games: Games,
    pub(crate) instances: Instances,
    /// Lets only one installer run at a time.
    pub(crate) installing_loader: async_lock::Mutex<()>,
    pub(crate) accounts: Accounts,
    pub(crate) mods: ModCache,
    pub(crate) hashes: HashCache,
    pub(crate) platforms: Platforms,
    pub(crate) servers: RunningServers,
    pub(crate) computer: ComputerMeter,
    /// The day when Forb last suggested a break.
    pub(crate) last_break: Mutex<Option<NaiveDate>>,
}

impl Drop for InnerForb {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.dir.staging());
        // A program that's just being started can still hold a copy.
        let _ = self.root_lock.unlock();
    }
}

/// A version that has everything it needs.
pub(crate) struct ReadyVersion {
    pub(crate) version: VersionJson,
    pub(crate) java: Java,
    pub(crate) asset_index: PathBuf,
    /// Only for old versions.
    pub(crate) named_assets: Option<NamedAssets>,
    /// The jars with natives to unpack, and what to skip in each.
    pub(crate) natives: Vec<(PathBuf, Vec<String>)>,
    /// `None` if the version has none that Forb knows.
    pub(crate) log_config: Option<PathBuf>,
}

/// The Java for one start.
enum ChosenJava {
    /// The player's own.
    Own(Java),
    /// One that's ready once its files are there.
    Downloaded(FutureJava),
}

/// Handle to Forb's core.
#[derive(Clone, Debug)]
pub struct Forb {
    pub(crate) inner: Arc<InnerForb>,
}

impl Forb {
    /// Opens Forb on `dir`, fails if another process already has it.
    pub fn new(dir: Dir) -> ForbResult<Self> {
        let root = dir.root();
        let lock = fs::File::create(root.join("forb.lock"))?;
        lock.try_lock()?;

        let staging = dir.staging();
        fs::remove_dir_all(&staging).if_there()?;
        fs::create_dir_all(staging)?;

        // The frontend shows a mistake in the settings.
        let network = settings::load(&dir).unwrap_or_default().network;
        let downloads = network.downloads.map_or(MAX_DOWNLOADS, |it| it as usize);
        let inner = InnerForb {
            root_lock: lock,
            dir,
            network: Network::new(&network),
            change_counter: AtomicU64::new(0),
            change_event: Event::new(),
            downloads: Downloads {
                snapshot: Mutex::new(DownloadsSnapshot {
                    checking: Vec::new(),
                    active: Vec::new(),
                    struggling: Vec::new(),
                }),
                path_locks: Mutex::new(HashMap::new()),
                providers: Providers::new(downloads),
                verify_permits: async_lock::Semaphore::new(max_verifies()),
            },
            tasks: Tasks::default(),
            games: Games::default(),
            instances: Instances::default(),
            installing_loader: async_lock::Mutex::new(()),
            accounts: Accounts::default(),
            mods: ModCache::default(),
            hashes: HashCache::default(),
            platforms: Platforms::default(),
            servers: RunningServers::default(),
            computer: ComputerMeter::default(),
            last_break: Mutex::default(),
        };

        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    /// Returns the change count once it differs from `seen`.
    pub async fn wait_for_change(&self, seen: u64) -> u64 {
        // Before the check, to notice a change in between.
        let listener = self.inner.change_event.listen();
        let changes = self.inner.change_counter.load(Ordering::SeqCst);
        if changes != seen {
            return changes;
        }
        listener.await;
        self.inner.change_counter.load(Ordering::SeqCst)
    }

    pub(crate) async fn ensure(&self, remote_file: &RemoteFile) -> ForbResult<Ensured> {
        remote_file.ensure(self.clone(), None).await
    }

    /// What Mojang says about a version.
    pub(crate) async fn version_json(&self, version_id: &str) -> ForbResult<VersionJson> {
        let manifest = self.load_metadata(&VersionManifestItem).await?;
        let entries = &manifest.version_entries;
        let Some(entry) = entries.iter().find(|it| it.version_id == version_id) else {
            return Err(ForbError::UnknownVersion(version_id.into()));
        };

        let dir = &self.inner.dir;
        self.ensure(&entry.remote_file(dir)).await?;
        read_json(dir.version_json(version_id)).await
    }

    /// The Java for something that needs `wanted`, with nothing else.
    pub(crate) async fn java_for(
        &self,
        wanted: &JavaVersion,
        settings: &GameSettings,
    ) -> ForbResult<PathBuf> {
        if let Some(java) = self.own_java(wanted, settings).await? {
            return Ok(java.path);
        }
        let vendor = match settings.java {
            Some(JavaChoice::From(vendor)) => vendor,
            _ => JavaVendor::Mojang,
        };
        let (java, files) = self.find_java(wanted, vendor, Platform::current()).await?;
        let task = self.start_task(TaskKind::InstallJava {
            major_version: wanted.major_version,
        });
        let files = TaskFile::all(TaskPartKind::Java, files).collect();
        let is_new = task.ensure_all(files).await?.contains(&TaskPartKind::Java);
        let java = self.finish_java(java, is_new).await?;
        task.finish();
        Ok(java.path)
    }

    /// Downloads how the version should log, if Forb can use it.
    async fn log_config(&self, version: &VersionJson) -> ForbResult<Option<PathBuf>> {
        let Some(logging) = &version.logging else {
            return Ok(None);
        };
        if logging.client.kind != LoggingKind::Log4j2Xml {
            return Ok(None);
        }
        let file = logging.client.file.remote_file(&self.inner.dir);
        self.ensure(&file).await?;
        Ok(Some(file.dest))
    }

    /// The Java to play with, and what to download for it.
    async fn choose_java(
        &self,
        wanted: &JavaVersion,
        loader: Option<&Loader>,
        settings: &GameSettings,
    ) -> ForbResult<(ChosenJava, Vec<RemoteFile>)> {
        if let Some(java) = self.own_java(wanted, settings).await? {
            return Ok((ChosenJava::Own(java), Vec::new()));
        }
        let (wanted, vendor) = match settings.java {
            Some(JavaChoice::From(vendor)) => (wanted.clone(), vendor),
            _ => (preferred_java(wanted, loader), JavaVendor::Mojang),
        };
        let (java, files) = self.find_java(&wanted, vendor, Platform::current()).await?;
        Ok((ChosenJava::Downloaded(java), files))
    }

    /// Downloads the files that `version_id` needs, and the Java that `settings` want.
    pub(crate) async fn prepare(
        &self,
        version_id: &str,
        loader: Option<&Loader>,
        settings: &GameSettings,
    ) -> ForbResult<ReadyVersion> {
        info!("preparing version {version_id}");
        let task = self.start_task(TaskKind::PrepareVersion {
            version_id: version_id.into(),
            loader: loader.cloned(),
        });
        let mut data = self.version_json(version_id).await?;
        let dir = &self.inner.dir;
        let platform = Platform::current();
        ensure_playable(&data)?;
        let setup = match loader {
            Some(loader) => Some(self.loader_setup(loader, version_id).await?),
            None => None,
        };
        let (profile, installer) = match setup {
            Some(LoaderSetup::Ready(profile)) => (Some(profile), None),
            Some(LoaderSetup::Install(installer)) => {
                (Some(installer.profile.clone()), Some(installer))
            }
            None => (None, None),
        };
        match profile {
            Some(profile) => profile.apply(&mut data),
            None => old_window::replace(&mut data, platform),
        }
        new_macs::fit(&mut data, platform);

        let index_file = data.asset_index.remote_file(dir);
        self.ensure(&index_file).await?;
        let assets: AssetObjects = read_json(index_file.dest.clone()).await?;

        let log_config = self.log_config(&data).await?;
        let (java, java_files) = self
            .choose_java(&data.java_version, loader, settings)
            .await?;

        let client_jar = [data.client_jar(dir)];
        let mut libraries = data.library_downloads(dir, platform)?;
        let natives = data.native_files(dir, platform)?;
        libraries.extend(natives.iter().map(|(file, _)| file.clone()));
        if let Some(installer) = &installer {
            let needed = installer.library_files(dir)?;
            let known: HashSet<_> = libraries.iter().map(|file| file.dest.clone()).collect();
            let new = needed
                .into_iter()
                .filter(|file| !known.contains(&file.dest));
            libraries.extend(new);
        }
        let named_assets = NamedAssets::new(&assets, dir);
        let assets = assets.remote_files(dir);
        let files = TaskFile::all(TaskPartKind::ClientJar, client_jar)
            .chain(TaskFile::all(TaskPartKind::Libraries, libraries))
            .chain(TaskFile::all(TaskPartKind::Assets, assets))
            .chain(TaskFile::all(TaskPartKind::Java, java_files))
            .collect();
        let downloaded = task.ensure_all(files).await?;
        let java = match java {
            ChosenJava::Own(java) => java,
            ChosenJava::Downloaded(java) => {
                let is_new = downloaded.contains(&TaskPartKind::Java);
                self.finish_java(java, is_new).await?
            }
        };
        if let Some(installer) = installer {
            installer.run(self, &java.path, &task).await?;
        }

        task.finish();
        info!("version {version_id} is ready");
        Ok(ReadyVersion {
            version: data,
            java,
            asset_index: index_file.dest,
            named_assets,
            natives: natives
                .into_iter()
                .map(|(file, skipped)| (file.dest, skipped))
                .collect(),
            log_config,
        })
    }
}

#[cfg(test)]
mod test_forb {
    use directories::BaseDirs;

    use crate::{CopyParts, Dir, Forb, InstanceId, PlayOptions};

    fn assert_send<T: std::future::Future + Send + 'static>(_: &T) {}

    #[test]
    fn ensure_send() {
        let root = BaseDirs::new()
            .unwrap()
            .cache_dir()
            .join("Forb")
            .join("TestingSend");

        let forb = Forb::new(Dir::at(&root).unwrap()).unwrap();

        let c1 = forb.clone();
        let wait = async move { c1.wait_for_change(0).await };

        let c3 = forb.clone();
        let id = InstanceId::random();
        let play = async move { c3.play(&id, PlayOptions::default()).await };

        let c4 = forb.clone();
        let id = InstanceId::random();
        let instances = async move {
            c4.refresh_instances().await?;
            c4.create_instance("a", "0", None).await?;
            c4.rename_instance(&id, "b").await?;
            c4.duplicate_instance(&id, "c", CopyParts::default())
                .await?;
            c4.delete_instance(&id).await
        };

        assert_send(&wait);
        assert_send(&play);
        assert_send(&instances);
    }

    #[test]
    fn second_open_fails() {
        let root = BaseDirs::new()
            .unwrap()
            .cache_dir()
            .join("Forb")
            .join("TestingLock");

        let forb1 = Forb::new(Dir::at(&root).unwrap()).unwrap();
        let forb2 = Forb::new(Dir::at(&root).unwrap()).unwrap_err();

        match forb2 {
            crate::ForbError::AlreadyRunning => (),
            e => panic!("{e}"),
        }

        drop(forb1);

        Forb::new(Dir::at(&root).unwrap()).unwrap();
    }
}
