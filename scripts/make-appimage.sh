#!/bin/bash
# Makes the AppImage that a release on GitHub needs, on Linux with patchelf.
# It runs on systems that are at least as new as the one that made it.
set -euo pipefail
cd "$(dirname "$0")/.."

computer=$(uname -m)
case $computer in
    x86_64)
        tool_sum=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
        runtime_sum=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
    aarch64)
        tool_sum=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
        runtime_sum=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
    *) echo "There are no tools for $computer"; exit 1 ;;
esac
name=io.github.forbidden-a.forb
version=$(sed -n 's/^version = "\(.*\)"/\1/p' forb-gpui/Cargo.toml | head -1)
cargo build --release -p forb-gpui

app=target/Forb.AppDir
rm -rf "$app"
mkdir -p "$app/usr/bin" "$app/usr/lib" "$app/usr/share/applications" "$app/usr/share/mime/packages"
cp "${CARGO_TARGET_DIR:-target}/release/forb-gpui" "$app/usr/bin/forb"
ln -s usr/bin/forb "$app/AppRun"

# Not every desktop has these. The others look for them here first.
for library in libxcb-xkb.so.1 libxkbcommon.so.0 libxkbcommon-x11.so.0; do
    found=$(ldd "$app/usr/bin/forb" | sed -n "s/^\t$library => \(.*\) (.*/\1/p")
    cp "$found" "$app/usr/lib/$library"
done
patchelf --force-rpath --set-rpath '$ORIGIN/../lib' "$app/usr/bin/forb"

cp "forb-gpui/assets/linux/$name.desktop" "$app/usr/share/applications/"
cp "forb-gpui/assets/linux/$name.xml" "$app/usr/share/mime/packages/"
ln -s "usr/share/applications/$name.desktop" "$app/$name.desktop"
for size in 16 32 128 256 512; do
    folder="$app/usr/share/icons/hicolor/${size}x$size/apps"
    mkdir -p "$folder"
    cp "forb-gpui/assets/Forb.iconset/icon_${size}x$size.png" "$folder/$name.png"
done
ln -s "usr/share/icons/hicolor/256x256/apps/$name.png" "$app/$name.png"
ln -s "$name.png" "$app/.DirIcon"

# download <address> <SHA-256> <to>
download() {
    if echo "$2  $3" | sha256sum -c --status 2>/dev/null; then
        return
    fi
    curl -fL --retry 3 -o "$3.part" "https://github.com/AppImage/$1"
    echo "$2  $3.part" | sha256sum -c --quiet
    mv "$3.part" "$3"
}
tools=target/appimage
mkdir -p "$tools"
download "appimagetool/releases/download/1.9.1/appimagetool-$computer.AppImage" "$tool_sum" "$tools/tool"
download "type2-runtime/releases/download/20251108/runtime-$computer" "$runtime_sum" "$tools/runtime"
chmod +x "$tools/tool"

image="target/Forb-$version-linux-$computer.AppImage"
# Without FUSE, the tool has to unpack itself.
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=$computer "$tools/tool" --no-appstream \
    --runtime-file "$tools/runtime" "$app" "$image"
echo "Made $image"

if [[ ! -s forb-core/signing.pub ]]; then
    echo "Without a key in forb-core/signing.pub, Forb only shows that there's an update"
elif [[ -t 0 ]]; then
    minisign -S -x "$image.minisig" -m "$image" -t "Forb $version"
    echo "The release on GitHub needs $image.minisig too"
else
    echo "Not signed, because only a terminal can ask for the key's password"
fi
