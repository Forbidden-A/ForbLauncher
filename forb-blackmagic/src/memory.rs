//! How much macOS struggles with its memory.

use std::{io, ptr};

/// How full the memory is in macOS's levels, where 1 is normal, 2 a warning and 4 critical.
pub fn pressure() -> io::Result<i32> {
    let mut level: libc::c_int = 0;
    let mut size = size_of_val(&level);
    // SAFETY: The name ends with a zero, and the system writes at most `size` bytes, which
    // `level` has.
    let result = unsafe {
        libc::sysctlbyname(
            c"kern.memorystatus_vm_pressure_level".as_ptr(),
            (&raw mut level).cast(),
            &raw mut size,
            ptr::null_mut(),
            0,
        )
    };
    if result == 0 {
        Ok(level)
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod test_memory {
    #[test]
    fn the_level_is_known() {
        assert!([1, 2, 4].contains(&super::pressure().unwrap()));
    }
}
