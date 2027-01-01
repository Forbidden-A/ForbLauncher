//! The player's Minecraft accounts: signing in, sessions, and saving them without secrets in files.

use std::{
    collections::HashMap,
    fmt,
    sync::Mutex,
    time::{Duration, SystemTime},
};

use chrono::Local;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::{
    Forb, ForbError, ForbResult,
    account::{keychain::Keychain, microsoft::MicrosoftTokens, minecraft::Session},
    if_there::IfThere,
    lock::lock,
    write::write_safe,
};

pub use error::SignInError;
pub use figure::{Back, Camera, Drawing, draw_cape, draw_player};
pub(crate) use secret::Secret;
pub use skins::{Cape, Looks, SavedSkin, Skin};

mod error;
mod figure;
mod keychain;
mod microsoft;
mod minecraft;
mod secret;
mod skins;

const ACCOUNTS_VERSION: u32 = 1;
/// What the name of an old `accounts.json` gets.
const BACKUP_TIME: &str = "%Y-%m-%d_%H-%M-%S";
/// A session has to last at least this long to start a game with it.
const MIN_SESSION: Duration = Duration::from_hours(2);

/// Names one Minecraft account for good, by the player's UUID without dashes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AccountId(String);

impl AccountId {
    /// An ID from a file, or `None` if it isn't a UUID without dashes.
    pub(crate) fn from_text(text: String) -> Option<Self> {
        let valid = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
        (text.len() == 32 && text.bytes().all(valid)).then_some(Self(text))
    }
}

impl fmt::Display for AccountId {
    /// Writes the UUID without dashes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An account that owns Minecraft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: AccountId,
    /// The player's name in the game.
    pub name: String,
}

/// What a sign-in is waiting for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInStep {
    /// Microsoft is making a code.
    Starting,
    /// The player has to type `code` into the website `url`.
    WaitingForPlayer {
        code: String,
        url: String,
        expires_at: SystemTime,
    },
    /// The player is done, with Xbox and Minecraft next.
    Finishing,
}

/// Every account at one moment, empty until `refresh_accounts` ran once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountsSnapshot {
    pub accounts: Vec<Account>,
    /// The one that plays.
    pub selected: Option<AccountId>,
    /// The sign-in that's running.
    pub sign_in: Option<SignInStep>,
}

impl AccountsSnapshot {
    /// The account `wanted`, or the selected one if that isn't there.
    pub fn choose(&self, wanted: Option<&AccountId>) -> Option<&Account> {
        let find = |id: &AccountId| self.accounts.iter().find(|it| it.id == *id);
        wanted
            .and_then(find)
            .or_else(|| find(self.selected.as_ref()?))
    }
}

/// Where the services are.
#[derive(Debug)]
struct Endpoints {
    microsoft: String,
    xbox_user: String,
    xbox_xsts: String,
    minecraft: String,
    /// What everyone can see about a player.
    sessions: String,
}

impl Default for Endpoints {
    /// The real services.
    fn default() -> Self {
        Self {
            // "consumers" is the only kind of account that Xbox takes.
            microsoft: "https://login.microsoftonline.com/consumers/oauth2/v2.0".into(),
            xbox_user: "https://user.auth.xboxlive.com".into(),
            xbox_xsts: "https://xsts.auth.xboxlive.com".into(),
            minecraft: "https://api.minecraftservices.com".into(),
            sessions: "https://sessionserver.mojang.com/session/minecraft/profile".into(),
        }
    }
}

/// Every known account.
#[derive(Default)]
pub(crate) struct Accounts {
    snapshot: Mutex<AccountsSnapshot>,
    /// `None` until the keychain was read, and held while an account changes.
    tokens: async_lock::Mutex<Option<TokensById>>,
    keychain: Keychain,
    endpoints: Endpoints,
}

impl fmt::Debug for Accounts {
    /// Leaves out everything that could hold a secret.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Accounts")
            .field("snapshot", &self.snapshot)
            .finish_non_exhaustive()
    }
}

