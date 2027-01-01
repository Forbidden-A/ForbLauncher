//! Why a sign-in can fail.

/// Why a player can't sign in.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SignInError {
    #[error("the player declined")]
    Declined,
    #[error("the code expired before the player used it")]
    CodeExpired,
    #[error("the sign-in expired, the player has to sign in again")]
    SignInAgain,
    #[error("Microsoft refused Forb's app: {0}")]
    AppRefused(String),
    #[error("the Microsoft account has no Xbox profile")]
    NoXboxProfile,
    #[error("Xbox isn't available in the account's country")]
    XboxUnavailable,
    #[error("Xbox needs proof of the player's age")]
    AgeCheckNeeded,
    #[error("a child's account needs a family")]
    FamilyNeeded,
    #[error("Xbox banned the account")]
    XboxBanned,
    #[error("the player hasn't accepted Xbox's terms")]
    XboxTermsNeeded,
    #[error("Xbox refused the account: {0}")]
    XboxRefused(u64),
    #[error("the account doesn't own Minecraft: Java Edition")]
    NoMinecraft,
    #[error("the account owns Minecraft, but has no player name yet")]
    NoPlayerName,
    #[error("{service} answered with status {status}")]
    UnexpectedAnswer { service: String, status: u16 },
}

impl SignInError {
    /// The reason behind the `XErr` that Xbox answers with.
    pub(super) fn from_xbox(code: u64) -> Self {
        match code {
            2_148_916_227 => Self::XboxBanned,
            2_148_916_233 => Self::NoXboxProfile,
            2_148_916_234 => Self::XboxTermsNeeded,
            2_148_916_235 => Self::XboxUnavailable,
            2_148_916_236 | 2_148_916_237 => Self::AgeCheckNeeded,
            2_148_916_238 => Self::FamilyNeeded,
            code => Self::XboxRefused(code),
        }
    }
}
