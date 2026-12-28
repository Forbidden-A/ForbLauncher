//! A game or command that runs, and what it writes.

use std::{
    collections::HashSet,
    convert::Infallible,
    ffi::OsString,
    io, mem,
    path::{Path, PathBuf},
    process::ExitStatus,
    time::{Duration, Instant, SystemTime},
};

use async_io::Timer;
use async_process::{Child, Command, Stdio};
use futures::{
    AsyncRead,
    channel::oneshot,
    future::{Either, join, pending, select},
    io::BufReader,
    pin_mut,
};
use tracing::{debug, info, warn};

use super::{
    GameEnd, MAX_LOG_ENTRIES, RunningGame, crash,
    left::GameNote,
    link,
    log::{self, GameLogEntry, GameLogLevel, GameLogSource},
    redactor::Redactor,
    session::{JavaLine, SpikeCause, Watched, lag_in},
    shell,
};
use crate::{
    Forb, ForbError, ForbResult, InstanceId,
    content::Suspects,
    game::log::LogParser,
    lines::next_line,
    lock::lock,
    sandbox::{Reports, game_in},
};

/// How long to wait for the last output once the game is gone.
const LAST_OUTPUT_WAIT: Duration = Duration::from_millis(500);

/// How long the system can take to tell what the sandbox blocked.
const REPORT_WAIT: Duration = Duration::from_secs(1);

/// How many different things the sandbox can block before Forb stops listening.
const MAX_REPORTS: usize = 1000;

/// How many errors in the log to look at for the mod that caused one.
const MAX_ERRORS: usize = 5;

/// Every version since 1.7 writes this right before its main menu shows.
const READY: &str = "Sound engine started";

/// Who writes about the sandbox in a game's log.
pub(super) const SANDBOX: &str = "Sandbox";

/// Waits until a program is gone, and shortly for the rest of its `output`, which something
/// else can keep open.
async fn ended(
    status: impl Future<Output = io::Result<ExitStatus>>,
    output: impl Future,
) -> io::Result<ExitStatus> {
    pin_mut!(status, output);
    match select(status, output).await {
        Either::Left((status, output)) => {
            select(output, Timer::after(LAST_OUTPUT_WAIT)).await;
            status
        }
        Either::Right((_, status)) => status.await,
    }
}

/// A game in the snapshot, removed on drop.
pub(super) struct GameHandle {
    pub(super) forb: Forb,
    pub(super) id: u64,
    /// The `minecraft` folder of a sandboxed game.
    pub(super) sandboxed_in: Option<PathBuf>,
    /// Where to note the process, for a Forb that starts later.
    pub(super) noted_in: Option<PathBuf>,
}

impl Drop for GameHandle {
    fn drop(&mut self) {
        self.forb
            .update_games(|games| games.retain(|running| running.game.id != self.id));
    }
}

impl GameHandle {
    pub(super) fn update<T: Default>(&self, change: impl FnOnce(&mut RunningGame) -> T) -> T {
        self.forb.update_games(|games| {
            games
                .iter_mut()
                .find(|running| running.game.id == self.id)
                .map(change)
                .unwrap_or_default()
        })
    }

    /// Like `run`, and remembers what the sandbox blocks.
    pub(super) async fn run_and_watch(
        &self,
        command: Command,
        quit_asked: oneshot::Receiver<()>,
        redactor: &Redactor,
        id: &InstanceId,
        reports: Option<Reports>,
    ) -> ForbResult<ExitStatus> {
        let run = self.run(command, quit_asked, redactor);
        let Some(reports) = reports else {
            return run.await;
        };

        let watch = self.watch(reports, redactor, id);
        pin_mut!(run, watch);
        match select(run, watch).await {
            Either::Left((status, watch)) => {
                select(watch, Timer::after(REPORT_WAIT)).await;
                status
            }
            Either::Right(((), run)) => run.await,
        }
    }

    /// Remembers what the sandbox blocks, until nobody reports anymore.
    async fn watch(&self, mut reports: Reports, redactor: &Redactor, id: &InstanceId) {
        let mut seen = HashSet::new();
        // Files, whether they were to be changed, and nobody knows yet by whom.
        let mut unexplained = Vec::new();
        while seen.len() < MAX_REPORTS {
            let next = reports.next();
            pin_mut!(next);
            let pause = if unexplained.is_empty() {
                Timer::never()
            } else {
                // The error can come after the report.
                Timer::after(REPORT_WAIT)
            };
            let report = match select(next, pause).await {
                Either::Left((Some(report), _)) => report,
                Either::Left((None, _)) => break,
                Either::Right(_) => {
                    self.explain(mem::take(&mut unexplained), redactor, id)
                        .await;
                    continue;
                }
            };
            if !seen.insert(report.clone()) {
                continue;
            }

            let mut level = GameLogLevel::Debug;
            if let Some((path, write)) = report.file() {
                match self.forb.note_blocked(id, path, write, None).await {
                    Ok(true) => {
                        level = GameLogLevel::Warn;
                        unexplained.push((path.to_path_buf(), write));
                    }
                    Ok(false) => {}
                    Err(error) => warn!("can't remember what the sandbox blocked: {error}"),
                }
            }
            let entry = log::Parsed {
                time: None,
                source: Some(GameLogSource {
                    level,
                    logger: SANDBOX.into(),
                    thread: SANDBOX.into(),
                }),
                text: format!("blocked {} {}", report.operation, report.target),
            };
            self.log([entry], redactor);
        }
        self.explain(unexplained, redactor, id).await;
    }

