//! Which system calls a game in the sandbox can't make, as a program for Linux's kernel.

use std::{
    fs::File,
    io::{self, Seek, Write},
};

use libc::{ENOSYS, EPERM, c_long};
use rustix::fs::{MemfdFlags, memfd_create};

/// What a step can do, as the codes of the kernel's filters.
const LOAD: u16 = 0x20;
const IS_EQUAL: u16 = 0x15;
const IS_AT_LEAST: u16 = 0x35;
const HAS_BITS: u16 = 0x45;
const RETURN: u16 = 0x06;

/// Where the kernel puts the number of the call, the kind of processor and the first
/// argument.
const NUMBER: u32 = 0;
const PROCESSOR: u32 = 4;
const FIRST_ARGUMENT: u32 = 16;

/// How a call can end, where the last one gets the number of an error.
const ALLOW: u32 = 0x7fff_0000;
const FAIL_WITH: u32 = 0x0005_0000;
/// What the kernel calls 64-bit programs of this processor.
#[cfg(target_arch = "x86_64")]
const OWN_PROCESSOR: u32 = 0xc000_003e;
#[cfg(target_arch = "aarch64")]
const OWN_PROCESSOR: u32 = 0xc000_00b7;
/// Calls of 32-bit programs on 64-bit processors start here.
const FOREIGN: u32 = 0x4000_0000;

/// The calls that fail as something that isn't allowed.
const REFUSED: [c_long; 19] = [
    // Forb would follow a link that points out of the game's folder.
    libc::SYS_symlinkat,
    // Other views of the files.
    libc::SYS_chroot,
    libc::SYS_fsconfig,
    libc::SYS_fsmount,
    libc::SYS_fsopen,
    libc::SYS_fspick,
    libc::SYS_mount,
    libc::SYS_move_mount,
    libc::SYS_open_tree,
    libc::SYS_pivot_root,
    libc::SYS_setns,
    libc::SYS_umount2,
    libc::SYS_unshare,
    // The kernel's own keyring.
    libc::SYS_add_key,
    libc::SYS_keyctl,
    libc::SYS_request_key,
    // Parts of the kernel that games don't need.
    libc::SYS_bpf,
    libc::SYS_perf_event_open,
    libc::SYS_userfaultfd,
];
/// Programs use something older if the kernel doesn't know these.
const UNKNOWN: [c_long; 2] = [
    // Its arguments can't be checked.
    libc::SYS_clone3,
    // It can make most other calls.
    libc::SYS_io_uring_setup,
];

/// One step of the program.
struct Step {
    code: u16,
    /// How many steps to skip if the comparison is true.
    yes: u8,
    /// How many to skip if it isn't.
    no: u8,
    value: u32,
}

/// A step that doesn't compare anything.
fn step(code: u16, value: u32) -> Step {
    compare(code, value, 0, 0)
}

/// A step that skips `yes` or `no` steps, depending on the answer.
fn compare(code: u16, value: u32, yes: u8, no: u8) -> Step {
    Step {
        code,
        yes,
        no,
        value,
    }
}

/// Every step, which refuses some calls and pretends not to know others.
fn program() -> Vec<Step> {
    let refuse = || step(RETURN, FAIL_WITH | EPERM as u32);
    let pretend = || step(RETURN, FAIL_WITH | ENOSYS as u32);
    let mut steps = vec![
        step(LOAD, PROCESSOR),
        compare(IS_EQUAL, OWN_PROCESSOR, 1, 0),
        pretend(),
        step(LOAD, NUMBER),
        compare(IS_AT_LEAST, FOREIGN, 0, 1),
        pretend(),
    ];
    for call in UNKNOWN {
        steps.extend([compare(IS_EQUAL, call as u32, 0, 1), pretend()]);
    }
    for call in REFUSED {
        steps.extend([compare(IS_EQUAL, call as u32, 0, 1), refuse()]);
    }
    #[cfg(target_arch = "x86_64")]
    steps.extend([compare(IS_EQUAL, libc::SYS_symlink as u32, 0, 1), refuse()]);
    // A new process is fine, but not one that's an administrator of its own.
    steps.extend([
        compare(IS_EQUAL, libc::SYS_clone as u32, 0, 3),
        step(LOAD, FIRST_ARGUMENT),
        compare(HAS_BITS, libc::CLONE_NEWUSER as u32, 0, 1),
        refuse(),
        step(RETURN, ALLOW),
    ]);
    steps
}

/// A file in memory with the program, which closes when another program starts.
pub(super) fn file() -> io::Result<File> {
    let mut file = File::from(memfd_create("forb-seccomp", MemfdFlags::CLOEXEC)?);
    for step in program() {
        file.write_all(&step.code.to_ne_bytes())?;
        file.write_all(&[step.yes, step.no])?;
        file.write_all(&step.value.to_ne_bytes())?;
    }
    file.rewind()?;
    Ok(file)
}
