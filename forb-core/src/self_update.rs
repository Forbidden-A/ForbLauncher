//! Newer versions of Forb itself, from its releases on GitHub.

#[cfg(windows)]
use std::path::PathBuf;
use std::{env, fs, path::Path};

use serde::Deserialize;
use tracing::info;
#[cfg(windows)]
use tracing::warn;
#[cfg(windows)]
use windows_registry::CURRENT_USER;

#[cfg(windows)]
use crate::archive::unzip;
use crate::{
    Forb, ForbError, ForbResult, Hash, NetworkError, PageText,
    dir::{app, runs_as_copy},
    download::RemoteFile,
    http::ApiBody,
    signature,
    trash::{move_to_trash, take_out},
};

/// Where GitHub tells the newest release.
const RELEASES: &str = "https://api.github.com/repos/Forbidden-A/ForbLauncher/releases/latest";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A newer version of Forb.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForbUpdate {
    pub version: String,
    pub notes: PageText,
    /// The address of its page.
    pub page: String,
    /// `None` if there's no file for this computer.
    file: Option<UpdateFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UpdateFile {
    name: String,
    url: String,
    sha256: String,
    size: u64,
    /// The address of its signature.
    signature: String,
}

impl ForbUpdate {
    /// Whether `install_forb_update` can do it, or only the player.
    pub fn can_install(&self) -> bool {
        self.file.is_some() && app().is_some() && signature::has_key()
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    /// e.g., "sha256:0123...".
    digest: Option<String>,
}

/// What orders versions: their numbers, whether it's a release, and the number of a beta.
fn numbers(version: &str) -> (Vec<u32>, bool, Vec<u32>) {
    let version = version.trim_start_matches('v');
    let version = version.split('+').next().unwrap_or(version);
    let (release, beta) = version.split_once('-').unwrap_or((version, ""));
    let numbers = |text: &str| text.split('.').filter_map(|it| it.parse().ok()).collect();
    (numbers(release), beta.is_empty(), numbers(beta))
}

impl Forb {
    /// Looks for a newer version of Forb, or `None` if this is the newest one.
    pub async fn find_forb_update(&self) -> ForbResult<Option<ForbUpdate>> {
        let newest = self.inner.network.ask_json(RELEASES, ApiBody::None);
        let release: Release = match newest.await {
            // There's no release yet.
            Err(ForbError::Network(NetworkError::BadStatus { status: 404, .. })) => {
                return Ok(None);
            }
            release => release?,
        };
        if numbers(&release.tag_name) <= numbers(VERSION) {
            return Ok(None);
        }

        info!("there's a newer Forb: {}", release.tag_name);
        let kind = if cfg!(target_os = "linux") {
            "AppImage"
        } else {
            "zip"
        };
        let wanted = format!("{}-{}.{kind}", env::consts::OS, env::consts::ARCH);
        let assets = &release.assets;
        let file = assets.iter().find_map(|it| {
            let sha256 = it.digest.as_ref()?.strip_prefix("sha256:")?.to_owned();
            let signature_name = format!("{}.minisig", it.name);
            let signature = assets.iter().find(|it| it.name == signature_name)?;
            it.name.ends_with(&wanted).then(|| UpdateFile {
                name: it.name.clone(),
                url: it.browser_download_url.clone(),
                sha256,
                size: it.size,
                signature: signature.browser_download_url.clone(),
            })
        });
        Ok(Some(ForbUpdate {
            version: release.tag_name.trim_start_matches('v').to_owned(),
            notes: PageText::Markdown(release.body.unwrap_or_default()),
            page: release.html_url,
            file,
        }))
    }

    /// Replaces Forb's app with a newer version for the next start, moving the old one to the
    /// Trash.
    pub async fn install_forb_update(&self, update: &ForbUpdate) -> ForbResult<()> {
        let (Some(file), Some(app)) = (&update.file, app()) else {
            return Err(ForbError::UnsupportedOs);
        };
        if runs_as_copy() {
            return Err(ForbError::RunsAsCopy);
        }
        let zip = self.inner.dir.staging().join(&file.name);
        let remote = RemoteFile {
            expected_hash: Some(Hash::sha256(&file.sha256)),
            expected_size: Some(file.size),
            ..RemoteFile::new(&file.name, &file.url, zip.clone())
        };
        let signature = self
            .inner
            .network
            .ask(&file.signature, ApiBody::None)
            .await?;
        self.ensure(&remote).await?;
        let purpose = format!("Forb {}", update.version);
        #[cfg(windows)]
        let version = update.version.clone();
        blocking::unblock(move || {
            signature::check(&fs::read(&zip)?, &signature, &purpose)?;
            swap(&zip, &app)?;
            #[cfg(windows)]
            note_version(&version, &app);
            Ok::<_, ForbError>(())
        })
        .await?;
        info!("Forb {} is ready for the next start", update.version);
        Ok(())
    }
}

/// Puts the app in `zip` in the place of `app`, blocking.
#[cfg(target_os = "macos")]
fn swap(zip: &Path, app: &Path) -> ForbResult<()> {
    use std::{ffi::OsStr, process};

    let folder = app.parent().unwrap_or(app);
    let staged = tempfile::Builder::new()
        .prefix(".forb-update.")
        .tempdir_in(folder)?;
    let run = |program: &str, arguments: &[&OsStr]| {
        let status = process::Command::new(program).args(arguments).status()?;
        let failed = || ForbError::BrokenUpdate(format!("{program}: {status}"));
        status.success().then_some(()).ok_or_else(failed)
    };
    // Unlike the zip crate, it keeps what a signature needs.
    let ditto = [
        "-x".as_ref(),
        "-k".as_ref(),
        zip.as_ref(),
        staged.path().as_ref(),
    ];
    run("/usr/bin/ditto", &ditto)?;
    let mut apps = fs::read_dir(staged.path())?.flatten().map(|it| it.path());
    let new = apps
        .find(|it| it.extension() == Some("app".as_ref()))
        .ok_or_else(|| ForbError::BrokenUpdate("there's no app in it".into()))?;
    let verify = [
        "--verify".as_ref(),
        "--deep".as_ref(),
        "--strict".as_ref(),
        new.as_ref(),
    ];
    run("/usr/bin/codesign", &verify)?;
    replace(&new, app)?;
    let _ = fs::remove_file(zip);
    Ok(())
}

/// Puts what's in `zip` in the place of the program `app` and the files next to it,
/// blocking.
#[cfg(windows)]
fn swap(zip: &Path, app: &Path) -> ForbResult<()> {
    let folder = app.parent().unwrap_or(app);
    let staged = tempfile::Builder::new()
        .prefix(".forb-update.")
        .tempdir_in(folder)?;
    unzip(zip, staged.path())?;
    let new = staged.path().join("forb.exe");
    if !new.is_file() {
        return Err(ForbError::BrokenUpdate("there's no forb.exe in it".into()));
    }
    // Windows only lets a program that runs be moved, not replaced.
    replace(&new, app)?;
    for file in fs::read_dir(staged.path())?.flatten() {
        fs::rename(file.path(), folder.join(file.file_name()))?;
    }
    let _ = fs::remove_file(zip);
    Ok(())
}

/// Changes the version in the list of installed apps, if the installer put `app` there.
#[cfg(windows)]
fn note_version(version: &str, app: &Path) {
    const LISTED: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Forb";

    let Ok(listed) = CURRENT_USER.options().read().write().open(LISTED) else {
        return;
    };
    let folder = listed.get_string("InstallLocation").map(PathBuf::from);
    if folder.is_ok_and(|it| Some(it.as_path()) == app.parent())
        && let Err(error) = listed.set_string("DisplayVersion", version)
    {
        warn!("can't change the version in the list of apps: {error}");
    }
}

/// Puts the AppImage `new` in the place of `app`, blocking.
#[cfg(target_os = "linux")]
fn swap(new: &Path, app: &Path) -> ForbResult<()> {
    use std::os::unix::fs::PermissionsExt;

    let staged = tempfile::Builder::new()
        .prefix(".forb-update.")
        .tempdir_in(app.parent().unwrap_or(app))?;
    let ready = staged.path().join("forb");
    fs::copy(new, &ready)?;
    fs::set_permissions(&ready, fs::Permissions::from_mode(0o755))?;
    replace(&ready, app)?;
    let _ = fs::remove_file(new);
    Ok(())
}

/// Moves `app` to the Trash and `new` to its place, blocking.
fn replace(new: &Path, app: &Path) -> ForbResult<()> {
    let old = move_to_trash(app)?;
    if let Err(error) = fs::rename(new, app) {
        if let Some(old) = old {
            take_out(&old, app)?;
        }
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod test_self_update {
    use super::numbers;

    #[test]
    fn compares_versions() {
        assert!(numbers("v0.10.0") > numbers("0.9.3"));
        assert!(numbers("v1.2.3-beta.2") < numbers("1.2.3"));
        assert!(numbers("1.2.3-beta.2") > numbers("v1.2.3-beta.1"));
        assert!(numbers("1.2.4-beta.1") > numbers("1.2.3"));
        assert_eq!(numbers("v1.2.3+4"), numbers("1.2.3"));
    }

    /// The first program that it finds on Windows runs while it's replaced.
    #[cfg(windows)]
    #[test]
    fn replaces_a_program_that_runs() {
        use std::{env, fs, process::Command};

        use super::swap;
        use crate::archive::Archive;

        let root = tempfile::tempdir().unwrap();
        let (app, zip) = (root.path().join("forb.exe"), root.path().join("new.zip"));
        let system = env::var("SystemRoot").unwrap();
        fs::copy(format!(r"{system}\System32\PING.EXE"), &app).unwrap();
        fs::write(root.path().join("THIRD_PARTY_NOTICES.txt"), "old").unwrap();
        let mut running = Command::new(&app)
            .args(["-n", "30", "127.0.0.1"])
            .spawn()
            .unwrap();

        let mut archive = Archive::new(&zip).unwrap();
        archive.text("THIRD_PARTY_NOTICES.txt", "new").unwrap();
        archive.finish().unwrap();
        assert!(swap(&zip, &app).is_err() && app.is_file());

        let mut archive = Archive::new(&zip).unwrap();
        archive.text("forb.exe", "new").unwrap();
        archive.text("THIRD_PARTY_NOTICES.txt", "new").unwrap();
        archive.finish().unwrap();
        let swapped = swap(&zip, &app);
        let was_running = running.try_wait().unwrap().is_none();
        running.kill().unwrap();
        running.wait().unwrap();
        swapped.unwrap();
        assert!(was_running);
        for file in ["forb.exe", "THIRD_PARTY_NOTICES.txt"] {
            assert_eq!(fs::read_to_string(root.path().join(file)).unwrap(), "new");
        }
    }
}
