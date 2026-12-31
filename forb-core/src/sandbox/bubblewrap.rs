//! Linux's sandbox with bubblewrap, which shows a game only the files that it may use.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs, io,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use command_fds::CommandFdExt;
use rustix::process::{Pid, Signal, getuid, kill_process};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use tracing::{debug, warn};

use super::{
    DISCORD_SOCKETS, OwnFolders,
    profile::{Profile, Rule},
    seccomp,
};
use crate::{ForbError, ForbResult, InstanceId, game::GameFolder};

const PROGRAM: &str = "bwrap";
/// Where it is for someone without a usual `PATH`.
const DEFAULT_PLACES: [&str; 3] = ["/usr/bin", "/usr/local/bin", "/run/current-system/sw/bin"];

/// What every game gets of the system, as far as it's there.
const SYSTEM: [&str; 13] = [
    "/usr",
    "/app",
    "/gnu/store",
    "/nix/store",
    "/run/current-system",
    "/run/opengl-driver",
    "/run/opengl-driver-32",
    "/run/udev",
    "/sys/block",
    "/sys/bus",
    "/sys/class",
    "/sys/dev",
    "/sys/devices",
];
/// Links into `/usr` on most systems, and folders on others.
const SYSTEM_LINKS: [&str; 6] = ["/bin", "/lib", "/lib32", "/lib64", "/libx32", "/sbin"];
/// The parts of `/etc` with nothing about the player.
const SETTINGS: [&str; 34] = [
    "OpenCL",
    "X11",
    "alsa",
    "alternatives",
    "asound.conf",
    "ca-certificates",
    "drirc",
    "egl",
    "fonts",
    "gai.conf",
    "glvnd",
    "group",
    "host.conf",
    "hosts",
    "ld.so.cache",
    "ld.so.conf",
    "ld.so.conf.d",
    "locale.conf",
    "localtime",
    "machine-id",
    "nsswitch.conf",
    "nvidia",
    "openal",
    "os-release",
    "passwd",
    "pipewire",
    "pki",
    "pulse",
    "resolv.conf",
    "ssl",
    "static",
    "timezone",
    "vulkan",
    "zoneinfo",
];
/// Where names of websites are looked up after the network changes.
const RESOLVER: &str = "/run/systemd/resolve";
/// The start of the names of devices for graphics, sound and controllers.
const DEVICES: [&str; 8] = [
    "dri", "input", "kfd", "kgsl-3d0", "mali", "nvidia", "snd", "udmabuf",
];
/// Where NVIDIA's driver looks whether its parts of the kernel are loaded.
const KERNEL_MODULES: &str = "/sys/module";
/// Games log the link if these don't work, and Forb opens it.
const OPENERS: [&str; 3] = ["gio", "kde-open", "xdg-open"];
/// Variables about the screen, the sound and drivers.
const PASSED_VARIABLES: [&str; 14] = [
    "DESKTOP_SESSION",
    "DISPLAY",
    "DRI_PRIME",
    "LD_LIBRARY_PATH",
    "LIBGL_DRIVERS_PATH",
    "PULSE_SERVER",
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "WAYLAND_DISPLAY",
    "XCURSOR_SIZE",
    "XCURSOR_THEME",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_DESKTOP",
    "XDG_SESSION_TYPE",
];
const PASSED_STARTS: [&str; 7] = [
    "MESA_",
    "SDL_",
    "VK_LOADER_",
    "__EGL_",
    "__GL",
    "__NV_",
    "__VK_LAYER_NV_",
];

/// Whether a game gets the variable `name` from Forb.
pub(super) fn is_passed(name: &str) -> bool {
    PASSED_VARIABLES.contains(&name) || PASSED_STARTS.iter().any(|it| name.starts_with(it))
}

/// The folder that the game gets for temporary files.
pub(super) fn own_folders(_id: &InstanceId, folder: &GameFolder) -> ForbResult<OwnFolders> {
    Ok(OwnFolders {
        temp: folder.temp(),
        others: Vec::new(),
    })
}

/// How to start bubblewrap for one game.
pub(super) struct Confinement {
    bubblewrap: PathBuf,
    arguments: Vec<OsString>,
    variables: Vec<(&'static str, OsString)>,
}

impl Confinement {
    /// Fails if bubblewrap doesn't work here, blocking.
    pub(super) fn new(profile: &Profile, _tag: &str, _id: &InstanceId) -> ForbResult<Self> {
        let bubblewrap = find().ok_or(ForbError::NoBubblewrap)?;
        try_out(&bubblewrap)?;
        let runtime = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let mut view = View::new();
        view.system();
        view.devices();
        let mut variables = Vec::new();
        // Players who use another way to sign in don't have one.
        let default = || Path::new("/run/user").join(getuid().as_raw().to_string());
        let inside = runtime.clone().unwrap_or_else(default);
        view.runtime_folder(&inside);
        view.screen(runtime.as_deref(), &inside, &mut variables);
        if let Some(runtime) = &runtime {
            view.sound(runtime);
            view.discord(runtime);
        }
        variables.push(("XDG_RUNTIME_DIR", inside.into()));
        view.rules(profile.rules());
        // Otherwise, files that a game puts elsewhere would seem to be saved.
        view.push(["--remount-ro", "/"]);
        Ok(Self {
            bubblewrap,
            arguments: view.arguments,
            variables,
        })
    }

