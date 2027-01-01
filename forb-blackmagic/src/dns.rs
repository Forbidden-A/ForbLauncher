//! What the system's DNS says about a name.

use std::io::{self, ErrorKind};

#[cfg(unix)]
pub use unix::answer;
#[cfg(windows)]
pub use windows::services;

#[cfg(unix)]
mod unix {
    use std::ffi::{CString, c_char, c_int};

    use super::{ErrorKind, io};

    /// The class of records that everything on the internet has.
    const INTERNET: c_int = 1;
    /// How many bytes an answer can have.
    const SPACE: usize = 4096;

    /// The whole answer about the records of a `kind` that `name` has, or `NotFound` if there
    /// are none, blocking.
    pub fn answer(name: &str, kind: u16) -> io::Result<Vec<u8>> {
        let name = CString::new(name)?;
        let mut answer = vec![0; SPACE];
        let length = ask(&name, kind, &mut answer)?;
        match usize::try_from(length) {
            Ok(length) => {
                answer.truncate(length);
                Ok(answer)
            }
            Err(_) => Err(reason(&answer)),
        }
    }

    /// Why there are no records, which the start of a failed answer says.
    fn reason(answer: &[u8]) -> io::Error {
        let (is_answer, code) = (answer[2] & 0x80 != 0, answer[3] & 0x0f);
        match code {
            _ if !is_answer => io::Error::other("no DNS server answered"),
            // It has only others, or doesn't exist.
            0 | 3 => ErrorKind::NotFound.into(),
            _ => io::Error::other(format!("the DNS server answered with error {code}")),
        }
    }

    /// Fills `answer`, returning how long it is, or -1.
    #[cfg(not(target_os = "macos"))]
    fn ask(name: &CString, kind: u16, answer: &mut [u8]) -> io::Result<c_int> {
        #[link(name = "resolv")]
        unsafe extern "C" {
            /// Asks about a name, with a state that each thread has for itself.
            fn res_query(
                name: *const c_char,
                class: c_int,
                kind: c_int,
                answer: *mut u8,
                size: c_int,
            ) -> c_int;
        }

        let size = c_int::try_from(answer.len()).map_err(io::Error::other)?;
        // SAFETY: `name` ends with a zero, `answer` has space for `size` bytes, and each
        // thread has a state of its own.
        Ok(unsafe {
            res_query(
                name.as_ptr(),
                INTERNET,
                kind.into(),
                answer.as_mut_ptr(),
                size,
            )
        })
    }

    /// Fills `answer`, returning how long it is, or -1.
    #[cfg(target_os = "macos")]
    fn ask(name: &CString, kind: u16, answer: &mut [u8]) -> io::Result<c_int> {
        let size = c_int::try_from(answer.len()).map_err(io::Error::other)?;
        let mut state = State::new()?;
        // SAFETY: `state` is ready, `name` ends with a zero, and `answer` has space for `size`
        // bytes.
        Ok(unsafe {
            res_nquery(
                &raw mut *state.0,
                name.as_ptr(),
                INTERNET,
                kind.into(),
                answer.as_mut_ptr(),
                size,
            )
        })
    }

    /// Space for a state, which is more than the 552 bytes of `struct __res_state` in macOS's `resolv.h`.
    #[cfg(target_os = "macos")]
    type RawState = [u64; 128];

    #[cfg(target_os = "macos")]
    #[link(name = "resolv")]
    unsafe extern "C" {
        /// Fills a state with the system's settings.
        #[link_name = "res_9_ninit"]
        fn res_ninit(state: *mut RawState) -> c_int;
        /// Asks about a name with an own state.
        #[link_name = "res_9_nquery"]
        fn res_nquery(
            state: *mut RawState,
            name: *const c_char,
            class: c_int,
            kind: c_int,
            answer: *mut u8,
            size: c_int,
        ) -> c_int;
        /// Frees what a state holds.
        #[link_name = "res_9_ndestroy"]
        fn res_ndestroy(state: *mut RawState);
    }

    /// What one question needs, as older versions of macOS have only one for all threads.
    #[cfg(target_os = "macos")]
    struct State(Box<RawState>);

