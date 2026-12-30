use std::path::Path;

use super::{
    Appearance, Background, Commands, GameSettings, GameSwitch, JavaChoice, Language,
    LauncherSettings, LauncherSwitch, NetworkSettings, SandboxSettings, Settings, SettingsProblem,
    StartIn, Theme, WindowSettings, changed, parse,
};
use crate::{ApiKey, ForbError, LibrarySort, TypedNetwork, WrongNetwork};

fn problem(text: &str) -> (usize, SettingsProblem) {
    match parse(text, Path::new("settings.kdl")).unwrap_err() {
        ForbError::InvalidSettings { line, problem, .. } => (line, problem),
        error => panic!("{error}"),
    }
}

#[test]
fn reads_everything() {
    let settings = parse(
        r#"version 1

java {
    arguments -Xmx6G "-Dname=some value" // Unquoted is fine without a "=".
}

environment {
    VK_DRIVER_FILES "/path/to/kosmickrisp.json"
    MTL_HUD_ENABLED 1
    /- SWITCHED_OFF "1"
}
"#,
        Path::new(""),
    )
    .unwrap()
    .game;

    assert_eq!(
        settings.java_arguments.unwrap(),
        ["-Xmx6G", "-Dname=some value"]
    );
    assert_eq!(settings.environment.len(), 2);
    assert_eq!(
        settings.environment["VK_DRIVER_FILES"],
        "/path/to/kosmickrisp.json"
    );
    assert_eq!(settings.environment["MTL_HUD_ENABLED"], "1");
}

#[test]
fn nothing_set() {
    for text in ["", "version 1\n", "java {}\nenvironment {\n}\n", "java"] {
        assert_eq!(
            parse(text, Path::new("")).unwrap(),
            Settings::default(),
            "{text}"
        );
    }
    // No arguments at all is a choice, unlike a missing line.
    let none = parse("java {\n arguments\n}", Path::new("")).unwrap();
    assert_eq!(none.game.java_arguments, Some(Vec::new()));
}

#[test]
fn newer_format_fails_before_its_new_settings() {
    assert_eq!(
        problem("shiny #true\nversion 2\n"),
        (2, SettingsProblem::TooNew(2))
    );
}

#[test]
fn mistakes_name_their_line() {
    let cases = [
        (
            "version 1\nenviroment {\n}\n",
            2,
            SettingsProblem::Unknown("enviroment".into()),
        ),
        (
            "java {\n    ram \"4G\"\n}\n",
            2,
            SettingsProblem::Unknown("ram".into()),
        ),
        (
            "java {\n    arguments -Xmx4G -Da=b\n}\n",
            2,
            SettingsProblem::NeedsQuotes("arguments".into()),
        ),
        (
            "java {\n    arguments \"-a\"\n    arguments \"-b\"\n}\n",
            3,
            SettingsProblem::Repeated("arguments".into()),
        ),
        (
            "environment {\n    A \"1\"\n    B\n}\n",
            3,
            SettingsProblem::WrongValue("B".into()),
        ),
        (
            "environment {\n    \"A=B\" \"1\"\n}\n",
            2,
            SettingsProblem::WrongValue("A=B".into()),
        ),
        (
            "environment {\n    A #true\n}\n",
            2,
            SettingsProblem::WrongValue("A".into()),
        ),
        (
            "environment {\n    A 1.20\n}\n",
            2,
            SettingsProblem::NeedsQuotes("A".into()),
        ),
        (
            "version \"1\"\n",
            1,
            SettingsProblem::WrongValue("version".into()),
        ),
        (
            "version 0\n",
            1,
            SettingsProblem::WrongValue("version".into()),
        ),
        (
            "window {\n    size 800\n}\n",
            2,
            SettingsProblem::WrongValue("size".into()),
        ),
        (
            "java {\n    use azur\n}\n",
            2,
            SettingsProblem::WrongValue("use".into()),
        ),
        (
            "start-in {\n    world a\n    server b\n}\n",
            3,
            SettingsProblem::WrongValue("server".into()),
        ),
    ];
    for (text, line, expected) in cases {
        assert_eq!(problem(text), (line, expected), "{text}");
    }
}

#[test]
fn an_instance_wins_over_the_global_settings() {
    let read = |text| parse(text, Path::new("")).unwrap().game;
    let global = "java {\n arguments \"-a\"\n}\nenvironment {\n A \"1\"\n B \"1\"\n}";

    let both = read("java {\n arguments \"-b\"\n}\nenvironment {\n B \"2\"\n}").or(read(global));
    assert_eq!(both.java_arguments.unwrap(), ["-b"]);
    assert_eq!(both.environment["A"], "1");
    assert_eq!(both.environment["B"], "2");

    assert_eq!(GameSettings::default().or(read(global)), read(global));
}

