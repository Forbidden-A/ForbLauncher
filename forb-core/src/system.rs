use std::sync::Mutex;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::{Forb, ForbResult, Sample, lock::lock};

const MB: u64 = 1024 * 1024;
/// What a game uses if nobody says how much it may.
#[cfg(not(target_os = "macos"))]
const USUAL_MEMORY_MB: u32 = 4096;

impl Forb {
    /// How many bytes are free where Forb keeps its files, or `None` if the OS doesn't say.
    pub async fn free_space(&self) -> ForbResult<Option<u64>> {
        let forb = self.clone();
        blocking::unblock(move || free_space(forb.inner.dir.root())).await
    }
}

/// How busy this computer is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComputerLoad {
    /// How much of all cores, from 0 to 1.
    pub cpu: f32,
    /// In bytes.
    pub used_memory: u64,
    pub total_memory: u64,
}

/// Remembers the last look, which a processor's load is compared with.
#[derive(Debug, Default)]
pub(crate) struct ComputerMeter(Mutex<Option<System>>);

impl ComputerMeter {
    /// `None` if the OS doesn't say, blocking.
    pub(crate) fn measure(&self) -> Option<ComputerLoad> {
        let mut system = lock(&self.0);
        if system.is_none() {
            *system = System::new().ok();
        }
        let system = system.as_mut()?;
        system.refresh_cpu_usage();
        system.refresh_memory();
        Some(ComputerLoad {
            cpu: (system.global_cpu_usage() / 100.).clamp(0., 1.),
            used_memory: system.used_memory(),
            total_memory: system.total_memory(),
        })
    }
}

impl Forb {
    /// How busy this computer was since the last call, if the OS says that.
    pub async fn computer_load(&self) -> Option<ComputerLoad> {
        let forb = self.clone();
        blocking::unblock(move || forb.inner.computer.measure()).await
    }
}

/// Measures one process.
pub(crate) struct ProcessMeter {
    /// `None` if the OS says nothing about processes.
    system: Option<System>,
    process: Pid,
    cores: f32,
}

impl ProcessMeter {
    pub(crate) fn new(process: u32) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            system: System::new().ok(),
            process: Pid::from_u32(process),
            cores: cores as f32,
        }
    }

    /// What the process took since the last call, or `None` once it's gone, blocking.
    pub(crate) fn measure(&mut self) -> Option<Sample> {
        let what = ProcessRefreshKind::nothing().with_cpu().with_memory();
        let wanted = ProcessesToUpdate::Some(&[self.process]);
        let system = self.system.as_mut()?;
        system.refresh_processes_specifics(wanted, true, what);
        let found = system.process(self.process)?;
        Some(Sample {
            cpu: (found.cpu_usage() / 100. / self.cores).clamp(0., 1.),
            memory: found.memory(),
        })
    }
}

#[cfg(unix)]
pub(crate) fn free_space(folder: &std::path::Path) -> ForbResult<Option<u64>> {
    let found = rustix::fs::statvfs(folder).map_err(std::io::Error::from)?;
    Ok(Some(found.f_bavail * found.f_frsize))
}

#[cfg(windows)]
pub(crate) fn free_space(folder: &std::path::Path) -> ForbResult<Option<u64>> {
    use windows::{Win32::Storage::FileSystem::GetDiskFreeSpaceExW, core::HSTRING};

    let mut free = 0;
    // SAFETY: The system only writes the number.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&raw mut free), None, None) }
        .map_err(std::io::Error::from)?;
    Ok(Some(free))
}

/// How much memory this computer has, or `None` if the OS doesn't say.
#[cfg(target_os = "macos")]
pub fn total_memory_mb() -> Option<u64> {
    Some(objc2_foundation::NSProcessInfo::processInfo().physicalMemory() / MB)
}

/// How much memory this computer has, or `None` if the OS doesn't say.
#[cfg(target_os = "linux")]
pub fn total_memory_mb() -> Option<u64> {
    let info = rustix::system::sysinfo();
    let bytes = info.totalram * u64::from(info.mem_unit);
    Some(bytes / MB)
}

/// How much memory this computer has, or `None` if the OS doesn't say.
#[cfg(windows)]
pub fn total_memory_mb() -> Option<u64> {
    memory().map(|it| it.ullTotalPhys / MB)
}

