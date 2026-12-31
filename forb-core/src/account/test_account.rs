//! Tests for signing in, with a server that stands in for the real ones.

use std::{
    io::Cursor,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use futures::{
    executor::block_on,
    future::{Either, select},
    pin_mut,
};
use image::{ImageFormat, Rgba, RgbaImage};
use tempfile::TempDir;

use super::{Accounts, Endpoints, GameAccount, SignInError, SignInStep, keychain::Keychain};
use crate::{
    Dir, Forb, ForbError,
    http::{FakeServer, Network},
};

/// Everything goes well, and the session lasts a day.
fn all_well(path: &str, body: &str) -> (u16, String) {
    let xbox = r#"{"Token":"XBOX","DisplayClaims":{"xui":[{"uhs":"HASH"}]}}"#;
    let answer = match path {
        "/ms/devicecode" => {
            assert!(body.contains("scope=XboxLive.signin"), "{body}");
            r#"{"device_code":"DEVICE","user_code":"ABCD1234","verification_uri":"https://microsoft.com/link","expires_in":900,"interval":0}"#
        }
        "/ms/token" => {
            r#"{"access_token":"MICROSOFT","refresh_token":"REFRESH","expires_in":3600}"#
        }
        "/user/authenticate" => {
            assert!(body.contains("d=MICROSOFT"), "{body}");
            xbox
        }
        "/xsts/authorize" => xbox,
        "/authentication/login_with_xbox" => {
            assert!(body.contains("XBL3.0 x=HASH;XBOX"), "{body}");
            r#"{"access_token":"MINECRAFT","expires_in":86400}"#
        }
        "/entitlements/mcstore" => r#"{"items":[{"name":"game_minecraft"}]}"#,
        "/minecraft/profile" => r#"{"id":"0123456789abcdef0123456789abcdef","name":"Forb"}"#,
        path => panic!("{path}"),
    };
    (200, answer.into())
}

/// `path` answers with `status` and `answer`, everything else goes well.
fn except(
    path: &'static str,
    status: u16,
    answer: &'static str,
) -> impl Fn(&str, &str) -> (u16, String) + Send {
    move |asked, body| {
        if asked == path {
            (status, answer.into())
        } else {
            all_well(asked, body)
        }
    }
}

fn forb(server: &FakeServer) -> (TempDir, Forb) {
    let root = tempfile::tempdir().unwrap();
    let mut forb = Forb::new(Dir::at(root.path()).unwrap()).unwrap();
    let inner = Arc::get_mut(&mut forb.inner).unwrap();
    inner.network = Network::for_tests();
    inner.accounts = Accounts {
        keychain: Keychain::Memory(Mutex::default()),
        endpoints: Endpoints {
            microsoft: format!("{}/ms", server.url),
            xbox_user: server.url.clone(),
            xbox_xsts: server.url.clone(),
            minecraft: server.url.clone(),
            sessions: format!("{}/sessions", server.url),
        },
        ..Accounts::default()
    };
    (root, forb)
}

fn sign_in_error(answer: impl Fn(&str, &str) -> (u16, String) + Send + 'static) -> SignInError {
    let server = FakeServer::start(Box::new(answer));
    let (_root, forb) = forb(&server);
    let error = match block_on(forb.sign_in()).unwrap_err() {
        ForbError::SignIn(error) => error,
        error => panic!("{error}"),
    };
    assert_eq!(forb.accounts(), super::AccountsSnapshot::default());
    error
}

fn token(account: Option<GameAccount>) -> Option<String> {
    account.unwrap().token.map(|it| it.expose().to_owned())
}

#[test]
fn signs_in_and_remembers() {
    let server = FakeServer::start(Box::new(all_well));
    let (root, forb) = forb(&server);
    assert!(block_on(forb.account_to_play(None)).unwrap().is_none());

    let account = block_on(forb.sign_in()).unwrap();
    assert_eq!(account.name, "Forb");
    let snapshot = forb.accounts();
    assert_eq!(snapshot.accounts, std::slice::from_ref(&account));
    assert_eq!(snapshot.selected.as_ref(), Some(&account.id));
    assert_eq!(snapshot.sign_in, None);

    // A session that's still good isn't asked for again.
    let asked = server.asked.lock().unwrap().len();
    let played = block_on(forb.account_to_play(None)).unwrap();
    assert_eq!(token(played).as_deref(), Some("MINECRAFT"));
    assert_eq!(server.asked.lock().unwrap().len(), asked);

    block_on(forb.refresh_accounts()).unwrap();
    assert_eq!(forb.accounts(), snapshot);
    let file = std::fs::read_to_string(root.path().join("accounts.json")).unwrap();
    for secret in ["MICROSOFT", "MINECRAFT", "REFRESH", "XBOX"] {
        assert!(!file.contains(secret), "{file}");
    }

    block_on(forb.sign_out(&account.id)).unwrap();
    assert_eq!(forb.accounts(), super::AccountsSnapshot::default());
    assert!(block_on(forb.account_to_play(None)).unwrap().is_none());
}

#[test]
fn shows_the_code_and_cancels_on_drop() {
    let pending = r#"{"error":"authorization_pending"}"#;
    let server = FakeServer::start(Box::new(except("/ms/token", 400, pending)));
    let (_root, forb) = forb(&server);

    {
        let sign_in = forb.sign_in();
        let code = async {
            let mut seen = 0;
            loop {
                if let Some(SignInStep::WaitingForPlayer { code, url, .. }) =
                    forb.accounts().sign_in
                {
                    return (code, url);
                }
                seen = forb.wait_for_change(seen).await;
            }
        };
        pin_mut!(sign_in, code);
        match block_on(select(sign_in, code)) {
            Either::Right((shown, _)) => {
                assert_eq!(
                    shown,
                    ("ABCD1234".into(), "https://microsoft.com/link".into())
                );
            }
            Either::Left((result, _)) => panic!("{result:?}"),
        }
    }
    assert_eq!(forb.accounts().sign_in, None);
}

#[test]
fn renews_an_old_session() {
    let server = FakeServer::start(Box::new(except(
        "/authentication/login_with_xbox",
        200,
        r#"{"access_token":"SHORT","expires_in":60}"#,
    )));
    let (_root, forb) = forb(&server);
    block_on(forb.sign_in()).unwrap();

    server.answer_with(|path, body| {
        if path == "/ms/token" {
            assert!(body.contains("refresh_token=REFRESH"), "{body}");
        }
        all_well(path, body)
    });
    let played = block_on(forb.account_to_play(None)).unwrap();
    assert_eq!(token(played).as_deref(), Some("MINECRAFT"));
}

#[test]
fn plays_offline_if_the_servers_are_down() {
    let server = FakeServer::start(Box::new(except(
        "/authentication/login_with_xbox",
        200,
        r#"{"access_token":"SHORT","expires_in":60}"#,
    )));
    let (_root, forb) = forb(&server);
    block_on(forb.sign_in()).unwrap();

    // The old session works until it ends.
    server.answer_with(except("/xsts/authorize", 503, ""));
    let played = block_on(forb.account_to_play(None)).unwrap();
    assert_eq!(token(played).as_deref(), Some("SHORT"));

    let ended = r#"{"access_token":"ENDED","expires_in":0}"#;
    server.answer_with(except("/authentication/login_with_xbox", 200, ended));
    block_on(forb.sign_in()).unwrap();
    server.answer_with(except("/xsts/authorize", 503, ""));
    let played = block_on(forb.account_to_play(None)).unwrap();
    assert_eq!(token(played), None);

    // But not if the player has to do something.
    server.answer_with(except("/ms/token", 400, r#"{"error":"invalid_grant"}"#));
    assert!(matches!(
        block_on(forb.account_to_play(None)),
        Err(ForbError::SessionEnded { .. })
    ));
}

#[test]
fn explains_why_it_fails() {
    use SignInError as E;

    let refused =
        r#"{"error":"invalid_client","error_description":"AADSTS7000218: No secret.\r\nTrace ID"}"#;
    for (path, status, answer, expected) in [
        (
            "/ms/devicecode",
            400,
            refused,
            E::AppRefused("invalid_client: AADSTS7000218: No secret.".into()),
        ),
        (
            "/ms/token",
            400,
            r#"{"error":"authorization_declined"}"#,
            E::Declined,
        ),
        (
            "/ms/token",
            400,
            r#"{"error":"expired_token"}"#,
            E::CodeExpired,
        ),
        (
            "/xsts/authorize",
            401,
            r#"{"XErr":2148916233}"#,
            E::NoXboxProfile,
        ),
        (
            "/xsts/authorize",
            401,
            r#"{"XErr":2148916238}"#,
            E::FamilyNeeded,
        ),
        ("/xsts/authorize", 401, r#"{"XErr":1}"#, E::XboxRefused(1)),
        (
            "/authentication/login_with_xbox",
            403,
            "{}",
            E::AppRefused("Minecraft doesn't accept Forb's app ID".into()),
        ),
        (
            "/entitlements/mcstore",
            200,
            r#"{"items":[]}"#,
            E::NoMinecraft,
        ),
        ("/minecraft/profile", 404, "{}", E::NoPlayerName),
        (
            "/user/authenticate",
            500,
            "",
            E::UnexpectedAnswer {
                service: "Xbox".into(),
                status: 500,
            },
        ),
    ] {
        assert_eq!(
            sign_in_error(except(path, status, answer)),
            expected,
            "{path}"
        );
    }
}

#[test]
fn a_code_runs_out() {
    let server = FakeServer::start(Box::new(except(
        "/ms/devicecode",
        200,
        r#"{"device_code":"DEVICE","user_code":"A","verification_uri":"u","expires_in":0,"interval":0}"#,
    )));
    let (_root, forb) = forb(&server);
    let before = SystemTime::now();
    assert!(matches!(
        block_on(forb.sign_in()),
        Err(ForbError::SignIn(SignInError::CodeExpired))
    ));
    assert!(before.elapsed().unwrap() < Duration::from_secs(5));
}

#[test]
fn changes_skins_and_capes() {
    const PNG: &[u8] = b"\x89PNG skin";
    let server = FakeServer::start(Box::new(all_well));
    let (_root, forb) = forb(&server);
    let account = block_on(forb.sign_in()).unwrap().id;
    let bodies = Arc::new(Mutex::new(Vec::new()));
    server.answer_with({
        let bodies = bodies.clone();
        move |path, body| {
            bodies
                .lock()
                .unwrap()
                .push((path.to_owned(), body.to_owned()));
            (200, "{}".into())
        }
    });
    let skin = crate::Skin {
        png: PNG.into(),
        slim: true,
    };
    block_on(forb.wear_skin(&account, &skin)).unwrap();
    block_on(forb.wear_cape(&account, Some("cape"))).unwrap();
    block_on(forb.wear_cape(&account, None)).unwrap();
    let sent = std::mem::take(&mut *bodies.lock().unwrap());
    let paths: Vec<_> = sent.iter().map(|it| it.0.as_str()).collect();
    let capes = "/minecraft/profile/capes/active";
    assert_eq!(paths, ["/minecraft/profile/skins", capes, capes]);
    assert!(sent[0].1.contains("name=\"variant\"\r\n\r\nslim\r\n"));
    assert!(sent[0].1.contains("name=\"file\"; filename=\"skin.png\""));
    assert_eq!(sent[1].1, r#"{"capeId":"cape"}"#);
    assert_eq!(sent[2].1, "");

    // Says why Mojang refused.
    let refusal = r#"{"path":"/","errorMessage":"profile does not own cape"}"#;
    server.answer_with(move |_, _| (400, refusal.into()));
    let error = block_on(forb.wear_cape(&account, Some("cape"))).unwrap_err();
    assert!(matches!(error, ForbError::MinecraftRefused(it) if it.contains("own cape")));
    server.answer_with(|_, _| (429, String::new()));
    let error = block_on(forb.wear_skin(&account, &skin)).unwrap_err();
    assert!(matches!(error, ForbError::TooManyChanges));
}

#[test]
fn keeps_the_skin_for_the_next_start() {
    let server = FakeServer::start(Box::new(all_well));
    let (_root, forb) = forb(&server);
    let account = block_on(forb.sign_in()).unwrap().id;
    assert_eq!(block_on(forb.known_head(&account)), None);

    server.answer_with(|_, _| (200, "{}".into()));
    let mut png = Cursor::new(Vec::new());
    let picture = RgbaImage::from_pixel(64, 64, Rgba([200, 0, 0, 255]));
    picture.write_to(&mut png, ImageFormat::Png).unwrap();
    let skin = crate::Skin {
        png: png.into_inner(),
        slim: false,
    };
    let head = skin.head();
    assert!(head.is_some());
    block_on(forb.wear_skin(&account, &skin)).unwrap();
    assert_eq!(block_on(forb.known_head(&account)), head);

    // Without an answer, it stays.
    server.answer_with(|_, _| (404, String::new()));
    assert!(block_on(forb.current_head(&account)).is_err());
    assert_eq!(block_on(forb.known_head(&account)), head);

    // The player went back to a usual one.
    let asked = format!("/sessions/{account}");
    server.answer_with(move |path, _| {
        assert_eq!(path, asked);
        (200, r#"{"properties":[]}"#.into())
    });
    assert_eq!(block_on(forb.current_head(&account)).unwrap(), None);
    assert_eq!(block_on(forb.known_head(&account)), None);
}

#[test]
fn keeps_accounts_that_it_cant_read() {
    let newer = r#"{"version":99,"selected":null,"accounts":[]}"#;
    for text in [newer, "broken"] {
        let server = FakeServer::start(Box::new(all_well));
        let (root, forb) = forb(&server);
        let file = root.path().join("accounts.json");
        let account = block_on(forb.sign_in()).unwrap();

        std::fs::write(&file, text).unwrap();
        assert!(block_on(forb.select_account(&account.id)).is_err());
        assert!(block_on(forb.sign_out(&account.id)).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);

        block_on(forb.sign_in()).unwrap();
        block_on(forb.refresh_accounts()).unwrap();
        assert_eq!(forb.accounts().accounts, std::slice::from_ref(&account));
        let entries = std::fs::read_dir(root.path()).unwrap().flatten();
        let mut backups = entries.map(|it| it.path()).filter(|it| {
            let name = it.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with("accounts-") && name.ends_with(".json")
        });
        let backup = backups.next().expect("no backup");
        assert_eq!(std::fs::read_to_string(backup).unwrap(), text);
        assert!(backups.next().is_none());
    }
}

#[test]
fn a_busy_server_ends_nothing() {
    let busy = r#"{"error":"temporarily_unavailable","error_description":"Busy."}"#;
    for status in [429, 503] {
        let server = FakeServer::start(Box::new(all_well));
        let (_root, forb) = forb(&server);
        let short = except(
            "/authentication/login_with_xbox",
            200,
            r#"{"access_token":"SHORT","expires_in":60}"#,
        );

        // The player's code is still good.
        let is_first = Mutex::new(true);
        server.answer_with(move |path, body| {
            if path == "/ms/token" && std::mem::take(&mut *is_first.lock().unwrap()) {
                return (status, busy.into());
            }
            short(path, body)
        });
        block_on(forb.sign_in()).unwrap();

        // So is the old session.
        server.answer_with(except("/ms/token", status, busy));
        let played = block_on(forb.account_to_play(None)).unwrap();
        assert_eq!(token(played).as_deref(), Some("SHORT"), "{status}");
    }
}
