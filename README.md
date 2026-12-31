# Forb

An opinionated Minecraft launcher for MacOS, Windows and Linux, written in Rust.

> [!WARNING]
> Forb is currently in beta and not ready for general use.

![Home in the Light theme](screenshot.png)

![Home in the Dark theme](screenshot-dark.png)

![Home in the Dracula theme](screenshot-dracula.png)

- Every instance is a window with a changable screenshot, and flowers that grow with playtime.
- Mods, modpacks, resource packs and shaders from Modrinth and CurseForge, with updates that can be rolledback.
- A sandbox that keeps games away from all files except their own and what you allow.
- Binary search that finds the mod that causes a problem.
- Servers for friends, made from the version and mods of an instance.
- Imports from Prism Launcher, MultiMC, Modrinth App, CurseForge, GDLauncher, ATLauncher and the official launcher.

Everything else is in [features.md](features.md).

## Install

Forb is in beta, and its files are on the [releases page](https://github.com/Forbidden-A/ForbLauncher/releases). The versions for Windows and Linux are built and pass the automatic tests, but I have not used or tested them.

- **MacOS:** Unzip Forb and move it to Applications. It isn't notarized, thus it's blocked until you allow it in System Settings → Privacy & Security → Open Anyway.
- **Windows:** Open the setup. If Windows warns about it, choose More info → Run anyway.
- **Linux:** Make the AppImage executable and open it. The sandbox needs `bubblewrap` installed.

## Limits of the sandbox

- It doesn't cover the network, so a game can still reach other programs on your computer through it.
- A malicious mod can use your Minecraft session until it expires through memory.
- With X11 on Linux, a game can read what you type in other windows.

## Build

Forb needs the newest stable [Rust](https://rustup.rs) and these packages:

```sh
# Ubuntu and Debian
sudo apt install build-essential pkg-config libfontconfig-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev bubblewrap

# Arch
sudo pacman -S --needed base-devel fontconfig wayland libxkbcommon libxkbcommon-x11 libxcb bubblewrap

# Fedora
sudo dnf install gcc gcc-c++ pkgconf-pkg-config fontconfig-devel wayland-devel libxkbcommon-devel libxkbcommon-x11-devel libxcb-devel bubblewrap

# macOS
xcode-select --install

# Windows
winget install --id Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

Then this starts it:

```sh
cargo run --release --locked -p forb-gpui
```

These scripts make the files of a release:

```sh
scripts/make-app.sh       # macOS app
scripts/make-appimage.sh  # Linux app, with patchelf
scripts/make-windows.ps1  # Windows app, with NSIS for the setup
```

## License

Forb is licensed under the [GPL-3.0-only](LICENSE). The licenses of everything in it are in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).

Not an official Minecraft product. Not affiliated or associated with Mojang or Microsoft.

AI notice: AI was used quite a bit to speed up development for this version, but I review it, and it passes by my standards. I use it as my main launcher now. But please review the code yourself before relying on it blindly.
