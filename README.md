# Forb

An opinionated Minecraft launcher for macOS, Windows and Linux, written in Rust.

- Mods, modpacks, resource packs and shaders from Modrinth, with updates that can be undone.
- Imports from Prism Launcher, MultiMC, Modrinth App, CurseForge, GDLauncher, ATLauncher and the official launcher.
- Games run in a sandbox that sees none of your files except their own folder and what you allow. It doesn't cover the network, so a game can still reach other programs on your computer through it. A malicious mod can also use your Minecraft session until it expires. With X11 on Linux, it can also read what you type in other windows.
- Binary search that finds a mod that crashed the game.

Forb is in beta. The versions for Windows and Linux are built and pass the automatic tests, but nobody has played with them.

## Build

```sh
cargo run -p forb-gpui
scripts/make-app.sh       # macOS app
scripts/make-appimage.sh  # Linux app
scripts/make-windows.ps1  # Windows app
```

On Linux, the sandbox needs `bubblewrap`.

## License

Forb is licensed under the [GPL-3.0-only](LICENSE). The licenses of everything in it are in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).

Not an official Minecraft product. Not affiliated or associated with Mojang or Microsoft.