#[test]
fn a_sandbox_is_on_until_the_player_says_no() {
    let read = |text| parse(text, Path::new("")).unwrap().game.sandbox;
    assert!(read("").is_on());
    assert!(!read("sandbox { on #false; }").is_on());
    let both = read("sandbox { on #true; read \"/a\"; }")
        .or(read("sandbox { on #false; read \"/b\"; write \"/c\"; }"));
    assert!(both.is_on());
    assert!(both.allows(Path::new("/a/x"), false) && both.allows(Path::new("/b"), false));
    assert!(both.allows(Path::new("/c/x"), true) && both.allows(Path::new("/c"), false));
    assert!(!both.allows(Path::new("/a"), true) && !both.allows(Path::new("/ab"), false));
}

#[test]
fn allowing_folders_keeps_them_once() {
    let mut settings = SandboxSettings::default();
    settings.allow(Path::new("/a"), false);
    settings.allow(Path::new("/a/b"), false);
    assert_eq!(settings.read, [Path::new("/a")]);
    settings.allow(Path::new("/a"), true);
    assert!(settings.read.is_empty());
    assert_eq!(settings.write, [Path::new("/a")]);
    settings.allow_anyway(Path::new("/a"));
    settings.allow_anyway(Path::new("/a"));
    assert!(settings.write.is_empty());
    assert_eq!(settings.read_anyway, [Path::new("/a")]);
    assert!(settings.allows(Path::new("/a/b"), false));
    assert!(!settings.allows(Path::new("/a/b"), true));
    settings.forget(Path::new("/a"));
    assert_eq!(settings, SandboxSettings::default());
}

#[test]
fn broken_kdl_names_its_line() {
    let (line, problem) = problem("version 1\njava {\n    arguments \"-Xmx4G\n}\n");
    assert_eq!(line, 3);
    assert!(matches!(problem, SettingsProblem::Syntax(_)), "{problem}");
}

fn full() -> Settings {
    Settings {
        game: GameSettings {
            discord: Some(false),
            memory_mb: Some(6144),
            java_arguments: Some(vec!["-Da=b c".into(), "\u{200f}".into()]),
            environment: [("A", "1"), ("has space", "x\"y"), ("1", "2"), ("true", "")]
                .map(|(name, value)| (name.into(), value.into()))
                .into(),
            sandbox: SandboxSettings {
                on: Some(false),
                read: vec!["/a b".into(), "/\"c\"".into()],
                write: vec!["/d".into()],
                read_anyway: vec!["/.e".into()],
            },
            java: Some(JavaChoice::Own("/a b/java".into())),
            warnings: Some(false),
            memory_warning: Some(true),
            window: WindowSettings {
                size: Some((1280, 720)),
                fullscreen: Some(true),
            },
            commands: Commands {
                before: Some("echo \"$INST_NAME\"".into()),
                wrapper: Some(String::new()),
                after: Some("say done".into()),
            },
            start_in: Some(StartIn::World("New World".into())),
            libraries: crate::OwnLibraries {
                glfw: Some("/a/libglfw.dylib".into()),
                ..crate::OwnLibraries::default()
            },
            kosmickrisp: Some(true),
            battery: Some(true),
            debug_port: None,
        },
        appearance: Appearance {
            theme: Some(Theme::Light),
            light_theme: Some(Theme::Honey),
            dark_theme: Some(Theme::Own("Red".into())),
            language: Some(Language::Arabic),
            background: Some(Background::Gradient),
            background_tint: Some(80),
            flowers: Some(false),
            font: Some("El Messiri".into()),
            text_size: Some(120),
            playtime: Some(false),
            less_motion: Some(true),
            computer_load: Some(false),
            sort: Some(LibrarySort::Name),
            list: Some(true),
            wrapped_log: Some(true),
            screenshot_sort: Some(crate::ScreenshotSort::Oldest),
            screenshot_groups: Some(false),
            screenshot_size: Some(400),
        },
        launcher: crate::LauncherSettings {
            while_playing: Some(crate::WhilePlaying::MenuBar),
            menu_bar: Some(true),
            notifications: Some(false),
            ready_notification: Some(false),
            play_reminder: Some(120),
            malware_check: Some(false),
            back_up_worlds: Some(false),
            look_for_updates: Some(true),
            offline_name: Some("Steve".into()),
            instance_folders: vec!["/Volumes/Big disk/Forb".into()],
        },
        network: crate::NetworkSettings {
            proxy: Some("http://10.0.0.1:8080".into()),
            downloads: Some(4),
            curseforge_key: ApiKey::new("$2a$10$not/a.key"),
            user_agent: Some("someone/else 1.0".into()),
            microsoft_app: Some("00000000-aaaa-BBBB-1111-0123456789ab".into()),
            discord_app: Some("123456789012345678".into()),
        },
    }
}

