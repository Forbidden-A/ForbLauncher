//! One Forb at a time, where a second one hands over what it should open.

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::{
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    path::{PathBuf, absolute},
    time::Duration,
};

use forb_core::Dir;
use futures::channel::mpsc::UnboundedSender;
use tracing::{info, warn};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

use crate::ui::run_in_background;

/// How long a Forb that hangs can keep another one waiting.
const PATIENCE: Duration = Duration::from_secs(2);

/// Gives the arguments to the Forb that's already running, or returns `false` without one,
/// blocking.
pub(crate) fn hand_over(arguments: &[PathBuf]) -> bool {
    let Ok(dir) = Dir::installed() else {
        return false;
    };
    let Ok(mut other) = UnixStream::connect(dir.socket()) else {
        return false;
    };
    // The other one can run in another folder.
    let arguments = arguments.iter().map(|argument| match argument.exists() {
        true => absolute(argument).unwrap_or_else(|_| argument.clone()),
        false => argument.clone(),
    });
    let arguments: Vec<_> = arguments.map(PathBuf::into_os_string).collect();
    let sent = other
        .set_write_timeout(Some(PATIENCE))
        .and_then(|()| other.write_all(arguments.join(OsStr::new("\0")).as_encoded_bytes()));
    sent.is_ok()
}

/// Sends what other Forbs hand over to `file_sender`, needing the lock of Forb's folder,
/// blocking.
pub(crate) fn listen(file_sender: UnboundedSender<Vec<PathBuf>>) {
    let listener = Dir::installed().map(|it| it.socket()).map(|socket| {
        // The one of a Forb that crashed.
        let _ = fs::remove_file(&socket);
        UnixListener::bind(socket)
    });
    let listener = match listener {
        Ok(Ok(listener)) => listener,
        Ok(Err(error)) => return warn!("other Forbs can't hand over files: {error}"),
        Err(error) => return warn!("other Forbs can't hand over files: {error}"),
    };
    run_in_background("hand-over", move || {
        for other in listener.incoming() {
            match other.and_then(|it| read(&it)) {
                Ok(paths) => {
                    info!("another Forb handed over {} paths", paths.len());
                    if file_sender.unbounded_send(paths).is_err() {
                        return;
                    }
                }
                Err(error) => warn!("can't read what another Forb hands over: {error}"),
            }
        }
    });
}

/// Reads the paths that another Forb sent.
fn read(mut other: &UnixStream) -> io::Result<Vec<PathBuf>> {
    other.set_read_timeout(Some(PATIENCE))?;
    let mut bytes = Vec::new();
    other.read_to_end(&mut bytes)?;
    let paths = bytes.split(|it| *it == 0).filter(|it| !it.is_empty());
    Ok(paths.filter_map(path).collect())
}

/// The path in `bytes`.
#[cfg(unix)]
fn path(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;

    Some(OsStr::from_bytes(bytes).into())
}

/// The path in `bytes`, or `None` for the rare names that aren't Unicode.
#[cfg(windows)]
fn path(bytes: &[u8]) -> Option<PathBuf> {
    String::from_utf8(bytes.to_vec()).ok().map(Into::into)
}
