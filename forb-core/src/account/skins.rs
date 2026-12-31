//! Skins and capes: <https://minecraft.wiki/w/Mojang_API>.

use std::{
    fs, iter,
    path::{Path, PathBuf},
};

use base64::{Engine, prelude::BASE64_STANDARD};
use serde::Deserialize;
use serde_json::json;
use tracing::{info, warn};

use super::{
    AccountId, Drawing, SignInError, figure::head_of, minecraft::as_player, secret::Secret,
};
use crate::{
    Forb, ForbError, ForbResult, NetworkError,
    http::{ApiBody, ApiResponse},
    if_there::IfThere,
    trash::move_to_trash,
    write::write_safe,
};

/// Where Mojang tells the ID of the player with a name.
const PROFILES: &str = "https://api.mojang.com/users/profiles/minecraft";
/// How the file of a saved skin with thin arms ends.
const SLIM: &str = ".slim.png";
/// How every PNG starts.
const PNG: [u8; 4] = [0x89, b'P', b'N', b'G'];

/// Whether `png` is a PNG with a size that Minecraft takes.
pub(super) fn is_skin(png: &[u8]) -> bool {
    // The size is the first thing after the name of the first part.
    let number_at = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
    let size = (number_at(16), number_at(20));
    png.starts_with(&PNG) && [(Some(64), Some(64)), (Some(64), Some(32))].contains(&size)
}

/// A picture for a player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skin {
    /// The bytes of its PNG.
    pub png: Vec<u8>,
    /// Whether the arms are thin.
    pub slim: bool,
}

/// A skin in the player's collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedSkin {
    pub name: String,
    pub path: PathBuf,
    pub slim: bool,
}

/// A cape that an account has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cape {
    pub id: String,
    pub name: String,
    /// The address of its picture.
    pub url: String,
    pub active: bool,
}

/// What an account looks like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Looks {
    pub skin: Option<Skin>,
    pub capes: Vec<Cape>,
}

#[derive(Deserialize)]
struct LooksAnswer {
    #[serde(default)]
    skins: Vec<SkinAnswer>,
    #[serde(default)]
    capes: Vec<CapeAnswer>,
}

#[derive(Deserialize)]
struct SkinAnswer {
    state: String,
    url: String,
    #[serde(default)]
    variant: String,
}

#[derive(Deserialize)]
struct CapeAnswer {
    id: String,
    state: String,
    url: String,
    #[serde(default)]
    alias: String,
}

#[derive(Deserialize)]
struct PlayerAnswer {
    id: String,
}

#[derive(Deserialize)]
struct SessionAnswer {
    properties: Vec<Property>,
}

#[derive(Deserialize)]
struct Property {
    name: String,
    value: String,
}

#[derive(Deserialize)]
struct Textures {
    textures: TexturesByKind,
}

#[derive(Deserialize)]
struct TexturesByKind {
    #[serde(rename = "SKIN")]
    skin: Option<Texture>,
}

#[derive(Deserialize)]
struct Texture {
    url: String,
    metadata: Option<TextureAbout>,
}

#[derive(Deserialize)]
struct TextureAbout {
    model: String,
}

/// Mojang still writes addresses without encryption.
fn with_https(url: &str) -> String {
    url.replacen("http://", "https://", 1)
}

/// What Mojang says when it refuses something.
#[derive(Deserialize)]
struct Refusal {
    #[serde(rename = "errorMessage")]
    message: Option<String>,
}

/// Fails if Minecraft's services refused a change.
fn checked(answer: &ApiResponse) -> ForbResult<()> {
    let status = answer.status;
    match status {
        200..300 => return Ok(()),
        401 => return Err(SignInError::SignInAgain.into()),
        429 => return Err(ForbError::TooManyChanges),
        _ => {}
    }
    warn!("Minecraft answered with {status}: {}", answer.body);
    let refusal = serde_json::from_str::<Refusal>(&answer.body).ok();
    match refusal.and_then(|it| it.message) {
        Some(message) => Err(ForbError::MinecraftRefused(message)),
        None => {
            let service = "Minecraft".to_owned();
            Err(SignInError::UnexpectedAnswer { service, status }.into())
        }
    }
}

/// Fails for a name that a file can't have.
fn ensure_name(name: &str) -> ForbResult<()> {
    if name.contains(['/', '\\', ':', '.']) {
        return Err(ForbError::InvalidName(name.into()));
    }
    Ok(())
}

/// The file of a skin that's called `name`.
fn file_of(name: &str, slim: bool) -> String {
    let name = name.trim().replace(['/', '\\', ':', '.'], " ");
    let name = if name.is_empty() { "Skin" } else { &name };
    let ending = if slim { SLIM } else { ".png" };
    format!("{name}{ending}")
}

impl Forb {
    /// The token of `account`, failing if they have to sign in.
    async fn token_of(&self, account: &AccountId) -> ForbResult<Secret> {
        let found = self.account_to_play(Some(account)).await?;
        let token = found.and_then(|it| it.token);
        token.ok_or(ForbError::NotSignedIn)
    }

