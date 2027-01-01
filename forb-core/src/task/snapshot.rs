//! What the window sees of the running tasks.

use std::time::Duration;

use crate::{InstanceId, Loader};

/// What a task is for, with what tells it apart from others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskKind {
    /// Getting everything that a version of Minecraft needs to start.
    PrepareVersion {
        version_id: String,
        loader: Option<Loader>,
    },
    /// Getting a mod, modpack and so on, with everything it needs.
    InstallProject {
        /// The name to show, usually the one of the project.
        name: String,
    },
    /// Getting a Java alone, e.g., for a server.
    InstallJava { major_version: u32 },
    /// Getting newer versions of an instance's mods.
    UpdateMods {
        instance_id: InstanceId,
        /// How many of them are updated.
        count: usize,
    },
    /// Writing an instance to a file.
    Export {
        /// The name of the instance.
        name: String,
    },
}

/// What a task is doing right now, with counts that start over in each phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskPhase {
    /// Finding out which files are needed, without totals yet.
    Starting,
    /// Hashing the files on disk.
    Checking,
    /// Downloading the files that failed the check.
    Downloading,
    /// Running the mod loader's installer.
    Installing,
}

/// A group of files in a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskPartKind {
    ClientJar,
    Libraries,
    Assets,
    Java,
    /// The steps of a mod loader's installer.
    Loader,
    /// Mods, configs and other files from a platform.
    Content,
}

/// How far one part is in the current phase, where the steps of an installer count as files of
/// one byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskPart {
    pub kind: TaskPartKind,
    pub files_done: u64,
    /// 0 means this phase has nothing to do here.
    pub files_total: u64,
    pub bytes_done: u64,
    /// Without the files whose size nobody says.
    pub bytes_total: u64,
}

impl TaskPart {
    /// A part that has nothing to do yet.
    pub(super) fn empty(kind: TaskPartKind) -> Self {
        Self {
            kind,
            files_done: 0,
            files_total: 0,
            bytes_done: 0,
            bytes_total: 0,
        }
    }

    /// How much of the part is done, from 0 to 1, which is also 1 if there's nothing to do.
    pub fn fraction(&self) -> f64 {
        fraction([self])
    }
}

/// Something Forb is working on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: u64,
    pub kind: TaskKind,
    pub phase: TaskPhase,
    pub parts: Vec<TaskPart>,
    /// Download speed over the last few seconds, or `None` while there's none to show.
    pub bytes_per_second: Option<u64>,
    /// Time left at the current speed, or `None` without one.
    pub time_left: Option<Duration>,
}

impl Task {
    /// Progress of the current phase from 0 to 1, or `None` while there are no totals.
    pub fn fraction(&self) -> Option<f64> {
        (self.phase != TaskPhase::Starting).then(|| fraction(&self.parts))
    }
}

/// Every running task at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TasksSnapshot {
    pub tasks: Vec<Task>,
    /// How many tasks got everything done so far, without cancelled and failed ones.
    pub finished: u64,
    /// How many were cancelled or failed.
    pub unfinished: u64,
}

impl TasksSnapshot {
    /// The first task that prepares a version of Minecraft, with any mod loader.
    pub fn preparing(&self, version: &str) -> Option<&Task> {
        self.first(|kind| {
            matches!(kind, TaskKind::PrepareVersion { version_id, .. } if version_id == version)
        })
    }

    /// The first task that gets a project with this name, for any instance.
    pub fn installing(&self, project: &str) -> Option<&Task> {
        self.first(|kind| matches!(kind, TaskKind::InstallProject { name } if name == project))
    }

    /// The task that updates the mods of an instance.
    pub fn updating(&self, id: &InstanceId) -> Option<&Task> {
        self.first(
            |kind| matches!(kind, TaskKind::UpdateMods { instance_id, .. } if instance_id == id),
        )
    }

    /// The first task of the kind that's wanted.
    fn first(&self, is_wanted: impl Fn(&TaskKind) -> bool) -> Option<&Task> {
        self.tasks.iter().find(|task| is_wanted(&task.kind))
    }

    /// Progress of every task together from 0 to 1, or `None` while there are no totals.
    pub fn fraction(&self) -> Option<f64> {
        let mut counted = self
            .tasks
            .iter()
            .filter(|task| task.phase != TaskPhase::Starting)
            .peekable();
        counted.peek()?;

        Some(fraction(counted.flat_map(|task| &task.parts)))
    }
}

/// How much of all `parts` is done by their bytes, from 0 to 1, which is also 1 without a total.
fn fraction<'a>(parts: impl IntoIterator<Item = &'a TaskPart>) -> f64 {
    let (done, total) = parts.into_iter().fold((0, 0), |(done, total), part| {
        (done + part.bytes_done, total + part.bytes_total)
    });
    if total == 0 {
        return 1.0;
    }

    (done as f64 / total as f64).min(1.0)
}