/// The tokens of every account that's signed in.
type TokensById = HashMap<AccountId, Tokens>;

/// What an account needs to play without asking the player.
#[derive(Clone, Serialize, Deserialize)]
struct Tokens {
    microsoft_refresh: Secret,
    minecraft: Secret,
    minecraft_expires_at: SystemTime,
}

/// `accounts.json`, without any secrets.
#[derive(Serialize, Deserialize)]
struct AccountsFile {
    version: u32,
    selected: Option<AccountId>,
    accounts: Vec<Account>,
}

/// Who plays, and what proves it to servers.
pub(crate) struct GameAccount {
    pub(crate) account: Account,
    /// `None` without a connection to Microsoft, for singleplayer only.
    pub(crate) token: Option<Secret>,
}

/// Shows a step of the sign-in until it's dropped.
struct SignInHandle(Forb);

impl SignInHandle {
    /// Shows `step` to the player.
    fn show(&self, step: SignInStep) {
        self.0
            .update_accounts(|accounts| accounts.sign_in = Some(step));
    }
}

impl Drop for SignInHandle {
    /// Shows that no sign-in is going on anymore.
    fn drop(&mut self) {
        self.0.update_accounts(|accounts| accounts.sign_in = None);
    }
}

impl Forb {
    /// A copy of every known account.
    pub fn accounts(&self) -> AccountsSnapshot {
        lock(&self.inner.accounts.snapshot).clone()
    }

    /// Reads which accounts there are without touching the keychain.
    pub async fn refresh_accounts(&self) -> ForbResult<()> {
        let _tokens = self.inner.accounts.tokens.lock().await;
        let file = self.read_accounts().await?;
        self.update_accounts(|accounts| {
            accounts.accounts = file.accounts;
            accounts.selected = file.selected;
        });
        Ok(())
    }

    /// Reads `accounts.json`, failing if it's from a newer Forb.
    async fn read_accounts(&self) -> ForbResult<AccountsFile> {
        let read = async_fs::read(self.inner.dir.accounts()).await;
        let file = match read.if_there()? {
            Some(bytes) => serde_json::from_slice(&bytes)?,
            None => AccountsFile {
                version: ACCOUNTS_VERSION,
                selected: None,
                accounts: Vec::new(),
            },
        };
        if file.version > ACCOUNTS_VERSION {
            return Err(ForbError::TooNew("accounts.json".into()));
        }
        Ok(file)
    }

    /// Renames `accounts.json` if Forb can't understand it, so that a new one can take its
    /// place, needing the `tokens` lock.
    async fn set_aside_unreadable_accounts(&self) -> ForbResult<()> {
        match self.read_accounts().await {
            Err(error @ (ForbError::Json(_) | ForbError::TooNew(_))) => {
                let accounts = self.inner.dir.accounts();
                let now = Local::now().format(BACKUP_TIME);
                let backup = accounts.with_file_name(format!("accounts-{now}.json"));
                async_fs::rename(accounts, &backup).await?;
                warn!("moved the accounts to '{}': {error}", backup.display());
                Ok(())
            }
            result => result.map(|_| ()),
        }
    }

    /// Adds or renews an account while the snapshot's `sign_in` says what the player has to
    /// do, cancelled by dropping the future.
    pub async fn sign_in(&self) -> ForbResult<Account> {
        let (network, endpoints) = (&self.inner.network, &self.inner.accounts.endpoints);
        let handle = SignInHandle(self.clone());
        handle.show(SignInStep::Starting);

        let code = microsoft::request_code(network, endpoints).await?;
        handle.show(SignInStep::WaitingForPlayer {
            code: code.user_code.clone(),
            url: code.verification_uri.clone(),
            expires_at: SystemTime::now() + Duration::from_secs(code.expires_in),
        });
        let microsoft = microsoft::wait_for_player(network, endpoints, &code).await?;
        handle.show(SignInStep::Finishing);
        let session = minecraft::start_session(network, endpoints, &microsoft.access_token).await?;

        let mut tokens = self.inner.accounts.tokens.lock().await;
        self.set_aside_unreadable_accounts().await?;
        let account = self.keep_session(&mut tokens, microsoft, session).await?;
        self.change_accounts(|accounts| accounts.selected = Some(account.id.clone()))
            .await?;
        info!("signed in");
        Ok(account)
    }