#[cfg(windows)]
fn memory() -> Option<windows::Win32::System::SystemInformation::MEMORYSTATUSEX> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut memory = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: The system writes as many bytes as `dwLength` says.
    unsafe { GlobalMemoryStatusEx(&raw mut memory) }.ok()?;
    Some(memory)
}

/// Whether a game that may use `wanted_mb` would slow the whole computer down now.
#[cfg(target_os = "macos")]
pub(crate) fn is_memory_low(_wanted_mb: Option<u32>) -> bool {
    // The system says 1 for normal, 2 for a warning, which is common, and 4 for critical.
    let mut level: libc::c_int = 0;
    let mut size = size_of_val(&level);
    // SAFETY: The system writes at most `size` bytes, which `level` has.
    let result = unsafe {
        libc::sysctlbyname(
            c"kern.memorystatus_vm_pressure_level".as_ptr(),
            (&raw mut level).cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    result == 0 && level >= 4
}

/// Whether a game that may use `wanted_mb` would slow the whole computer down now.
#[cfg(not(target_os = "macos"))]
pub(crate) fn is_memory_low(wanted_mb: Option<u32>) -> bool {
    let free_kb = free_memory_kb();
    // Java rarely uses all that it may.
    let wanted_kb = u64::from(wanted_mb.unwrap_or(USUAL_MEMORY_MB)) * 1024 * 7 / 10;
    free_kb.is_some_and(|free| free < wanted_kb)
}

/// Whether this computer runs on a battery right now, blocking.
#[cfg(target_os = "macos")]
pub(crate) fn is_on_battery() -> bool {
    let output = std::process::Command::new("/usr/bin/pmset")
        .args(["-g", "batt"])
        .output();
    output.is_ok_and(|it| String::from_utf8_lossy(&it.stdout).contains("'Battery Power'"))
}

#[cfg(target_os = "linux")]
fn free_memory_kb() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let free = info
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?;
    free.trim_end_matches("kB").trim().parse().ok()
}

#[cfg(windows)]
fn free_memory_kb() -> Option<u64> {
    memory().map(|it| it.ullAvailPhys / 1024)
}

/// Whether this computer runs on a battery right now.
#[cfg(windows)]
pub(crate) fn is_on_battery() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: The system only writes what `power` has space for.
    let result = unsafe { GetSystemPowerStatus(&raw mut power) };
    // It says 1 when plugged in, and 255 if it doesn't know.
    result.is_ok() && power.ACLineStatus == 0
}

/// Whether this computer runs on a battery right now, blocking.
#[cfg(target_os = "linux")]
pub(crate) fn is_on_battery() -> bool {
    let supplies = std::fs::read_dir("/sys/class/power_supply")
        .into_iter()
        .flatten()
        .flatten();
    let read = |path: std::path::PathBuf| std::fs::read_to_string(path).unwrap_or_default();
    let mut has_battery = false;
    for supply in supplies.map(|it| it.path()) {
        match read(supply.join("type")).trim() {
            "Mains" if read(supply.join("online")).trim() == "1" => return false,
            // A mouse has one too.
            "Battery" if read(supply.join("scope")).trim() != "Device" => has_battery = true,
            _ => {}
        }
    }
    has_battery
}

#[cfg(test)]
mod test_system {
    use futures::executor::block_on;

    use super::{ProcessMeter, total_memory_mb};

    #[test]
    fn a_computer_has_some_memory() {
        assert!((256..64 * 1024 * 1024).contains(&total_memory_mb().unwrap()));
    }

    #[test]
    fn measures_the_computer_and_a_process() {
        let (_root, forb) = crate::testing::forb();
        let load = block_on(forb.computer_load()).unwrap();
        assert!((0. ..=1.).contains(&load.cpu));
        assert!(load.used_memory > 0 && load.used_memory < load.total_memory);

        let mut own = ProcessMeter::new(std::process::id());
        assert!(own.measure().unwrap().memory > 0);
        assert!(ProcessMeter::new(u32::MAX - 1).measure().is_none());
    }

    #[test]
    fn a_disk_has_some_space() {
        let (_root, forb) = crate::testing::forb();
        assert!(block_on(forb.free_space()).unwrap().unwrap() > 0);
    }
}