    #[cfg(target_os = "macos")]
    impl State {
        /// Reads the system's settings.
        fn new() -> io::Result<Self> {
            let mut state = Box::new([0; 128]);
            // SAFETY: The state has enough space, and is full of zeros as it has to be.
            match unsafe { res_ninit(&raw mut *state) } {
                0 => Ok(Self(state)),
                _ => Err(io::Error::other("can't read the settings for DNS")),
            }
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for State {
        /// Frees the state.
        fn drop(&mut self) {
            // SAFETY: It was made by `res_ninit`, and nothing uses it afterwards.
            unsafe { res_ndestroy(&raw mut *self.0) };
        }
    }

    #[cfg(test)]
    mod test_unix {
        use super::{ErrorKind, SPACE, reason};

        #[test]
        fn tells_no_records_from_no_answer() {
            let failed = |flags: [u8; 2]| {
                let mut answer = vec![0; SPACE];
                answer[2..4].copy_from_slice(&flags);
                reason(&answer).kind()
            };
            assert_eq!(failed([0x81, 0x80]), ErrorKind::NotFound);
            assert_eq!(failed([0x81, 0x83]), ErrorKind::NotFound);
            assert_eq!(failed([0x81, 0x82]), ErrorKind::Other);
            assert_eq!(failed([0, 0]), ErrorKind::Other);
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::ptr;

    use windows::Win32::{
        Foundation::{DNS_ERROR_RCODE_NAME_ERROR, DNS_INFO_NO_RECORDS},
        NetworkManagement::Dns::{
            DNS_QUERY_STANDARD, DNS_RECORDA, DNS_RECORDW, DNS_TYPE_SRV, DnsFree, DnsFreeRecordList,
            DnsQuery_W,
        },
    };

    use super::{ErrorKind, io};
    use crate::windows_text::wide;

    /// The records of an answer, freed on drop.
    struct Records(*mut DNS_RECORDA);

    impl Drop for Records {
        /// Frees the records.
        fn drop(&mut self) {
            // SAFETY: The system made this list, and nothing uses it afterwards.
            unsafe { DnsFree(Some(self.0.cast_const().cast()), DnsFreeRecordList) };
        }
    }

    /// The hosts and ports of the services (SRV records) that `name` has, or `NotFound` if
    /// there are none, blocking.
    pub fn services(name: &str) -> io::Result<Vec<(String, u16)>> {
        let name = wide(name)?;
        let mut records = Records(ptr::null_mut());
        let (options, list) = (DNS_QUERY_STANDARD, &raw mut records.0);
        // SAFETY: The name ends with a zero, and the system only writes where its list is.
        let result = unsafe { DnsQuery_W(&name, DNS_TYPE_SRV, options, None, list, None) };
        if result == DNS_ERROR_RCODE_NAME_ERROR || result.0 as i32 == DNS_INFO_NO_RECORDS {
            return Err(ErrorKind::NotFound.into());
        }
        if result.is_err() {
            return Err(io::Error::from_raw_os_error(result.0 as i32));
        }

        let mut found = Vec::new();
        // The function with a W returns these, against its own type.
        let mut next = records.0.cast::<DNS_RECORDW>();
        // SAFETY: The list ends with null, and lives as long as `records`.
        while let Some(record) = unsafe { next.as_ref() } {
            next = record.pNext;
            if record.wType != DNS_TYPE_SRV.0 {
                continue;
            }
            // SAFETY: The type says that it's a service.
            let service = unsafe { record.Data.SRV };
            if service.pNameTarget.is_null() {
                continue;
            }
            // SAFETY: The name isn't null, and the system ends it with a zero.
            let host = unsafe { service.pNameTarget.to_string() };
            let host = host.map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?;
            found.push((host, service.wPort));
        }
        Ok(found)
    }
}

#[cfg(test)]
mod test_dns {
    use super::{ErrorKind, io};

    fn ask(name: &str) -> io::Result<()> {
        #[cfg(unix)]
        return super::answer(name, 33).map(drop);
        #[cfg(windows)]
        return super::services(name).map(drop);
    }

    #[test]
    fn bad_names_only_fail() {
        assert_eq!(ask("a\0b").unwrap_err().kind(), ErrorKind::InvalidInput);
        for name in ["", "a..b", &"a".repeat(300), &"a.".repeat(5000)] {
            assert!(ask(name).is_err(), "{name}");
        }
    }

    #[test]
    #[ignore = "needs the internet"]
    fn knows_who_has_services() {
        ask("_minecraft._tcp.hypixel.net").unwrap();
        for name in ["_minecraft._tcp.example.com", "_minecraft._tcp.a.invalid"] {
            assert_eq!(ask(name).unwrap_err().kind(), ErrorKind::NotFound, "{name}");
        }
    }

    #[test]
    #[ignore = "needs the internet"]
    fn threads_can_ask_at_once() {
        let ask = || ask("_minecraft._tcp.hypixel.net").unwrap();
        std::thread::scope(|scope| (0..16).for_each(|_| drop(scope.spawn(ask))));
    }
}