    /// Looks in the log for the mods that wanted these files.
    async fn explain(&self, files: Vec<(PathBuf, bool)>, redactor: &Redactor, id: &InstanceId) {
        let Some(minecraft) = &self.sandboxed_in else {
            return;
        };
        for (path, write) in files {
            let errors = self.errors_about(&path, redactor);
            let mods = minecraft.join("mods");
            let suspect = blocking::unblock(move || {
                let suspects = Suspects::read(&mods).ok()?;
                errors.iter().find_map(|it| suspects.in_trace(it))
            });
            if let Some(found) = suspect.await {
                let noted = self.forb.note_blocked(id, &path, write, Some(found.name));
                if let Err(error) = noted.await {
                    warn!("can't remember who wanted a blocked file: {error}");
                }
            }
        }
    }

    /// The newest errors in the log that name `path`.
    fn errors_about(&self, path: &Path, redactor: &Redactor) -> Vec<String> {
        // Entries are redacted too.
        let name = redactor.apply(path.display().to_string());
        let games = lock(&self.forb.inner.games.running);
        let own = games.iter().find(|it| it.game.id == self.id);
        let entries = own.into_iter().flat_map(|it| it.log.iter().rev());
        let errors = entries.filter(|it| it.text.contains("\n\tat ") && it.text.contains(&name));
        errors.take(MAX_ERRORS).map(|it| it.text.clone()).collect()
    }

    /// Runs one of the player's own commands, whose output goes to the log.
    pub(super) async fn run_command(
        &self,
        command: &str,
        variables: &[(&str, OsString)],
        redactor: &Redactor,
    ) -> ForbResult<()> {
        if command.trim().is_empty() {
            return Ok(());
        }
        let failed = |reason: String| ForbError::CommandFailed {
            command: command.into(),
            reason,
        };

        info!("running '{command}'");
        let mut process = shell::shell(command)?;
        process
            .envs(variables.iter().cloned())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut process = process.spawn().map_err(|it| failed(it.to_string()))?;
        let output = join(
            self.read_output(process.stdout.take(), redactor),
            self.read_output(process.stderr.take(), redactor),
        );
        let status = ended(process.status(), output).await?;
        if status.success() {
            Ok(())
        } else {
            Err(failed(status.to_string()))
        }
    }

    /// Runs `command` until it ends, and collects its output.
    pub(super) async fn run(
        &self,
        mut command: Command,
        quit_asked: oneshot::Receiver<()>,
        redactor: &Redactor,
    ) -> ForbResult<ExitStatus> {
        let mut process = Process(command.spawn()?);
        // It holds the lock, which now belongs to the game alone.
        drop(command);
        let started_at = SystemTime::now();
        self.update(|running| {
            running.game.started_at = Some(started_at);
            running.watched = Watched::new();
        });
        let id = process.0.id();
        info!("game {} started, process {id}", self.id);
        if let Some(path) = self.noted_in.clone() {
            let noted = blocking::unblock(move || GameNote::save(&path, id, started_at));
            if let Err(error) = noted.await {
                warn!("can't note which process the game is: {error}");
            }
        }

        let output = join(
            self.read_output(process.0.stdout.take(), redactor),
            self.read_output(process.0.stderr.take(), redactor),
        );
        let ended = ended(process.0.status(), output);
        let quit = async {
            if quit_asked.await.is_ok() {
                process.quit();
            }
        };
        let meanwhile = async {
            join(quit, self.measure(id)).await;
            pending::<Infallible>().await
        };
        pin_mut!(ended, meanwhile);

        match select(ended, meanwhile).await {
            Either::Left((status, _)) => Ok(status?),
            Either::Right((never, _)) => match never {},
        }
    }