    /// Calls `path` of the profile's API as `account`, failing if Minecraft refuses.
    async fn call_minecraft(
        &self,
        account: &AccountId,
        path: &str,
        body: ApiBody,
    ) -> ForbResult<ApiResponse> {
        let token = self.token_of(account).await?;
        let api = &self.inner.accounts.endpoints.minecraft;
        let request = as_player(format!("{api}/minecraft/profile{path}"), &token, body);
        let answer = self.inner.network.call(request).await?;
        checked(&answer)?;
        Ok(answer)
    }

    /// The skin and the capes that an account has right now.
    pub async fn looks(&self, account: &AccountId) -> ForbResult<Looks> {
        let answer = self.call_minecraft(account, "", ApiBody::None).await?;
        let found: LooksAnswer = serde_json::from_str(&answer.body)?;
        let mut skins = found.skins.into_iter();
        let skin = match skins.find(|it| it.state == "ACTIVE") {
            Some(it) => Some(Skin {
                png: self.fetch_picture(&with_https(&it.url)).await?,
                slim: it.variant.eq_ignore_ascii_case("slim"),
            }),
            None => None,
        };
        let capes = found.capes.into_iter().map(|cape| Cape {
            url: with_https(&cape.url),
            active: cape.state == "ACTIVE",
            name: cape.alias,
            id: cape.id,
        });
        Ok(Looks {
            skin,
            capes: capes.collect(),
        })
    }

    /// Gives an account a skin that everyone sees.
    pub async fn wear_skin(&self, account: &AccountId, skin: &Skin) -> ForbResult<()> {
        let variant = if skin.slim { "slim" } else { "classic" };
        let body = ApiBody::FormWithPng {
            fields: vec![("variant", variant.into())],
            png: ("file", "skin.png".into(), skin.png.clone()),
        };
        self.call_minecraft(account, "/skins", body).await?;
        self.keep_skin(account, &skin.png).await;
        info!("changed the skin of an account");
        Ok(())
    }

    /// Puts on the cape with this ID, or takes it off.
    pub async fn wear_cape(&self, account: &AccountId, cape: Option<&str>) -> ForbResult<()> {
        let body = match cape {
            Some(id) => ApiBody::Put(json!({ "capeId": id })),
            None => ApiBody::Delete,
        };
        self.call_minecraft(account, "/capes/active", body).await?;
        info!("changed the cape of an account");
        Ok(())
    }

    /// The skin of the player called `name`, or `None` if there's nobody, or they have
    /// none.
    pub async fn skin_of(&self, name: &str) -> ForbResult<Option<Skin>> {
        let network = &self.inner.network;
        let name = name.trim();
        let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if name.is_empty() || !name.chars().all(is_name) {
            return Err(ForbError::InvalidName(name.into()));
        }
        let origin = format!("{PROFILES}/{name}");
        let player: PlayerAnswer = match network.ask(origin, ApiBody::None).await {
            // An empty answer means the same.
            Err(ForbError::Network(NetworkError::BadStatus { status: 404, .. })) => {
                return Ok(None);
            }
            Ok(answer) if answer.is_empty() => return Ok(None),
            answer => serde_json::from_str(&answer?)?,
        };
        self.skin_by_id(&player.id).await
    }

    /// The skin that everyone sees on the player with this UUID, or `None` for a default
    /// one.
    async fn skin_by_id(&self, id: &str) -> ForbResult<Option<Skin>> {
        let origin = format!("{}/{id}", self.inner.accounts.endpoints.sessions);
        let session: SessionAnswer = self.inner.network.ask_json(origin, ApiBody::None).await?;
        let Some(textures) = session
            .properties
            .into_iter()
            .find(|it| it.name == "textures")
        else {
            return Ok(None);
        };
        let textures_json = BASE64_STANDARD.decode(textures.value).unwrap_or_default();
        let textures: Textures = serde_json::from_slice(&textures_json)?;
        let Some(skin) = textures.textures.skin else {
            return Ok(None);
        };
        Ok(Some(Skin {
            png: self.fetch_picture(&with_https(&skin.url)).await?,
            slim: skin.metadata.is_some_and(|it| it.model == "slim"),
        }))
    }

    /// The head that an account had when Forb looked last.
    pub async fn known_head(&self, account: &AccountId) -> Option<Drawing> {
        let path = self.inner.dir.known_skin(account);
        head_of(&async_fs::read(path).await.ok()?)
    }

    /// The head that everyone sees on an account, also without a sign-in.
    pub async fn current_head(&self, account: &AccountId) -> ForbResult<Option<Drawing>> {
        let Some(skin) = self.skin_by_id(&account.to_string()).await? else {
            let path = self.inner.dir.known_skin(account);
            async_fs::remove_file(path).await.if_there()?;
            return Ok(None);
        };
        self.keep_skin(account, &skin.png).await;
        Ok(skin.head())
    }

    /// Keeps a skin for the next start, if that's possible.
    async fn keep_skin(&self, account: &AccountId, png: &[u8]) {
        let dir = &self.inner.dir;
        if let Err(error) = write_safe(dir, &dir.known_skin(account), png.to_vec()).await {
            warn!("can't keep the skin of an account: {error}");
        }
    }

