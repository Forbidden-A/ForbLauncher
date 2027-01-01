//! From a Microsoft token to a Minecraft one:
//! <https://minecraft.wiki/w/Microsoft_authentication>.

use std::time::{Duration, SystemTime};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;

use crate::{
    ForbResult,
    account::{Endpoints, SignInError, secret::Secret},
    http::{ApiBody, ApiRequest, ApiResponse, Network},
};

/// Anything that lets an account play Java Edition.
const LICENSES: [&str; 4] = [
    "product_minecraft",
    "game_minecraft",
    "product_game_pass_pc",
    "product_game_pass_ultimate",
];

/// A Minecraft session of an account that owns the game.
pub(super) struct Session {
    pub(super) token: Secret,
    pub(super) expires_at: SystemTime,
    pub(super) profile: Profile,
}

/// Who the account is in the game.
#[derive(Deserialize)]
pub(super) struct Profile {
    /// The player's UUID without dashes.
    pub(super) id: String,
    pub(super) name: String,
}

/// Xbox's answer with a token and whose it is.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxToken {
    token: Secret,
    display_claims: DisplayClaims,
}

#[derive(Deserialize)]
struct DisplayClaims {
    xui: Vec<UserClaims>,
}

#[derive(Deserialize)]
struct UserClaims {
    /// The user's hash.
    uhs: String,
}

/// Xbox's answer to an account that it doesn't let in.
#[derive(Deserialize)]
struct XboxRefusal {
    #[serde(rename = "XErr")]
    code: u64,
}

#[derive(Deserialize)]
struct MinecraftToken {
    access_token: Secret,
    /// In seconds.
    expires_in: u64,
}

/// What the account owns.
#[derive(Deserialize)]
struct Licenses {
    #[serde(default)]
    items: Vec<License>,
}

#[derive(Deserialize)]
struct License {
    name: String,
}

/// Signs in to Minecraft, and checks that the account owns it.
pub(super) async fn start_session(
    network: &Network,
    endpoints: &Endpoints,
    microsoft_token: &Secret,
) -> ForbResult<Session> {
    let user = xbox_user(network, endpoints, microsoft_token).await?;
    let (token, expires_at) = minecraft_token(network, endpoints, &user).await?;

    let licenses: Licenses = {
        let origin = format!("{}/entitlements/mcstore", endpoints.minecraft);
        read(
            "Minecraft",
            &network
                .call(as_player(origin, &token, ApiBody::None))
                .await?,
        )?
    };
    let owned = |license: &License| LICENSES.contains(&license.name.as_str());
    if !licenses.items.iter().any(owned) {
        return Err(SignInError::NoMinecraft.into());
    }

    let origin = format!("{}/minecraft/profile", endpoints.minecraft);
    let answer = network
        .call(as_player(origin, &token, ApiBody::None))
        .await?;
    if answer.status == 404 {
        return Err(SignInError::NoPlayerName.into());
    }
    Ok(Session {
        token,
        expires_at,
        profile: read("Minecraft", &answer)?,
    })
}

/// Trades a Microsoft token for an Xbox one.
async fn xbox_user(
    network: &Network,
    endpoints: &Endpoints,
    microsoft_token: &Secret,
) -> ForbResult<XboxToken> {
    let body = json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": format!("d={}", microsoft_token.expose()),
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT",
    });
    let origin = format!("{}/user/authenticate", endpoints.xbox_user);
    read("Xbox", &network.call(xbox(origin, body)).await?)
}

/// Trades an Xbox token for a Minecraft one, returning when it expires.
async fn minecraft_token(
    network: &Network,
    endpoints: &Endpoints,
    user: &XboxToken,
) -> ForbResult<(Secret, SystemTime)> {
    let body = json!({
        "Properties": { "SandboxId": "RETAIL", "UserTokens": [user.token.expose()] },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT",
    });
    let origin = format!("{}/xsts/authorize", endpoints.xbox_xsts);
    let answer = network.call(xbox(origin, body)).await?;
    if answer.status == 401
        && let Ok(refusal) = serde_json::from_str::<XboxRefusal>(&answer.body)
    {
        return Err(SignInError::from_xbox(refusal.code).into());
    }
    let service: XboxToken = read("Xbox", &answer)?;
    let Some(claims) = service.display_claims.xui.first() else {
        return Err(unexpected("Xbox", answer.status).into());
    };

    let identity = format!("XBL3.0 x={};{}", claims.uhs, service.token.expose());
    let origin = format!("{}/authentication/login_with_xbox", endpoints.minecraft);
    let answer = network
        .call(ApiRequest {
            origin,
            headers: Vec::new(),
            body: ApiBody::Json(json!({ "identityToken": identity })),
        })
        .await?;
    // Mojang has to allow each app by hand.
    if answer.status == 403 {
        let details = "Minecraft doesn't accept Forb's app ID".to_owned();
        return Err(SignInError::AppRefused(details).into());
    }

    let token: MinecraftToken = read("Minecraft", &answer)?;
    let expires_at = SystemTime::now() + Duration::from_secs(token.expires_in);
    Ok((token.access_token, expires_at))
}

/// A request to one of Xbox's services.
fn xbox(origin: String, body: serde_json::Value) -> ApiRequest {
    ApiRequest {
        origin,
        headers: vec![("x-xbl-contract-version", "1".into())],
        body: ApiBody::Json(body),
    }
}

/// A request to Minecraft's services with the player's token.
pub(super) fn as_player(origin: String, token: &Secret, body: ApiBody) -> ApiRequest {
    ApiRequest {
        origin,
        headers: vec![("Authorization", format!("Bearer {}", token.expose()))],
        body,
    }
}

/// Reads the answer of `service`, failing if it isn't a success.
fn read<T: DeserializeOwned>(service: &str, answer: &ApiResponse) -> ForbResult<T> {
    if !(200..300).contains(&answer.status) {
        return Err(unexpected(service, answer.status).into());
    }
    Ok(serde_json::from_str(&answer.body)?)
}

/// The error for an answer of `service` that Forb doesn't know.
fn unexpected(service: &str, status: u16) -> SignInError {
    SignInError::UnexpectedAnswer {
        service: service.into(),
        status,
    }
}
