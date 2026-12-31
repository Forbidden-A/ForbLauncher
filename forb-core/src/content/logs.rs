//! The game's log files and crash reports.

use std::{
    cmp::Reverse,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::json;
use tracing::info;

use super::entries;
use crate::{Forb, ForbError, ForbResult, InstanceId, game::Redactor, http::ApiBody};

/// The address from <https://api.mclo.gs>.
const UPLOAD: &str = "https://api.mclo.gs/1/log";
/// The most that the site takes, in bytes.
const MAX_UPLOAD: usize = 10 * 1024 * 1024;
/// Only this much of the end of a log is read, in bytes.
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Game,
    /// A crash report of the game or of Java.
    Crash,
}

/// A log or crash report of an instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFile {
    pub kind: LogKind,
    pub name: String,
    pub path: PathBuf,
    pub written_at: SystemTime,
    pub size: u64,
}

/// What the site answers, which is either of these.
#[derive(Debug, Deserialize)]
struct Uploaded {
    url: Option<String>,
    error: Option<String>,
}

/// The game's logs and crash reports, newest first, blocking.
fn list(minecraft: &Path) -> ForbResult<Vec<LogFile>> {
    let mut logs = Vec::new();
    let folders = [
        (LogKind::Game, "logs"),
        (LogKind::Crash, "crash-reports"),
        // Java itself crashed.
        (LogKind::Crash, ""),
    ];
    for (kind, folder) in folders {
        for (path, name) in entries(&minecraft.join(folder))? {
            let is_log = match folder {
                "logs" => name.ends_with(".log") || name.ends_with(".log.gz"),
                "crash-reports" => name.ends_with(".txt"),
                _ => name.starts_with("hs_err_pid") && name.ends_with(".log"),
            };
            // Links can point to nothing.
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            if is_log && metadata.is_file() {
                logs.push(LogFile {
                    kind,
                    name,
                    path,
                    written_at: metadata.modified()?,
                    size: metadata.len(),
                });
            }
        }
    }
    logs.sort_by_key(|it| Reverse(it.written_at));
    Ok(logs)
}

/// The last `most` bytes of `file`, blocking.
fn read_end(mut file: impl Read, most: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while file.by_ref().take(most as u64).read_to_end(&mut bytes)? > 0 {
        let extra = bytes.len().saturating_sub(most);
        bytes.drain(..extra);
    }
    Ok(bytes)
}

impl Forb {
    /// The logs and crash reports of this instance, newest first.
    pub async fn logs(&self, id: &InstanceId) -> ForbResult<Vec<LogFile>> {
        let minecraft = self.find_instance(id).await?.minecraft_folder();
        blocking::unblock(move || list(&minecraft)).await
    }

    /// The text at the end of a log, without what the player shouldn't share.
    pub async fn read_log(&self, log: &LogFile) -> ForbResult<String> {
        let path = log.path.clone();
        let redactor = Redactor::for_accounts_of(self);
        blocking::unblock(move || {
            let file = File::open(&path)?;
            let bytes = if path.extension().is_some_and(|it| it == "gz") {
                read_end(GzDecoder::new(file), MAX_BYTES)?
            } else {
                read_end(file, MAX_BYTES)?
            };
            let text = String::from_utf8_lossy(&bytes).into_owned();
            Ok(redactor.apply(text))
        })
        .await
    }

    /// Uploads the end of a log to mclo.gs, without what the player shouldn't share, returning an
    /// address that everyone can open.
    pub async fn upload_log(&self, text: &str) -> ForbResult<String> {
        let text = Redactor::for_accounts_of(self).apply(text.to_owned());
        let start = text.len().saturating_sub(MAX_UPLOAD);
        let content = &text[text.ceil_char_boundary(start)..];
        let body = ApiBody::Json(json!({ "content": content, "source": "Forb" }));
        let uploaded: Uploaded = self.inner.network.ask_json(UPLOAD, body).await?;
        let refused = || ForbError::UploadRefused(uploaded.error.unwrap_or_default());
        let address = uploaded.url.ok_or_else(refused)?;
        info!("uploaded a log");
        Ok(address)
    }
}

#[cfg(test)]
mod test_logs {
    use std::{fs, io::Write};

    use flate2::{Compression, write::GzEncoder};
    use futures::executor::block_on;

    use super::{LogKind, read_end};
    use crate::testing::{add, forb};

    #[test]
    fn lists_and_reads_logs() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |to| {
            fs::create_dir(to.join("logs"))?;
            fs::create_dir(to.join("crash-reports"))?;
            fs::write(to.join("logs/latest.log"), "hello")?;
            let packed = fs::File::create(to.join("logs/old.log.gz"))?;
            GzEncoder::new(packed, Compression::default()).write_all(b"older")?;
            fs::write(to.join("logs/telemetry.json"), "")?;
            fs::write(to.join("crash-reports/crash.txt"), "")?;
            fs::write(to.join("hs_err_pid7.log"), "")?;
            fs::write(to.join("other.log"), "")?;
            #[cfg(unix)]
            std::os::unix::fs::symlink("/gone", to.join("logs/gone.log"))?;
            Ok(())
        });
        let mut logs = block_on(forb.logs(&mine.id)).unwrap();
        logs.sort_by_key(|it| it.name.clone());
        let found: Vec<_> = logs.iter().map(|it| (&*it.name, it.kind)).collect();
        let expected = [
            ("crash.txt", LogKind::Crash),
            ("hs_err_pid7.log", LogKind::Crash),
            ("latest.log", LogKind::Game),
            ("old.log.gz", LogKind::Game),
        ];
        assert_eq!(found, expected);
        assert_eq!(block_on(forb.read_log(&logs[2])).unwrap(), "hello");
        assert_eq!(block_on(forb.read_log(&logs[3])).unwrap(), "older");
    }

    #[test]
    fn keeps_the_end_of_a_long_log() {
        assert_eq!(read_end(&b"0123456789"[..], 4).unwrap(), b"6789");
        assert_eq!(read_end(&b"01234567"[..], 4).unwrap(), b"4567");
        assert_eq!(read_end(&b"012"[..], 4).unwrap(), b"012");
    }
}
