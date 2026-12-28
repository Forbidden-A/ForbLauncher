//! The log files of Forb itself.

use std::fs;

use crate::{Dir, ForbResult, if_there::IfThere};

/// How many runs of Forb keep their log.
const KEPT: usize = 5;

impl Dir {
    /// Starts the log of this run, where the newest one is always `forb-0.log`.
    pub fn start_log(&self) -> ForbResult<fs::File> {
        fs::create_dir_all(self.logs())?;
        for age in (1..KEPT).rev() {
            fs::rename(self.own_log(age - 1), self.own_log(age)).if_there()?;
        }
        Ok(fs::File::create(self.own_log(0))?)
    }
}

#[cfg(test)]
mod test_own_log {
    use std::{fs, io::Write};

    use super::KEPT;
    use crate::Dir;

    #[test]
    fn keeps_the_last_logs() {
        let root = tempfile::tempdir().unwrap();
        let dir = Dir::at(root.path()).unwrap();
        for run in 0..KEPT + 2 {
            write!(dir.start_log().unwrap(), "run {run}").unwrap();
        }
        let newest = fs::read_to_string(dir.own_log(0)).unwrap();
        assert_eq!(newest, format!("run {}", KEPT + 1));
        assert_eq!(fs::read_dir(dir.logs()).unwrap().count(), KEPT);
    }
}
