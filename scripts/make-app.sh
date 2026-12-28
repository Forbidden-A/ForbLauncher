#!/bin/bash
# Makes target/Forb.app, and the zip that a release on GitHub needs.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' forb-gpui/Cargo.toml | head -1)
cargo build --release -p forb-gpui

app=target/Forb.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "${CARGO_TARGET_DIR:-target}/release/forb-gpui" "$app/Contents/MacOS/forb"
sed "s/>VERSION</>$version</; s/>NUMBERS</>${version%%-*}</" forb-gpui/assets/Info.plist > "$app/Contents/Info.plist"
cp -R forb-gpui/assets/*.lproj "$app/Contents/Resources/"

for icon in Forb Modpack; do
    iconutil -c icns "forb-gpui/assets/$icon.iconset" -o "$app/Contents/Resources/$icon.icns"
done

# "-" signs without an Apple account. Set FORB_SIGN_AS to sign with one.
codesign --force --options runtime --entitlements forb-gpui/assets/Forb.entitlements \
    --sign "${FORB_SIGN_AS:--}" "$app"

case $(uname -m) in
    arm64) computer=aarch64 ;;
    *) computer=$(uname -m) ;;
esac
zip="target/Forb-$version-macos-$computer.zip"
rm -f "$zip"
ditto -c -k --keepParent "$app" "$zip"
echo "Made $app and $zip"
if pgrep -xq forb; then
    echo "Forb is still running the version from before. Quit it, then open the new one"
fi

# Forb only installs an update by itself if it's signed. "minisign -G -p <file>" makes a key
# once, and a copy of <file>, the public half, belongs into forb-core/signing.pub.
if [[ ! -s forb-core/signing.pub ]]; then
    echo "Without a key in forb-core/signing.pub, Forb only shows that there's an update"
elif [[ -t 0 ]]; then
    minisign -S -x "$zip.minisig" -m "$zip" -t "Forb $version"
    echo "The release on GitHub needs $zip.minisig too"
else
    echo "Not signed, because only a terminal can ask for the key's password"
fi
