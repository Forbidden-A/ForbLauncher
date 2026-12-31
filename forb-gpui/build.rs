//! Gives forb.exe its icon and what Windows shows about it.

use std::env;

const FILES: [&str; 3] = ["Forb.rc", "Forb.ico", "Modpack.ico"];

/// Builds the icon and the version into the program, which only does something for Windows.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for file in FILES {
        println!("cargo:rerun-if-changed=assets/windows/{file}");
    }
    let version = env!("CARGO_PKG_VERSION");
    let numbers = ["MAJOR", "MINOR", "PATCH"].map(|it| env::var(format!("CARGO_PKG_VERSION_{it}")));
    let [major, minor, patch] = numbers.map(|it| it.expect("Cargo gives the version"));
    // Nothing happens for other systems.
    embed_resource::compile_for(
        "assets/windows/Forb.rc",
        ["forb-gpui"],
        [
            format!("VERSION=\"{version}\""),
            format!("NUMBERS={major},{minor},{patch},0"),
        ],
    )
    .manifest_optional()
    .expect("Forb needs its icon");
}
