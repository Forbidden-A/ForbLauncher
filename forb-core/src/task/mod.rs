//! Tasks, which show the player how far something is that takes a while, and download its files.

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

/// Every running task, and how the earlier ones ended.
#[derive(Debug, Default)]
pub(crate) struct Tasks {
    next_id: AtomicU64,
    /// How many tasks got everything done.
    finished: AtomicU64,
    /// How many were cancelled or failed.
    unfinished: AtomicU64,
    running: Mutex<Vec<RunningTask>>,
}

/// A task as long as its handle lives.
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

    /// What the window sees of the task, with its speed at `now`.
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

    /// Adds a task that lasts until the handle is dropped, which counts as cancelled or failed
    /// without `finish`.
    pub(crate) fn start_task(&self, kind: TaskKind) -> TaskHandle {
        let id = self.inner.tasks.next_id.fetch_add(1, Ordering::Relaxed);
        self.change_tasks(|tasks| {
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

    /// Changes the running tasks, and tells the window.
    fn change_tasks(&self, change: impl FnOnce(&mut Vec<RunningTask>)) {
        self.inner.change(&self.inner.tasks.running, change);
    }
}

/// A file and the part of the task it counts for.
pub(crate) struct TaskFile {
    pub(crate) part: TaskPartKind,
    pub(crate) file: RemoteFile,
}

impl TaskFile {
    /// All of `files`, counting for `part`.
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
    /// Removes the task, and counts how it ended.
    fn drop(&mut self) {
        let tasks = &self.forb.inner.tasks;
        let count = if self.is_finished {
            &tasks.finished
        } else {
            &tasks.unfinished
        };
        count.fetch_add(1, Ordering::SeqCst);
        self.forb
            .change_tasks(|tasks| tasks.retain(|task| task.id != self.id));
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
        let states = self.check_all(&files).await?;
        let count = |wanted| states.iter().filter(|&&state| state == wanted).count();
        let missing = count(FileState::Missing);
        let wrong_size = count(FileState::WrongSize);
        let wrong_hash = count(FileState::WrongHash);

        let mut to_download: Vec<_> = files
            .into_iter()
            .zip(states)
            .filter(|(_, state)| *state != FileState::Valid)
            .map(|(file, _)| file)
            .collect();
        let parts: HashSet<_> = to_download.iter().map(|file| file.part).collect();
        if to_download.is_empty() {
            return Ok(parts);
        }
        to_download.sort_by_key(|file| Reverse(file.size()));

        let megabytes = to_download.iter().map(TaskFile::size).sum::<u64>() as f64 / 1e6;
        info!(
            "downloading {} with {megabytes:.1} MB: {missing} missing, {wrong_size} of the wrong size, {wrong_hash} damaged",
            counted(to_download.len(), "file")
        );
        self.download_all(&to_download).await?;
        Ok(parts)
    }

    /// Checks what's there of each file, in the order of `files`.
    async fn check_all(&self, files: &[TaskFile]) -> ForbResult<Vec<FileState>> {
        self.start_phase(TaskPhase::Checking, files);
        let checks = files.iter().map(|file| async move {
            let state = file.file.check(&self.forb).await?;
            self.progress(file.part).finish_file(file.size());
            Ok(state)
        });
        try_join_all(checks).await
    }

    /// Downloads every file, failing at the end if one of them did.
    async fn download_all(&self, files: &[TaskFile]) -> ForbResult<()> {
        self.start_phase(TaskPhase::Downloading, files);
        let downloads = files.iter().map(|file| async move {
            let progress = self.progress(file.part);
            let ensured = file.file.ensure(&self.forb, Some(progress)).await;
            match ensured.map_err(|error| with_name(error, file))? {
                // Another task got it first without counting it here.
                Ensured::AlreadyValid => progress.finish_file(file.size()),
                // Its bytes were counted as they arrived.
                Ensured::Downloaded { .. } | Ensured::NotModified => progress.finish_file(0),
            }
            Ok(())
        });
        join_all(downloads).await.into_iter().collect()
    }

    /// Starts `phase` with every count at zero and `files` as the new totals.
    fn start_phase(&self, phase: TaskPhase, files: &[TaskFile]) {
        self.change(|task| {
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

    /// Starts running a mod loader's installer, whose steps count as files of one byte.
    pub(crate) fn start_steps(&self, count: usize) {
        self.start_phase(TaskPhase::Installing, &[]);
        self.change(|task| {
            let part = task.part(TaskPartKind::Loader);
            part.files_total = count as u64;
            part.bytes_total = count as u64;
        });
    }

    /// Counts one step of the mod loader's installer as done.
    pub(crate) fn finish_step(&self) {
        self.progress(TaskPartKind::Loader).finish_file(1);
    }

    /// The progress of one part.
    fn progress(&self, part: TaskPartKind) -> PartProgress<'_> {
        PartProgress { task: self, part }
    }

    /// Changes the task, and tells the window.
    fn change(&self, change: impl FnOnce(&mut RunningTask)) {
        self.forb.change_tasks(|tasks| {
            if let Some(task) = tasks.iter_mut().find(|task| task.id == self.id) {
                change(task);
            }
        });
    }
}

/// `error` with the name of its `file`, if that's a mod or the like that came damaged or that the
/// server refused, as its address says nothing to the player.
fn with_name(error: ForbError, file: &TaskFile) -> ForbError {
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
    /// Counts one more file, and those of its `bytes` that weren't counted yet.
    fn finish_file(&self, bytes: u64) {
        self.task.change(|task| {
            let part = task.part(self.part);
            part.files_done += 1;
            part.bytes_done += bytes;
        });
    }

    /// Starts counting the bytes of one attempt to download the file.
    pub(crate) fn start_attempt(self) -> AttemptProgress<'a> {
        AttemptProgress {
            progress: self,
            bytes: 0,
        }
    }
}

/// The bytes of one attempt to download a file, taken back on drop without `keep`.
pub(crate) struct AttemptProgress<'a> {
    progress: PartProgress<'a>,
    bytes: u64,
}

impl AttemptProgress<'_> {
    /// Counts bytes that arrived.
    pub(crate) fn add(&mut self, bytes: u64) {
        self.bytes += bytes;
        self.progress.task.change(|task| {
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
    /// Takes back the bytes of an attempt that failed.
    fn drop(&mut self) {
        if self.bytes > 0 {
            self.progress.task.change(|task| {
                task.part(self.progress.part).bytes_done -= self.bytes;
            });
        }
    }
}