    /// Starts `program` in the sandbox.
    pub(super) fn command(&self, program: &Path) -> io::Result<Command> {
        let filter = seccomp::file()?;
        let mut command = Command::new(&self.bubblewrap);
        command
            .args(&self.arguments)
            .arg("--seccomp")
            .arg(filter.as_raw_fd().to_string())
            .arg("--")
            .arg(program)
            .preserved_fds(vec![filter.into()]);
        Ok(command)
    }

    /// More variables for the game.
    pub(super) fn variables(&self) -> &[(&'static str, OsString)] {
        &self.variables
    }
}

/// The program, blocking.
fn find() -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let folders = env::split_paths(&path).chain(DEFAULT_PLACES.map(PathBuf::from));
    let mut places = folders.map(|it| it.join(PROGRAM));
    places.find(|it| it.is_absolute() && it.is_file())
}

/// What keeps a game away from other processes.
const APART: [&str; 7] = [
    "--unshare-user",
    "--unshare-pid",
    "--unshare-uts",
    "--unshare-cgroup-try",
    "--new-session",
    "--cap-drop",
    "ALL",
];

/// Some systems don't let programs make a sandbox, blocking.
fn try_out(bubblewrap: &Path) -> ForbResult<()> {
    let output = Command::new(bubblewrap)
        .args(APART)
        .args(["--ro-bind", "/", "/", "--proc", "/proc"])
        .args(["--dev", "/dev", "--", "true"])
        .stdin(Stdio::null())
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    let reason = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    warn!("bubblewrap doesn't work: {reason}");
    Err(ForbError::Sandbox(reason))
}

/// The files that a game sees.
struct View {
    arguments: Vec<OsString>,
}

impl View {
    /// A view with nothing in it, apart from other processes.
    fn new() -> Self {
        let mut view = Self {
            arguments: Vec::new(),
        };
        view.push(APART);
        view
    }

    /// Adds arguments for bubblewrap.
    fn push<T: AsRef<OsStr>>(&mut self, arguments: impl IntoIterator<Item = T>) {
        let arguments = arguments.into_iter().map(|it| it.as_ref().to_owned());
        self.arguments.extend(arguments);
    }

    /// Shows `path` at the same place, if it's there.
    fn show(&mut self, path: impl AsRef<Path>) {
        let path = path.as_ref();
        if path.exists() {
            self.show_at(path, path);
        }
    }

    /// Shows `path` as `inside`, for reading only.
    fn show_at(&mut self, path: &Path, inside: &Path) {
        self.push(["--ro-bind".as_ref(), path, inside]);
    }

    /// Keeps a link into the system, where some programs look at its target.
    fn show_or_link(&mut self, path: &Path) {
        let real = fs::canonicalize(path).unwrap_or_default();
        let is_system = SYSTEM.iter().any(|it| real.starts_with(it));
        match fs::read_link(path) {
            Ok(target) if is_system => self.push(["--symlink".as_ref(), target.as_path(), path]),
            _ => self.show(path),
        }
    }

    /// Shows the parts of the system that every program needs.
    fn system(&mut self) {
        for path in SYSTEM {
            self.show(path);
        }
        for path in SYSTEM_LINKS {
            self.show_or_link(Path::new(path));
        }
        // The settings of a Java can be there, linked from its folder.
        let of_java = names_in("/etc").into_iter();
        let of_java = of_java.filter(|it| it.starts_with("java"));
        for name in SETTINGS.map(String::from).into_iter().chain(of_java) {
            self.show_or_link(&Path::new("/etc").join(name));
        }
        self.show(RESOLVER);
        self.push(["--proc", "/proc", "--tmpfs", "/tmp"]);
        self.push(["--dir", "/var", "--symlink", "/tmp", "/var/tmp"]);

        let path = env::var_os("PATH").unwrap_or_default();
        let folders: Vec<_> = env::split_paths(&path)
            .chain(DEFAULT_PLACES.map(PathBuf::from))
            .filter_map(|it| fs::canonicalize(it).ok())
            .filter(|it| it.starts_with("/usr"))
            .collect();
        for name in OPENERS {
            let mut hidden: Vec<_> = folders
                .iter()
                .map(|it| it.join(name))
                .filter(|it| it.is_file())
                .collect();
            hidden.sort();
            hidden.dedup();
            for path in hidden {
                self.show_at(Path::new("/dev/null"), &path);
            }
        }
    }

    /// Shows the devices for graphics, sound and controllers.
    fn devices(&mut self) {
        self.push(["--dev", "/dev"]);
        for name in names_in("/dev") {
            if DEVICES.iter().any(|it| name.starts_with(it)) {
                let path = Path::new("/dev").join(name);
                self.push(["--dev-bind-try".as_ref(), path.as_path(), &path]);
            }
        }
        for name in names_in(KERNEL_MODULES) {
            if name.starts_with("nvidia") {
                self.show(Path::new(KERNEL_MODULES).join(name));
            }
        }
    }

