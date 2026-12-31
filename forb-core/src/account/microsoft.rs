//! Microsoft's side of the sign-in with a short code that the player types into a website:
//! <https://learn.microsoft.com/entra/identity-platform/v2-oauth2-device-code>.

use std::time::{Duration, Instant};

use async_io::Timer;
use serde::Deserialize;
use tracing::warn;

use crate::{
    ForbError, ForbResult, NetworkError, NetworkSettings,
    account::{Endpoints, SignInError, is_busy, secret::Secret},
    http::{ApiBody, ApiRequest, ApiResponse, Network},
};

/// What Forb asks for, where the second one makes Microsoft send a refresh token.
const SCOPE: &str = "XboxLive.signin offline_access";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// How long to wait before asking again if Microsoft doesn't say.
const DEFAULT_INTERVAL: Duration = Duration::from_secs(5);
/// How much slower to ask each time the server wants it.
const SLOW_DOWN: Duration = Duration::from_secs(5);

/// A code for the player, and what Forb asks with whether it was used.
#[derive(Deserialize)]
pub(super) struct DeviceCode {
    device_code: Secret,
    /// The app that asked for the code.
    #[serde(skip)]
    app: String,
    pub(super) user_code: String,
    pub(super) verification_uri: String,
    /// In seconds.
    pub(super) expires_in: u64,
    /// In seconds.
    interval: Option<u64>,
}

/// What Microsoft gives for a finished sign-in.
#[derive(Deserialize)]
pub(super) struct MicrosoftTokens {
    pub(super) access_token: Secret,
    pub(super) refresh_token: Secret,
}

/// Microsoft's answer if it doesn't give what Forb asked for.
#[derive(Deserialize)]
struct Refusal {
    error: String,
    #[serde(default)]
    error_description: String,
}

/// The ID of the player's own app, or of Forb's.
fn app(network: &Network) -> String {
    let own = network.settings().microsoft_app;
    own.unwrap_or_else(|| NetworkSettings::MICROSOFT_APP.into())
}

/// Asks Microsoft for a code that the player can sign in with.
pub(super) async fn request_code(
    network: &Network,
    endpoints: &Endpoints,
) -> ForbResult<DeviceCode> {
    let app = app(network);
    let fields = vec![("client_id", app.clone()), ("scope", SCOPE.into())];
    let origin = format!("{}/devicecode", endpoints.microsoft);
    let answer = network.call(form(origin, fields)).await?;
    if answer.status == 200 {
        let code = serde_json::from_str(&answer.body)?;
        return Ok(DeviceCode { app, ..code });
    }

    Err(app_refused(&answer))
}

/// Asks until the player used the code, declined, or ran out of time.
pub(super) async fn wait_for_player(
    network: &Network,
    endpoints: &Endpoints,
    code: &DeviceCode,
) -> ForbResult<MicrosoftTokens> {
    let expires_at = Instant::now() + Duration::from_secs(code.expires_in);
    let mut interval = code.interval.map_or(DEFAULT_INTERVAL, Duration::from_secs);

    while Instant::now() + interval < expires_at {
        Timer::after(interval).await;

        let fields = vec![
            ("client_id", code.app.clone()),
            ("grant_type", DEVICE_GRANT.into()),
            ("device_code", code.device_code.expose().into()),
        ];
        let answer = match network.call(token_request(endpoints, fields)).await {
            Ok(answer) => answer,
            Err(ForbError::Network(NetworkError::Timeout { .. })) => {
                interval *= 2;
                continue;
            }
            Err(ForbError::Network(error)) => {
                warn!("can't ask Microsoft about the code: {error}");
                continue;
            }
            Err(error) => return Err(error),
        };
        if answer.status == 200 {
            return Ok(serde_json::from_str(&answer.body)?);
        }
        if is_busy(answer.status) {
            // It said that Forb asks too often.
            if answer.status == 429 {
                interval *= 2;
            }
            continue;
        }

        match refusal(&answer).map(|it| it.error).as_deref() {
            Some("authorization_pending") => {}
            Some("slow_down") => interval += SLOW_DOWN,
            Some("authorization_declined" | "access_denied") => {
                return Err(SignInError::Declined.into());
            }
            Some("expired_token") => break,
            _ => return Err(app_refused(&answer)),
        }
    }

    Err(SignInError::CodeExpired.into())
}

/// Trades a refresh token for new tokens, after which the old one soon stops working.
pub(super) async fn refresh(
    network: &Network,
    endpoints: &Endpoints,
    refresh_token: &Secret,
) -> ForbResult<MicrosoftTokens> {
    let fields = vec![
        ("client_id", app(network)),
        ("grant_type", "refresh_token".into()),
        ("refresh_token", refresh_token.expose().into()),
        ("scope", SCOPE.into()),
    ];
    let answer = network.call(token_request(endpoints, fields)).await?;
    if answer.status == 200 {
        return Ok(serde_json::from_str(&answer.body)?);
    }

    match refusal(&answer).map(|it| it.error).as_deref() {
        // The player changed their password, removed Forb, or didn't play for months.
        Some("invalid_grant" | "interaction_required") => Err(SignInError::SignInAgain.into()),
        _ => Err(app_refused(&answer)),
    }
}

/// A request for tokens with `fields`.
fn token_request(endpoints: &Endpoints, fields: Vec<(&'static str, String)>) -> ApiRequest {
    form(format!("{}/token", endpoints.microsoft), fields)
}

/// A request that sends `fields` like a form on a website.
fn form(origin: String, fields: Vec<(&'static str, String)>) -> ApiRequest {
    ApiRequest {
        origin,
        headers: Vec::new(),
        body: ApiBody::Form(fields),
    }
}

/// Why Microsoft refused, if the answer says so.
fn refusal(answer: &ApiResponse) -> Option<Refusal> {
    serde_json::from_str(&answer.body).ok()
}

/// The error for an answer without tokens, with Microsoft's text, which names the problem with
/// the app and holds no secrets.
fn app_refused(answer: &ApiResponse) -> ForbError {
    match refusal(answer) {
        Some(refusal) if !is_busy(answer.status) => {
            let details = refusal.error_description.lines().next().unwrap_or_default();
            SignInError::AppRefused(format!("{}: {details}", refusal.error))
        }
        _ => SignInError::UnexpectedAnswer {
            service: "Microsoft".into(),
            status: answer.status,
        },
    }
    .into()
}
