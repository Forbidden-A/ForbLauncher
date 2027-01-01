//! Signatures of files that Forb gets from its own repository, made with
//! <https://jedisct1.github.io/minisign/>.

use minisign_verify::{PublicKey, Signature};

use crate::{ForbError, ForbResult};

/// The public key that belongs to the one that signs Forb's releases, empty until there's
/// one, and Forb trusts nothing then.
const KEY: &str = include_str!("../signing.pub");

/// Whether there's a key to check signatures with.
pub(crate) fn has_key() -> bool {
    !KEY.trim().is_empty()
}

/// Checks that `data` was signed for `purpose`, e.g., "Forb 1.2.0".
pub(crate) fn check(data: &[u8], signature: &str, purpose: &str) -> ForbResult<()> {
    check_with(KEY, data, signature, purpose)
}

/// Fails unless `signature` is by `key`, for `data` and exactly this `purpose`.
fn check_with(key: &str, data: &[u8], signature: &str, purpose: &str) -> ForbResult<()> {
    let broken = |reason: String| ForbError::BadSignature(reason);
    let key = PublicKey::decode(key.trim()).map_err(|it| broken(it.to_string()))?;
    let signature = Signature::decode(signature).map_err(|it| broken(it.to_string()))?;
    key.verify(data, &signature, false)
        .map_err(|it| broken(it.to_string()))?;
    let signed_for = signature.trusted_comment();
    if signed_for == purpose {
        Ok(())
    } else {
        Err(broken(format!("it's for '{signed_for}', not '{purpose}'")))
    }
}

#[cfg(test)]
mod test_signature {
    use std::io::Cursor;

    use minisign::{KeyAlgorithm, KeyPair};

    use minisign_verify::PublicKey;

    use super::{KEY, check_with, has_key};

    #[test]
    fn the_key_can_be_read() {
        assert!(!has_key() || PublicKey::decode(KEY.trim()).is_ok());
    }

    #[test]
    fn only_trusts_what_was_signed_for_this() {
        only_trusts(KeyAlgorithm::Ed25519);
        // What minisign 2 makes.
        only_trusts(KeyAlgorithm::SlhDsa);
    }

    fn only_trusts(algorithm: KeyAlgorithm) {
        let KeyPair { pk, sk } = KeyPair::generate_unencrypted_keypair(algorithm).unwrap();
        let key = pk.to_box().unwrap().to_string();
        let sign = |text: &str, purpose: &str| {
            let data = Cursor::new(text.to_owned());
            let signature = minisign::sign(None, &sk, data, Some(purpose), None);
            signature.unwrap().to_string()
        };

        let signature = sign("app", "Forb 1.0.0");
        check_with(&key, b"app", &signature, "Forb 1.0.0").unwrap();
        assert!(check_with(&key, b"apq", &signature, "Forb 1.0.0").is_err());
        assert!(check_with(&key, b"app", &signature, "Forb 1.1.0").is_err());
        assert!(check_with("", b"app", &signature, "Forb 1.0.0").is_err());
        let other = KeyPair::generate_unencrypted_keypair(algorithm)
            .unwrap()
            .pk
            .to_box()
            .unwrap()
            .to_string();
        assert!(check_with(&other, b"app", &signature, "Forb 1.0.0").is_err());
    }
}