    /// Makes an empty folder for sockets.
    fn runtime_folder(&mut self, inside: &Path) {
        self.push(["--perms", "0700"]);
        self.push(["--tmpfs".as_ref(), inside]);
    }

    /// Shows Wayland's and X11's sockets, and adds the variables that lead there.
    fn screen(
        &mut self,
        runtime: Option<&Path>,
        inside: &Path,
        variables: &mut Vec<(&'static str, OsString)>,
    ) {
        if let Some(name) = env::var_os("WAYLAND_DISPLAY") {
            // It can also be a whole path.
            let socket = runtime.unwrap_or(Path::new("/")).join(name);
            self.show(socket);
        }

        let display = env::var("DISPLAY").unwrap_or_default();
        let Some(number) = display_number(&display) else {
            self.push(["--unshare-ipc"]);
            return;
        };
        self.show(format!("/tmp/.X11-unix/X{number}"));
        let home = env::var_os("HOME").map(|it| Path::new(&it).join(".Xauthority"));
        let login = env::var_os("XAUTHORITY").map(PathBuf::from).or(home);
        if let Some(login) = login.filter(|it| it.is_file()) {
            let place = inside.join("Xauthority");
            self.show_at(&login, &place);
            variables.push(("XAUTHORITY", place.into()));
        }
    }

    /// Shows the socket that plays sound.
    fn sound(&mut self, runtime: &Path) {
        let pulse = runtime.join("pulse/native");
        if pulse.exists() {
            self.show(pulse);
        } else {
            // Programs can do more there, e.g., use the camera.
            self.show(runtime.join("pipewire-0"));
        }
    }

    /// Shows the sockets of Discord, which are elsewhere if it's from Flathub or Snap.
    fn discord(&mut self, runtime: &Path) {
        for number in 0..DISCORD_SOCKETS {
            let name = format!("discord-ipc-{number}");
            let places = ["", "app/com.discordapp.Discord", "snap.discord"];
            let socket = places.iter().map(|it| runtime.join(it).join(&name));
            if let Some(socket) = socket.into_iter().find(|it| it.exists()) {
                self.show_at(&socket, &runtime.join(name));
            }
        }
    }

    /// Shows what the profile allows, both where it is and where links to it are.
    fn rules(&mut self, rules: &[Rule]) {
        let mut rules: Vec<_> = rules.iter().collect();
        // A folder has to come before what's in it.
        rules.sort_by(|a, b| a.path.cmp(&b.path).then(b.write.cmp(&a.write)));
        let mut shown: Vec<&Rule> = Vec::new();
        for rule in &rules {
            let is_shown = shown
                .iter()
                .any(|it| rule.path.starts_with(&it.path) && (it.write || !rule.write));
            if !is_shown {
                self.bind(rule, &rule.path);
                shown.push(rule);
            }
        }

        let mut places: Vec<&Path> = shown.iter().map(|it| it.path.as_path()).collect();
        rules.sort_by(|a, b| a.given.cmp(&b.given));
        for rule in rules {
            // A link in a folder that the game sees works by itself.
            if !places.iter().any(|it| rule.given.starts_with(it)) {
                self.bind(rule, &rule.given);
                places.push(&rule.given);
            }
        }
    }

    /// Shows what `rule` allows as `inside`.
    fn bind(&mut self, rule: &Rule, inside: &Path) {
        let bind = if rule.write { "--bind" } else { "--ro-bind" };
        self.push([bind.as_ref(), rule.path.as_path(), inside]);
    }
}

/// The sorted names in a folder, or none if it can't be read, blocking.
fn names_in(folder: &str) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries
        .filter_map(|it| it.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// e.g., 1 from ":1.0", or `None` for a screen on another computer.
fn display_number(display: &str) -> Option<u32> {
    let number = display.strip_prefix(':')?;
    number.split('.').next()?.parse().ok()
}

/// The game in the bubblewrap with the number `process`, or `None` if it's still being
/// set up, blocking.
pub(super) fn game_in(process: u32) -> Option<u32> {
    let mut system = System::new().ok()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        false,
        ProcessRefreshKind::nothing().without_tasks(),
    );
    let mut id = sysinfo::Pid::from_u32(process);
    while system.process(id)?.name() == PROGRAM {
        let mut processes = system.processes().values();
        id = processes.find(|it| it.parent() == Some(id))?.pid();
    }
    Some(id.as_u32())
}

/// Ends the game in the bubblewrap with the number `process` right away, blocking.
pub(super) fn end(process: u32) {
    let game = game_in(process).and_then(|it| i32::try_from(it).ok());
    if let Some(game) = game.and_then(Pid::from_raw)
        && let Err(error) = kill_process(game, Signal::KILL)
    {
        debug!("can't end process {process}: {error}");
    }
}
