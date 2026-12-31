//! Cancelling the tasks that the progress bar shows.

use forb_core::{AccountId, InstanceId, PlayState, Task, TaskKind};
use gpui_kit::*;

use super::{Install, InstallKey, Store};

/// What the player stops together with a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stopper {
    Creating,
    Play(InstanceId),
    PlayBeside(InstanceId, AccountId),
    Updates(InstanceId),
    Install(InstallKey),
}

impl Store {
    /// How `task` can be stopped, or `None` if it has to finish.
    pub(crate) fn stopper(&self, task: &Task) -> Option<Stopper> {
        match &task.kind {
            TaskKind::UpdateMods { instance_id, .. } => {
                let updates = self.installing.updates.get(instance_id);
                let is_ours = updates.is_some_and(|it| it.installing());
                is_ours.then(|| Stopper::Updates(instance_id.clone()))
            }
            TaskKind::PrepareVersion { version_id, loader } => {
                let is_new = self
                    .making
                    .creating
                    .as_ref()
                    .is_some_and(|it| it.version_id == *version_id && it.loader == *loader);
                if is_new {
                    return Some(Stopper::Creating);
                }
                let is_preparing = |it| matches!(it, PlayState::Preparing(..));
                let instances = self.instances.instances.iter();
                let mut fitting =
                    instances.filter(|it| it.version_id == *version_id && it.loader == *loader);
                fitting.find_map(|instance| {
                    if is_preparing(self.play_state(&instance.id)) {
                        return Some(Stopper::Play(instance.id.clone()));
                    }
                    let beside = self.playing_beside(&instance.id).into_iter();
                    let mut beside = beside
                        .filter(|account| is_preparing(self.state_beside(&instance.id, account)));
                    Some(Stopper::PlayBeside(instance.id.clone(), beside.next()?))
                })
            }
            TaskKind::InstallProject { name } => {
                let mut fitting = self.installing.installs.iter().filter(
                    |(_, it)| matches!(it, Install::Running { name: its, .. } if its == name),
                );
                Some(Stopper::Install(fitting.next()?.0.clone()))
            }
            TaskKind::InstallJava { .. } | TaskKind::Export { .. } => None,
        }
    }

    /// Stops a task the way that `stopper` found for it.
    pub(crate) fn stop_task(&mut self, stopper: &Stopper, cx: &mut Context<Self>) {
        match stopper {
            Stopper::Creating => self.cancel_creating(cx),
            Stopper::Play(id) => self.stop(id, cx),
            Stopper::PlayBeside(id, account) => self.stop_beside(id, account, cx),
            Stopper::Updates(id) => self.cancel_updates(id, cx),
            Stopper::Install(key) => self.cancel_install(key, cx),
        }
    }
}