    /// Makes `id` the account that plays.
    pub async fn select_account(&self, id: &AccountId) -> ForbResult<()> {
        let _tokens = self.inner.accounts.tokens.lock().await;
        self.change_accounts(|accounts| {
            if accounts.accounts.iter().any(|it| it.id == *id) {
                accounts.selected = Some(id.clone());
            }
        })
        .await?;
        info!("chose another default account");
        Ok(())
    }

    /// Forgets the account `id` and its tokens.
    pub async fn sign_out(&self, id: &AccountId) -> ForbResult<()> {
        let mut lock = self.inner.accounts.tokens.lock().await;
        // Its tokens stay if it can't be taken off the list.
        self.read_accounts().await?;
        let mut tokens = self.read_tokens(&mut lock).await?.clone();
        tokens.remove(id);
        self.write_tokens(&mut lock, tokens).await?;

        self.change_accounts(|accounts| {
            accounts.accounts.retain(|it| it.id != *id);
            accounts.selected.take_if(|it| it == id);
            let first = || accounts.accounts.first().map(|it| it.id.clone());
            accounts.selected = accounts.selected.take().or_else(first);
        })
        .await?;
        info!("signed out");
        Ok(())
    }

    /// The account `wanted`, or the selected one, with a session that's good for a while,
    /// or `None` if nobody signed in.
    pub(crate) async fn account_to_play(
        &self,
        wanted: Option<&AccountId>,
    ) -> ForbResult<Option<GameAccount>> {
        self.refresh_accounts().await?;
        let Some(account) = self.accounts().choose(wanted).cloned() else {
            return Ok(None);
        };
        let (id, name) = (account.id.clone(), account.name.clone());
        match self.with_session(account).await {
            Err(ForbError::SignIn(SignInError::SignInAgain)) => {
                Err(ForbError::SessionEnded { id, name })
            }
            result => result.map(Some),
        }
    }

    /// The account with a token that's good for a while, renewing it if needed.
    async fn with_session(&self, account: Account) -> ForbResult<GameAccount> {
        let mut lock = self.inner.accounts.tokens.lock().await;
        let tokens = self.read_tokens(&mut lock).await?;
        let Some(saved) = tokens.get(&account.id).cloned() else {
            return Err(SignInError::SignInAgain.into());
        };
        let (account, token) = if saved.minecraft_expires_at > SystemTime::now() + MIN_SESSION {
            (account, Some(saved.minecraft))
        } else {
            match self.renew(&mut lock, &saved).await {
                Ok((account, token)) => (account, Some(token)),
                Err(error)
                    if is_connection_problem(&error)
                        && saved.minecraft_expires_at > SystemTime::now() =>
                {
                    warn!("can't renew the session, which still works for a while: {error}");
                    (account, Some(saved.minecraft))
                }
                Err(error) if is_connection_problem(&error) => {
                    warn!("can't renew the session, so only singleplayer works: {error}");
                    (account, None)
                }
                Err(error) => return Err(error),
            }
        };
        Ok(GameAccount { account, token })
    }

    /// Starts a new session with the saved refresh token.
    async fn renew(
        &self,
        lock: &mut Option<TokensById>,
        saved: &Tokens,
    ) -> ForbResult<(Account, Secret)> {
        let (network, endpoints) = (&self.inner.network, &self.inner.accounts.endpoints);
        let microsoft = microsoft::refresh(network, endpoints, &saved.microsoft_refresh).await?;
        let session = minecraft::start_session(network, endpoints, &microsoft.access_token).await?;
        let token = session.token.clone();
        let account = self.keep_session(lock, microsoft, session).await?;
        info!("session renewed");
        Ok((account, token))
    }