    /// Adds everything `output` says to the log until it closes or fails.
    async fn read_output(&self, output: Option<impl AsyncRead + Unpin>, redactor: &Redactor) {
        let Some(output) = output else { return };
        let mut output = BufReader::new(output);
        let mut parser = LogParser::default();
        let mut line = Vec::new();

        while let Ok(true) = next_line(&mut output, &mut line).await {
            let text = String::from_utf8_lossy(&line);
            let text = text.trim_end_matches('\r');
            if let Some(java) = JavaLine::read(text) {
                if let JavaLine::Pause(took) = java {
                    self.update(|it| it.watched.note_pause(took, SpikeCause::Java));
                }
                continue;
            }
            let parsed = parser.push(text);
            self.find_links(&parsed);
            self.log(parsed, redactor);
        }
        self.log(parser.finish(), redactor);
    }

    /// Keeps the links that a sandboxed game couldn't open, blocking shortly.
    fn find_links(&self, parsed: &[log::Parsed]) {
        let Some(minecraft) = &self.sandboxed_in else {
            return;
        };
        let events = parsed.iter().filter(|it| it.source.is_some());
        for link in events.filter_map(|it| link::wanted(&it.text, minecraft)) {
            if !lock(&self.forb.inner.games.links).add(link, Instant::now()) {
                debug!("the game wants to open too many links");
            }
        }
    }

    pub(super) fn log(&self, parsed: impl IntoIterator<Item = log::Parsed>, redactor: &Redactor) {
        let mut parsed = parsed.into_iter().peekable();
        if parsed.peek().is_none() {
            return;
        }

        self.update(|running| {
            for entry in parsed {
                if running.game.ready_at.is_none() && entry.text.contains(READY) {
                    running.game.ready_at = Some(SystemTime::now());
                }
                if let Some(behind) = lag_in(&entry.text) {
                    running.watched.note_pause(behind, SpikeCause::World);
                }
                if running.log.len() == MAX_LOG_ENTRIES {
                    running.log.pop_front();
                }
                running.log.push_back(GameLogEntry {
                    number: running.next_entry,
                    time: entry.time.unwrap_or_else(SystemTime::now),
                    source: entry.source,
                    text: redactor.apply(entry.text),
                });
                running.next_entry += 1;
            }
        });
    }

    /// Takes the log, and looks there for why the game crashed.
    pub(super) async fn end(&self, exit_code: Option<i32>, mods: PathBuf) -> GameEnd {
        let log = self.take_log();
        let was_stopped = self.update(|running| running.game.quitting);
        let (log, crash) = blocking::unblock(move || {
            if exit_code == Some(0) || was_stopped {
                return (log, None);
            }
            let reason = crash::reason(&log, &mods).unwrap_or_else(|error| {
                warn!("can't look why the game crashed: {error}");
                None
            });
            (log, reason)
        })
        .await;
        if let Some(reason) = &crash {
            info!("the game crashed because of {reason:?}");
        }
        GameEnd {
            game_id: self.id,
            exit_code,
            was_stopped,
            crash,
            log,
        }
    }

    pub(super) fn take_log(&self) -> Vec<GameLogEntry> {
        self.update(|running| mem::take(&mut running.log).into())
    }
}

/// A running process, asked to quit on drop.
struct Process(Child);

impl Process {
    /// Asks it to save and quit, or ends a game that has no window, blocking shortly.
    fn quit(&mut self) {
        if !ask_to_quit(self.0.id()) {
            let _ = self.0.kill();
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if matches!(self.0.try_status(), Ok(None)) {
            self.quit();
        }
    }
}

/// Lets the game that `process` started save its worlds first, unlike `kill`, returning
/// whether that's possible, blocking shortly.
#[cfg(unix)]
pub(super) fn ask_to_quit(process: u32) -> bool {
    use rustix::process::{Pid, Signal, kill_process};

    let process = game_in(process).unwrap_or(process);
    if let Some(pid) = i32::try_from(process).ok().and_then(Pid::from_raw) {
        let _ = kill_process(pid, Signal::TERM);
    }
    true
}

/// Closes the windows of the game that `process` started as the player would, so that it
/// saves its worlds, returning whether it has any, blocking shortly.
#[cfg(windows)]
pub(super) fn ask_to_quit(process: u32) -> bool {
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM, WPARAM},
            UI::WindowsAndMessaging::{
                EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
            },
        },
        core::BOOL,
    };

    struct Search {
        process: u32,
        found: bool,
    }

    unsafe extern "system" fn close(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `EnumWindows` hands over the search that it got, which nothing else uses.
        unsafe {
            let search = &mut *(search.0 as *mut Search);
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&raw mut process));
            if process == search.process && IsWindowVisible(window).as_bool() {
                let closed = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
                search.found |= closed.is_ok();
            }
        }
        true.into()
    }

    let mut search = Search {
        process: game_in(process).unwrap_or(process),
        found: false,
    };
    // SAFETY: The search lives until every window was looked at.
    let _ = unsafe { EnumWindows(Some(close), LPARAM(&raw mut search as isize)) };
    search.found
}
