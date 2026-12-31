//! Tasks, which show the player how far something is that takes a while.

use std::{
    cmp::Reverse,
    collections::HashSet,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use futures::future::{join_all, try_join_all};
use tracing::info;

mod snapshot;
mod speed;
#[cfg(test)]
mod test_task;

pub use snapshot::{Task, TaskKind, TaskPart, TaskPartKind, TaskPhase, TasksSnapshot};

use crate::{
    Forb, ForbError, ForbResult, NetworkError,
    counted::counted,
    download::{Ensured, FileState, RemoteFile},
    lock::lock,
    task::speed::Speed,
};

/// Every running task.
#[derive(Debug, Default)]
pub(crate) struct Tasks {
    next_id: AtomicU64,
    finished: AtomicU64,
    unfinished: AtomicU64,
    running: Mutex<Vec<RunningTask>>,
}

#[derive(Debug)]
struct RunningTask {
    id: u64,
    kind: TaskKind,
    phase: TaskPhase,
    parts: Vec<TaskPart>,
    speed: Speed,
}

impl RunningTask {
    /// The part of `kind`, added if missing.
    fn part(&mut self, kind: TaskPartKind) -> &mut TaskPart {
        let index = match self.parts.iter().position(|part| part.kind == kind) {
            Some(index) => index,
            None => {
                self.parts.push(TaskPart::empty(kind));
                self.parts.len() - 1
            }
        };
        &mut self.parts[index]
    }

    /// What the window sees of the task.
    fn snapshot(&self, now: Instant) -> Task {
        let bytes_per_second = (self.phase == TaskPhase::Downloading)
            .then(|| self.speed.per_second(now))
            .flatten();
        let bytes_left: u64 = self
            .parts
            .iter()
            .map(|part| part.bytes_total.saturating_sub(part.bytes_done))
            .sum();

        Task {
            id: self.id,
            kind: self.kind.clone(),
            phase: self.phase,
            parts: self.parts.clone(),
            bytes_per_second,
            time_left: bytes_per_second
                .filter(|&speed| speed > 0)
                .map(|speed| Duration::from_secs(bytes_left.div_ceil(speed))),
        }
    }
}

impl Forb {
    /// A copy of every running task.
    pub fn tasks(&self) -> TasksSnapshot {
        let now = Instant::now();
        let running = lock(&self.inner.tasks.running);
        let tasks = running.iter().map(|task| task.snapshot(now)).collect();
        drop(running);
        let finished = self.inner.tasks.finished.load(Ordering::SeqCst);
        let unfinished = self.inner.tasks.unfinished.load(Ordering::SeqCst);
        TasksSnapshot {
            tasks,
            finished,
            unfinished,
        }
    }

    /// Adds a task that lasts until the handle is dropped.
    pub(crate) fn start_task(&self, kind: TaskKind) -> TaskHandle {
        let id = self.inner.tasks.next_id.fetch_add(1, Ordering::Relaxed);
        self.update_tasks(|tasks| {
            tasks.push(RunningTask {
                id,
                kind,
                phase: TaskPhase::Starting,
                parts: Vec::new(),
                speed: Speed::new(Instant::now()),
            });
        });

        TaskHandle {
            forb: self.clone(),
            id,
            is_finished: false,
        }
    }

    /// Changes the snapshot of the tasks.
    fn update_tasks(&self, change: impl FnOnce(&mut Vec<RunningTask>)) {
        self.inner.change(&self.inner.tasks.running, change);
    }
}

/// A file and the part of the task it counts for.
pub(crate) struct TaskFile {
    pub(crate) part: TaskPartKind,
    pub(crate) file: RemoteFile,
}

impl TaskFile {
    /// Every file in `files`, counting for `part`.
    pub(crate) fn all(
        part: TaskPartKind,
        files: impl IntoIterator<Item = RemoteFile>,
    ) -> impl Iterator<Item = Self> {
        files.into_iter().map(move |file| Self { part, file })
    }

    /// How many bytes the file has, or 0 if nobody says.
    fn size(&self) -> u64 {
        self.file.expected_size.unwrap_or(0)
    }
}

/// A running task, removed on drop.
pub(crate) struct TaskHandle {
    forb: Forb,
    id: u64,
    is_finished: bool,
}

impl Drop for TaskHandle {
    /// Removes the task from the snapshot, and counts how it ended.
    fn drop(&mut self) {
        let tasks = &self.forb.inner.tasks;
        let count = if self.is_finished {
            &tasks.finished
        } else {
            &tasks.unfinished
        };
        count.fetch_add(1, Ordering::SeqCst);
        self.forb
            .update_tasks(|tasks| tasks.retain(|task| task.id != self.id));
    }
}

impl TaskHandle {
    /// Ends the task, and counts it as done.
    pub(crate) fn finish(mut self) {
        self.is_finished = true;
    }

    /// Checks every file, then downloads the ones that failed, the biggest first, returning
    /// the parts that had something to download.
    pub(crate) async fn ensure_all(
        &self,
        files: Vec<TaskFile>,
    ) -> ForbResult<HashSet<TaskPartKind>> {
        self.start_phase(TaskPhase::Checking, &files);
        let checks: Vec<_> = files
            .iter()
            .map(|file| async move {
                let progress = self.progress(file.part);
                let state = file.file.check(&self.forb).await?;
                progress.finish_file(file.size());
                ForbResult::Ok(state)
            })
            .collect();
        let states = try_join_all(checks).await?;

        let count = |wanted| states.iter().filter(|&&state| state == wanted).count();
        let missing = count(FileState::Missing);
        let wrong_size = count(FileState::WrongSize);
        let wrong_hash = count(FileState::WrongHash);

        let mut files: Vec<_> = files
            .into_iter()
            .zip(states)
            .filter(|(_, state)| *state != FileState::Valid)
            .map(|(file, _)| file)
            .collect();
        let parts: HashSet<_> = files.iter().map(|file| file.part).collect();
        if files.is_empty() {
            return Ok(parts);
        }
        files.sort_by_key(|file| Reverse(file.size()));

        let megabytes = files.iter().map(TaskFile::size).sum::<u64>() as f64 / 1e6;
        info!(
            "downloading {} with {megabytes:.1} MB: {missing} missing, {wrong_size} of the wrong size, {wrong_hash} damaged",
            counted(files.len(), "file")
        );
        self.start_phase(TaskPhase::Downloading, &files);
        let downloads: Vec<_> = files
            .iter()
            .map(|file| async move {
                let progress = self.progress(file.part);
                let ensured = file.file.ensure(self.forb.clone(), Some(progress));
                match ensured.await.map_err(|it| named(it, file))? {
                    // Another task got it first without counting it here.
                    Ensured::AlreadyValid => progress.finish_file(file.size()),
                    _ => progress.finish_file(0),
                }
                ForbResult::Ok(())
            })
            .collect();

        // One failed file doesn't stop the others.
        join_all(downloads)
            .await
            .into_iter()
            .collect::<ForbResult<()>>()?;
        Ok(parts)
    }

    /// Starts every count over, with `files` as the new totals.
    fn start_phase(&self, phase: TaskPhase, files: &[TaskFile]) {
        self.update(|task| {
            task.phase = phase;
            task.speed = Speed::new(Instant::now());
            for part in &mut task.parts {
                *part = TaskPart::empty(part.kind);
            }
            for file in files {
                let part = task.part(file.part);
                part.files_total += 1;
                part.bytes_total += file.size();
            }
        });
    }

    /// Starts the last phase, whose steps have no files and count like bytes.
    pub(crate) fn start_steps(&self, count: usize) {
        self.start_phase(TaskPhase::Installing, &[]);
        self.update(|task| {
            let part = task.part(TaskPartKind::Loader);
            part.files_total = count as u64;
            part.bytes_total = count as u64;
        });
    }

    /// Counts one step of installing a mod loader as done.
    pub(crate) fn finish_step(&self) {
        self.progress(TaskPartKind::Loader).finish_file(1);
    }

    /// The progress of one part.
    fn progress(&self, part: TaskPartKind) -> PartProgress<'_> {
        PartProgress { task: self, part }
    }

    /// Changes the task, if it's still in the snapshot.
    fn update(&self, callback: impl FnOnce(&mut RunningTask)) {
        self.forb.update_tasks(|tasks| {
            if let Some(task) = tasks.iter_mut().find(|task| task.id == self.id) {
                callback(task);
            }
        });
    }
}