/// Every text a player could have written, changed to every other setting.
#[test]
#[cfg_attr(windows, ignore = "has the paths of Unix")]
fn reads_what_it_saved() {
    let texts = [
        "",
        "version 1",
        "version 1\n",
        "// Only a comment.",
        "java { arguments -Xmx6G; }",
        "java { arguments -Xmx6G }; environment { A 1; B 2 }",
        "java {\n    arguments -Xmx6G // Mine.\n    // The end.\n}\n",
        "java\nenvironment\nappearance",
        "java {}\nenvironment {}\nappearance {}",
        "/- java { broken }\nenvironment {\n\tA \\\n  \"1\"\n}",
        "appearance { tint 5; theme dove; language \"de\" } // Last.",
        "sandbox { on #false; read \"/x\" // Pictures.\n write \"/y\" \"/z\"; }",
        "window { size 800 600; }\ncommands { wrapper \"nice -n 5\"; }",
        "start-in { server \"a.net:1\"; }\njava { use mojang; }",
        "launcher { notifications #false; offline-name Steve; }\nnetwork { downloads 2; }",
    ];
    for text in texts {
        for wanted in [
            full(),
            Settings::default(),
            parse(text, Path::new("")).unwrap(),
        ] {
            let new = changed(text, &wanted).unwrap();
            assert_eq!(
                parse(&new, Path::new("")).unwrap(),
                wanted,
                "{text}\n->\n{new}"
            );
            let again = changed(&new, &wanted).unwrap();
            assert_eq!(again, new, "saving twice changed something");
        }
    }
}

#[test]
fn every_theme_can_be_saved_and_read() {
    for theme in Theme::ALL {
        let mut settings = Settings::default();
        settings.appearance.theme = Some(theme.clone());
        if theme != Theme::System {
            settings.appearance.light_theme = Some(theme.clone());
            settings.appearance.dark_theme = Some(theme);
        }
        let text = changed("", &settings).unwrap();
        assert_eq!(parse(&text, Path::new("")).unwrap(), settings, "{text}");
    }
}

#[test]
fn own_themes_keep_their_names() {
    let text = "appearance { theme \"Nord\"; dark-theme \"Catppuccin Frappé\"; \
                light-theme rose-pine-dawn; }";
    let appearance = parse(text, Path::new("")).unwrap().appearance;
    assert_eq!(appearance.theme, Some(Theme::Own("Nord".into())));
    let dark = Theme::Own("Catppuccin Frappé".into());
    assert_eq!(appearance.dark_theme, Some(dark));
    assert_eq!(appearance.light_theme, Some(Theme::RosePineDawn));
}

#[test]
fn saving_keeps_comments() {
    let text = "// Hello.\njava {\n    // Memory.\n    memory-mb 4096 // Enough.\n}\n";
    let mut settings = parse(text, Path::new("")).unwrap();
    settings.game.memory_mb = Some(8192);
    settings.appearance.background_tint = Some(80);
    assert_eq!(
        changed(text, &settings).unwrap(),
        "// Hello.\njava {\n    // Memory.\n    memory-mb 8192 // Enough.\n}\n\nappearance {\n    background-tint 80\n}\n"
    );
}

#[test]
fn switches_keep_only_what_differs() {
    let mut launcher = LauncherSettings::default();
    assert!(!launcher.is_on(LauncherSwitch::MenuBar));
    assert!(launcher.is_on(LauncherSwitch::Notifications));
    launcher.switch(LauncherSwitch::MenuBar, true);
    launcher.switch(LauncherSwitch::Notifications, true);
    assert_eq!(
        (launcher.menu_bar, launcher.notifications),
        (Some(true), None)
    );

    let (mut own, mut global) = (GameSettings::default(), GameSettings::default());
    let switch = GameSwitch::Sandbox;
    assert!(own.is_on(switch, Some(&global)));
    global.switch(switch, false, None);
    assert!(!own.is_on(switch, Some(&global)));
    own.switch(switch, true, Some(&global));
    assert_eq!(own.sandbox.on, Some(true));
    own.switch(switch, false, Some(&global));
    assert_eq!(own.sandbox.on, None);
}

