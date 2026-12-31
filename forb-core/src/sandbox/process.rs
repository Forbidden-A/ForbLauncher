//! Finding the game among the programs that a sandbox starts.

use std::ffi::OsStr;

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

/// The first program below `process` that isn't called `starter`, which only starts the game, or
/// `None` if it isn't there yet, blocking.
pub(super) fn started_by(process: u32, starter: &OsStr) -> Option<u32> {
    let mut system = System::new().ok()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        false,
        ProcessRefreshKind::nothing().without_tasks(),
    );
    let mut id = sysinfo::Pid::from_u32(process);
    while system.process(id)?.name() == starter {
        let mut processes = system.processes().values();
        // Windows adds one for the output of programs without a window.
        id = processes
            .find(|it| it.parent() == Some(id) && it.name() != "conhost.exe")?
            .pid();
    }
    Some(id.as_u32())
}