/// `error` with the name of a mod or the like, whose address says nothing to the player.
fn named(error: ForbError, file: &TaskFile) -> ForbError {
    let is_damaged = match &error {
        _ if file.part != TaskPartKind::Content => return error,
        ForbError::HashMismatch { .. } => true,
        ForbError::Network(NetworkError::BadStatus { .. }) => false,
        _ => return error,
    };
    ForbError::FileFailed {
        name: file.file.name.clone(),
        is_damaged,
        reason: error.to_string(),
    }
}

/// Counts what one file adds to its part.
#[derive(Clone, Copy)]
pub(crate) struct PartProgress<'a> {
    task: &'a TaskHandle,
    part: TaskPartKind,
}

impl<'a> PartProgress<'a> {
    /// Counts one more file, and `bytes` that weren't counted yet.
    fn finish_file(&self, bytes: u64) {
        self.task.update(|task| {
            let part = task.part(self.part);
            part.files_done += 1;
            part.bytes_done += bytes;
        });
    }

    /// Counts one download attempt.
    pub(crate) fn start_attempt(self) -> AttemptProgress<'a> {
        AttemptProgress {
            progress: self,
            bytes: 0,
        }
    }
}

/// Bytes of one download attempt, taken back on drop unless it's kept.
pub(crate) struct AttemptProgress<'a> {
    progress: PartProgress<'a>,
    bytes: u64,
}

impl AttemptProgress<'_> {
    /// Counts bytes that arrived.
    pub(crate) fn add(&mut self, bytes: u64) {
        self.bytes += bytes;
        self.progress.task.update(|task| {
            task.part(self.progress.part).bytes_done += bytes;
            task.speed.add(Instant::now(), bytes);
        });
    }

    /// Lets the bytes count for good, as the file is whole.
    pub(crate) fn keep(mut self) {
        self.bytes = 0;
    }
}

impl Drop for AttemptProgress<'_> {
    /// Takes back the bytes of a file that failed.
    fn drop(&mut self) {
        if self.bytes > 0 {
            self.progress.task.update(|task| {
                task.part(self.progress.part).bytes_done -= self.bytes;
            });
        }
    }
}
