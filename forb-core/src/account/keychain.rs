//! The OS's place for secrets, with every account's tokens in one entry.

use crate::ForbResult;

const SERVICE: &str = "Forb";
const ACCOUNT: &str = "Minecraft accounts";

/// Where secrets go.
#[derive(Debug, Default)]
pub(super) enum Keychain {
    #[default]
    System,
    #[cfg(test)]
    Memory(std::sync::Mutex<Option<Vec<u8>>>),
}

impl Keychain {
    /// What was saved last, or `None` if nothing was.
    pub(super) async fn read(&self) -> ForbResult<Option<Vec<u8>>> {
        match self {
            // The Linux one is so deeply nested that frontends wouldn't compile without the box.
            Self::System => Box::pin(system::read()).await,
            #[cfg(test)]
            Self::Memory(saved) => Ok(saved.lock().unwrap().clone()),
        }
    }

    /// Replaces the saved secret.
    pub(super) async fn write(&self, secret: Vec<u8>) -> ForbResult<()> {
        match self {
            Self::System => Box::pin(system::write(secret)).await,
            #[cfg(test)]
            Self::Memory(saved) => {
                *saved.lock().unwrap() = Some(secret);
                Ok(())
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use security_framework::passwords::{PasswordOptions, generic_password, set_generic_password};

    use super::{ACCOUNT, SERVICE};
    use crate::{ForbError, ForbResult};

    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    /// Reads the secret, or returns `None` if there's none.
    pub(super) async fn read() -> ForbResult<Option<Vec<u8>>> {
        let options = || PasswordOptions::new_generic_password(SERVICE, ACCOUNT);
        // Blocks while macOS asks the player.
        match blocking::unblock(move || generic_password(options())).await {
            Ok(secret) => Ok(Some(secret)),
            Err(error) if error.code() == NOT_FOUND => Ok(None),
            Err(error) => Err(ForbError::Keychain(error.to_string())),
        }
    }

    /// Replaces the secret.
    pub(super) async fn write(secret: Vec<u8>) -> ForbResult<()> {
        blocking::unblock(move || set_generic_password(SERVICE, ACCOUNT, &secret))
            .await
            .map_err(|error| ForbError::Keychain(error.to_string()))
    }
}

#[cfg(target_os = "linux")]
mod system {
    use oo7::Keyring;

    use super::{ACCOUNT, SERVICE};
    use crate::{ForbError, ForbResult};

    const ATTRIBUTES: [(&str, &str); 2] = [("service", SERVICE), ("account", ACCOUNT)];

    /// Reads the secret, or returns `None` if there's none.
    pub(super) async fn read() -> ForbResult<Option<Vec<u8>>> {
        let read = async {
            let keyring = open().await?;
            match keyring.search_items(&ATTRIBUTES.as_slice()).await?.first() {
                Some(item) => Ok(Some(item.secret().await?.as_bytes().to_vec())),
                None => Ok(None),
            }
        };
        read.await.map_err(failed)
    }

    /// Replaces the secret.
    pub(super) async fn write(secret: Vec<u8>) -> ForbResult<()> {
        let write = async {
            let label = format!("{SERVICE}: {ACCOUNT}");
            let keyring = open().await?;
            keyring
                .create_item(&label, &ATTRIBUTES.as_slice(), secret, true)
                .await
        };
        write.await.map_err(failed)
    }

    /// Opens the keyring, asking the player to unlock it if needed.
    async fn open() -> oo7::Result<Keyring> {
        let keyring = Keyring::new().await?;
        keyring.unlock().await?;
        Ok(keyring)
    }

    /// Turns the system's error into one of Forb's.
    fn failed(error: oo7::Error) -> ForbError {
        ForbError::Keychain(error.to_string())
    }
}

/// Windows' Credential Manager, whose entries are so small that the secret needs several.
#[cfg(windows)]
mod system {
    use std::io;

    use forb_blackmagic::credentials;
    use tracing::warn;

    use super::{ACCOUNT, SERVICE};
    use crate::{ForbError, ForbResult};

    /// Reads the secret, or returns `None` if there's none.
    pub(super) async fn read() -> ForbResult<Option<Vec<u8>>> {
        blocking::unblock(|| read_from(&target())).await
    }

    /// Replaces the secret.
    pub(super) async fn write(secret: Vec<u8>) -> ForbResult<()> {
        blocking::unblock(move || write_to(&target(), &secret)).await
    }

    /// The name of Forb's entry.
    fn target() -> String {
        format!("{SERVICE}: {ACCOUNT}")
    }

    /// Which entries have the secret now.
    struct Parts {
        /// Tells the entries of one save from those of the next.
        save: String,
        count: usize,
    }

    impl Parts {
        /// Reads which entries belong together, or returns `None` if there are none, blocking.
        fn read(target: &str) -> ForbResult<Option<Self>> {
            let Some(entry) = read_entry(target)? else {
                return Ok(None);
            };
            let text = String::from_utf8_lossy(&entry);
            let parts = text.split_once(' ').and_then(|(save, count)| {
                Some(Self {
                    save: save.into(),
                    count: count.parse().ok()?,
                })
            });
            parts
                .map(Some)
                .ok_or_else(|| ForbError::Keychain("the main entry is broken".into()))
        }

        /// The names of the entries, in order.
        fn names(&self, target: &str) -> impl Iterator<Item = String> {
            (0..self.count).map(move |number| format!("{target} {}-{number}", self.save))
        }
    }

    /// Puts the secret together from its entries, blocking.
    fn read_from(target: &str) -> ForbResult<Option<Vec<u8>>> {
        let Some(parts) = Parts::read(target)? else {
            return Ok(None);
        };
        let mut secret = Vec::new();
        for name in parts.names(target) {
            let missing = || ForbError::Keychain("a part is missing".into());
            secret.extend(read_entry(&name)?.ok_or_else(missing)?);
        }
        Ok(Some(secret))
    }

    /// Saves `secret` so that a crash leaves either the old one or the new one, blocking.
    fn write_to(target: &str, secret: &[u8]) -> ForbResult<()> {
        // A broken one gets replaced.
        let old = Parts::read(target).unwrap_or_else(|error| {
            warn!("can't find the parts of the old login, which stay: {error}");
            None
        });
        let chunks = secret.chunks(credentials::MOST_BYTES);
        let new = Parts {
            save: format!("{:016x}", fastrand::u64(..)),
            count: chunks.len(),
        };
        let written = new
            .names(target)
            .zip(chunks)
            .try_for_each(|(name, chunk)| write_entry(&name, chunk))
            .and_then(|()| write_entry(target, format!("{} {}", new.save, new.count).as_bytes()));
        let unused = if written.is_ok() { old } else { Some(new) };
        for name in unused.iter().flat_map(|it| it.names(target)) {
            delete_entry(&name);
        }
        written
    }

    /// Reads one entry, blocking.
    fn read_entry(name: &str) -> ForbResult<Option<Vec<u8>>> {
        credentials::read(name).map_err(failed)
    }

    /// Writes one entry, blocking.
    fn write_entry(name: &str, secret: &[u8]) -> ForbResult<()> {
        credentials::write(name, SERVICE, secret).map_err(failed)
    }

    /// Deletes one entry, where one that stays is only a leftover, blocking.
    fn delete_entry(name: &str) {
        if let Err(error) = credentials::delete(name) {
            warn!("can't delete a part of an old login: {error}");
        }
    }

    /// Turns the system's error into one of Forb's.
    fn failed(error: io::Error) -> ForbError {
        ForbError::Keychain(error.to_string())
    }

    #[cfg(test)]
    mod test_credentials {
        use super::{Parts, delete_entry, read_entry, read_from, write_to};

        #[test]
        fn long_secrets_need_several_entries() {
            let target = format!("Forb test {}", fastrand::u64(..));
            assert_eq!(read_from(&target).unwrap(), None);
            let long: Vec<u8> = (0..9000_u32).map(|it| it as u8).collect();
            write_to(&target, &long).unwrap();
            assert_eq!(read_from(&target).unwrap().unwrap(), long);

            let old = Parts::read(&target).unwrap().unwrap();
            assert_eq!(old.count, 4);
            write_to(&target, b"short").unwrap();
            assert_eq!(read_from(&target).unwrap().unwrap(), b"short");
            for name in old.names(&target) {
                assert_eq!(read_entry(&name).unwrap(), None);
            }

            write_to(&target, b"").unwrap();
            assert_eq!(read_from(&target).unwrap().unwrap(), b"");
            delete_entry(&target);
            assert_eq!(read_from(&target).unwrap(), None);
        }
    }
}