    /// Every skin in the player's collection, by name.
    pub async fn saved_skins(&self) -> ForbResult<Vec<SavedSkin>> {
        let folder = self.inner.dir.skins();
        blocking::unblock(move || {
            let mut skins = Vec::new();
            let entries = fs::read_dir(folder).into_iter().flatten().flatten();
            for path in entries.map(|it| it.path()) {
                let file = path.file_name().unwrap_or_default().to_string_lossy();
                let slim = file.ends_with(SLIM);
                let ending = if slim { SLIM } else { ".png" };
                if let Some(name) = file.strip_suffix(ending) {
                    skins.push(SavedSkin {
                        name: name.to_owned(),
                        slim,
                        path: path.clone(),
                    });
                }
            }
            skins.sort_by_key(|it| it.name.to_lowercase());
            Ok(skins)
        })
        .await
    }

    /// Adds a skin to the collection, with a number if another one has the name.
    pub async fn save_skin(&self, name: &str, skin: &Skin) -> ForbResult<()> {
        ensure_name(name)?;
        if !is_skin(&skin.png) {
            return Err(ForbError::NotAPicture(name.into()));
        }
        let folder = self.inner.dir.skins();
        let (wanted, own) = (name.to_owned(), skin.clone());
        let path = blocking::unblock(move || {
            let names = iter::once(wanted.clone()).chain((2..).map(|it| format!("{wanted} {it}")));
            let mut paths = names.map(|it| folder.join(file_of(&it, own.slim)));
            paths.find(|it| !it.exists() || fs::read(it).is_ok_and(|png| png == own.png))
        });
        let Some(path) = path.await else {
            return Err(ForbError::NameTaken(name.into()));
        };
        write_safe(&self.inner.dir, &path, skin.png.clone()).await?;
        info!("kept the skin '{name}'");
        Ok(())
    }

    /// Reads a skin from the collection, or any picture of the player.
    pub async fn read_skin(&self, path: &Path) -> ForbResult<Skin> {
        let png = async_fs::read(path).await?;
        if !png.starts_with(&PNG) {
            return Err(ForbError::NotAPicture(path.display().to_string()));
        }
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        Ok(Skin {
            png,
            slim: file.ends_with(SLIM),
        })
    }

    /// Gives a skin in the collection another name, failing if another one has it.
    pub async fn rename_skin(&self, skin: &SavedSkin, name: &str) -> ForbResult<()> {
        ensure_name(name)?;
        let from = skin.path.clone();
        let to = from.with_file_name(file_of(name, skin.slim));
        blocking::unblock(move || {
            // "A.png" is the same file as "a.png" on most Macs.
            let is_same = fs::canonicalize(&to).ok() == fs::canonicalize(&from).ok();
            if to.exists() && !is_same {
                let name = to.file_name().unwrap_or_default().to_string_lossy();
                return Err(ForbError::NameTaken(name.into_owned()));
            }
            fs::rename(&from, &to)?;
            info!("renamed '{}' to '{}'", from.display(), to.display());
            Ok(())
        })
        .await
    }

    /// Moves a saved skin to the Trash.
    pub async fn delete_skin(&self, skin: &SavedSkin) -> ForbResult<()> {
        let path = skin.path.clone();
        blocking::unblock(move || move_to_trash(&path).map(drop)).await?;
        info!("moved the skin '{}' to the Trash", skin.name);
        Ok(())
    }
}

#[cfg(test)]
mod test_skins {
    use futures::executor::block_on;

    use super::{PNG, Skin};
    use crate::testing::forb;

    #[test]
    fn renames_a_saved_skin() {
        let (_root, forb) = forb();
        let with_size = |width: u8| {
            let start = [&PNG[..], b"\r\n\x1a\n\0\0\0\rIHDR"].concat();
            Skin {
                png: [&start[..], &[0, 0, 0, width, 0, 0, 0, 64]].concat(),
                slim: true,
            }
        };
        assert!(block_on(forb.save_skin("Big", &with_size(100))).is_err());
        let skin = with_size(64);
        for name in ["Forest", "Lapis"] {
            block_on(forb.save_skin(name, &skin)).unwrap();
        }
        // The same one again changes nothing, but another one gets its own name.
        block_on(forb.save_skin("Lapis", &skin)).unwrap();
        let mut other = skin.clone();
        other.png.push(0);
        block_on(forb.save_skin("Lapis", &other)).unwrap();
        let saved = block_on(forb.saved_skins()).unwrap();
        assert!(block_on(forb.rename_skin(&saved[0], "Lapis")).is_err());
        block_on(forb.rename_skin(&saved[0], "River")).unwrap();
        let saved = block_on(forb.saved_skins()).unwrap();
        let names: Vec<_> = saved.iter().map(|it| (it.name.as_str(), it.slim)).collect();
        assert_eq!(names, [("Lapis", true), ("Lapis 2", true), ("River", true)]);
    }
}