    /// Saves a new session, and the account it belongs to.
    async fn keep_session(
        &self,
        lock: &mut Option<TokensById>,
        microsoft: MicrosoftTokens,
        session: Session,
    ) -> ForbResult<Account> {
        let account = Account {
            id: AccountId(session.profile.id),
            name: session.profile.name,
        };
        let mut tokens = self.read_tokens(lock).await?.clone();
        tokens.insert(
            account.id.clone(),
            Tokens {
                microsoft_refresh: microsoft.refresh_token,
                minecraft: session.token,
                minecraft_expires_at: session.expires_at,
            },
        );
        self.write_tokens(lock, tokens).await?;

        self.change_accounts(|accounts| {
            match accounts.accounts.iter_mut().find(|it| it.id == account.id) {
                Some(known) => known.clone_from(&account),
                None => accounts.accounts.push(account.clone()),
            }
        })
        .await?;
        Ok(account)
    }

    /// Reads the tokens from the keychain once, as macOS can ask the player each time.
    async fn read_tokens<'a>(
        &self,
        lock: &'a mut Option<TokensById>,
    ) -> ForbResult<&'a TokensById> {
        if lock.is_none() {
            let saved = self.inner.accounts.keychain.read().await?;
            let tokens = saved.map(|it| serde_json::from_slice(&it)).transpose();
            // Then everyone has to sign in again, which replaces it.
            let tokens = tokens.unwrap_or_else(|error| {
                warn!("can't read what the keychain has: {error}");
                None
            });
            *lock = Some(tokens.unwrap_or_default());
        }
        Ok(lock.get_or_insert_default())
    }

    /// Saves the tokens in the keychain, and keeps them for the next time.
    async fn write_tokens(
        &self,
        lock: &mut Option<TokensById>,
        tokens: TokensById,
    ) -> ForbResult<()> {
        let bytes = serde_json::to_vec(&tokens)?;
        self.inner.accounts.keychain.write(bytes).await?;
        *lock = Some(tokens);
        Ok(())
    }

    /// Changes the accounts on disk, then in the snapshot, needing the `tokens` lock and
    /// failing if the file can't be read.
    async fn change_accounts(&self, change: impl FnOnce(&mut AccountsSnapshot)) -> ForbResult<()> {
        let saved = self.read_accounts().await?;
        let mut accounts = AccountsSnapshot {
            accounts: saved.accounts,
            selected: saved.selected,
            sign_in: None,
        };
        change(&mut accounts);
        let file = AccountsFile {
            version: ACCOUNTS_VERSION,
            selected: accounts.selected.clone(),
            accounts: accounts.accounts.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&file)?;
        write_safe(&self.inner.dir, &self.inner.dir.accounts(), bytes).await?;

        self.update_accounts(|known| {
            known.accounts = accounts.accounts;
            known.selected = accounts.selected;
        });
        Ok(())
    }

    /// Changes the snapshot of the accounts.
    fn update_accounts(&self, change: impl FnOnce(&mut AccountsSnapshot)) {
        self.inner.change(&self.inner.accounts.snapshot, change);
    }
}

/// Whether trying again later can help, without the player doing anything.
fn is_connection_problem(error: &ForbError) -> bool {
    match error {
        ForbError::Network(_) => true,
        ForbError::SignIn(SignInError::UnexpectedAnswer { status, .. }) => is_busy(*status),
        _ => false,
    }
}

/// Whether a server can't answer right now, judging by the status of its answer.
fn is_busy(status: u16) -> bool {
    status >= 500 || status == 429
}

#[cfg(test)]
mod test_account;