#[test]
fn reads_what_players_type() {
    let mut settings = GameSettings::default();
    let bad = settings.read_variables("A=1\n\n B =x=y \nbroken\n=1\nEMPTY=");
    let found = settings.environment.iter();
    let found: Vec<_> = found.map(|(a, b)| (a.as_str(), b.as_str())).collect();
    assert_eq!(found, [("A", "1"), ("B", "x=y "), ("EMPTY", "")]);
    assert_eq!(bad.as_deref(), Some("broken"));
    assert_eq!(settings.read_variables(""), None);
    assert!(settings.environment.is_empty());

    for (width, height, size) in [
        ("1280", " 720 ", Some((1280, 720))),
        ("1280", "", None),
        ("0", "720", None),
        ("wide", "720", None),
    ] {
        settings.window.read_size(width, height);
        assert_eq!(settings.window.size, size, "{width} x {height}");
    }

    let mut network = NetworkSettings::default();
    for (proxy, downloads, expected, expected_wrong) in [
        (
            " http://10.0.0.1:8080 ",
            "4",
            (Some("http://10.0.0.1:8080"), Some(4)),
            (false, false),
        ),
        // It isn't typed to the end.
        (
            "http://",
            "33",
            (Some("http://10.0.0.1:8080"), Some(4)),
            (true, true),
        ),
        ("", "", (None, None), (false, false)),
    ] {
        let wrong = network.read_typed(TypedNetwork {
            proxy,
            downloads,
            ..TypedNetwork::default()
        });
        assert_eq!((wrong.proxy, wrong.downloads), expected_wrong, "{proxy}");
        let found = (network.proxy.as_deref(), network.downloads);
        assert_eq!(found, expected, "{proxy}");
    }
}

#[test]
fn reads_a_typed_key() {
    let mut network = NetworkSettings::default();
    let mut read = |typed: &str| {
        let wrong = network.read_typed(TypedNetwork {
            curseforge_key: typed,
            ..TypedNetwork::default()
        });
        let wrong = wrong.curseforge_key;
        let key = network.curseforge_key.as_ref();
        (key.map(|it| it.expose().to_owned()), wrong)
    };
    let key = Some("$2a$10$key".to_owned());
    assert_eq!(read(" $2a$10$key\n"), (key.clone(), false));
    assert_eq!(read("two words"), (key, true));
    assert_eq!(read(" "), (None, false));
}

#[test]
fn reads_what_forb_calls_itself() {
    let mut network = NetworkSettings::default();
    let app = "00000000-aaaa-BBBB-1111-0123456789ab";
    let wrong = network.read_typed(TypedNetwork {
        user_agent: " someone/else 1.0 ",
        microsoft_app: app,
        discord_app: "123",
        ..TypedNetwork::default()
    });
    assert_eq!(wrong, WrongNetwork::default());
    assert_eq!(network.user_agent.as_deref(), Some("someone/else 1.0"));
    assert_eq!(network.microsoft_app.as_deref(), Some(app));

    let before = network.clone();
    let typed = [
        ("a\nb", "123", "-1"),
        ("ä", "0000000-0aaaa-1111-1111-0123456789ab", "+1"),
    ];
    for (user_agent, microsoft_app, discord_app) in typed {
        let wrong = network.read_typed(TypedNetwork {
            user_agent,
            microsoft_app,
            discord_app,
            ..TypedNetwork::default()
        });
        assert!(wrong.user_agent && wrong.microsoft_app && wrong.discord_app);
        assert_eq!(network, before);
    }

    network.read_typed(TypedNetwork::default());
    assert_eq!(network, NetworkSettings::default());
}

#[test]
fn old_themes_count_as_the_systems() {
    for name in ["starlight", "dove", "system"] {
        let text = format!("appearance {{ theme {name}; }}");
        let settings = parse(&text, Path::new("")).unwrap();
        assert_eq!(settings.appearance.theme, Some(Theme::System), "{name}");
    }
}

#[test]
fn the_systems_theme_never_shows_itself() {
    let text = "appearance { light-theme system; dark-theme ocean; }";
    let appearance = parse(text, Path::new("")).unwrap().appearance;
    assert_eq!(appearance.system_theme(false), &Theme::Light);
    assert_eq!(appearance.system_theme(true), &Theme::Ocean);
    assert_eq!(
        Settings::default().appearance.system_theme(true),
        &Theme::Dark
    );
}

#[test]
#[cfg_attr(windows, ignore = "has the paths of Unix")]
fn backgrounds_are_absolute() {
    let read = |name: &str| {
        parse(
            &format!("appearance {{ background \"{name}\"; }}"),
            Path::new(""),
        )
    };
    let background = |name| read(name).unwrap().appearance.background;
    assert_eq!(background("newest-screenshot"), Some(Background::Newest));
    assert_eq!(background("gradient"), Some(Background::Gradient));
    // It's from before the gradient.
    assert_eq!(background("colors"), Some(Background::Gradient));
    assert_eq!(
        background("/a/b.png"),
        Some(Background::Picture("/a/b.png".into()))
    );
    assert!(read("b.png").is_err());
}
