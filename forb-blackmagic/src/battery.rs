//! Whether a computer with Windows is plugged in.

use std::io;

use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use crate::windows_error::failed;

/// Whether this computer runs on its battery now.
pub fn is_used() -> io::Result<bool> {
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: The system only writes what `power` has space for.
    unsafe { GetSystemPowerStatus(&raw mut power) }.map_err(failed)?;
    // It says 1 when plugged in, and 255 if it doesn't know.
    Ok(power.ACLineStatus == 0)
}

#[cfg(test)]
mod test_battery {
    #[test]
    fn the_system_answers() {
        super::is_used().unwrap();
    }
}
