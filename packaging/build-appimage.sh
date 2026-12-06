#!/bin/sh
# Builds the release binary and packs it as an AppImage:
#   packaging/build-appimage.sh [APPIMAGETOOL]
# APPIMAGETOOL: the appimagetool executable (default: appimagetool on PATH).
# The result: dist/CC_Flash_Programmer-<version>-<arch>.AppImage.
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"
tool=${1:-${APPIMAGETOOL:-appimagetool}}
arch=$(uname -m)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

cargo build --release --bin cc-flash-prog

appdir=target/appimage/AppDir
rm -rf "$appdir"
mkdir -p "$appdir/usr/bin" "$appdir/usr/share/applications" \
    "$appdir/usr/share/icons/hicolor/scalable/apps" "$appdir/usr/share/icons/hicolor/256x256/apps"
install -m 0755 target/release/cc-flash-prog "$appdir/usr/bin/cc-flash-prog"
strip "$appdir/usr/bin/cc-flash-prog"
install -m 0644 packaging/cc-flash-prog.desktop "$appdir/usr/share/applications/"
install -m 0644 packaging/cc-flash-prog.svg "$appdir/usr/share/icons/hicolor/scalable/apps/"
if command -v magick >/dev/null 2>&1; then
    magick -background none packaging/cc-flash-prog.svg -resize 256x256 \
        "$appdir/usr/share/icons/hicolor/256x256/apps/cc-flash-prog.png"
elif command -v rsvg-convert >/dev/null 2>&1; then
    rsvg-convert -w 256 -h 256 packaging/cc-flash-prog.svg \
        -o "$appdir/usr/share/icons/hicolor/256x256/apps/cc-flash-prog.png"
fi
ln -s usr/share/applications/cc-flash-prog.desktop "$appdir/cc-flash-prog.desktop"
ln -s usr/share/icons/hicolor/scalable/apps/cc-flash-prog.svg "$appdir/cc-flash-prog.svg"
ln -s cc-flash-prog.svg "$appdir/.DirIcon"
cat > "$appdir/AppRun" <<'RUN'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
exec "$here/usr/bin/cc-flash-prog" "$@"
RUN
chmod 0755 "$appdir/AppRun"

mkdir -p dist
out="dist/CC_Flash_Programmer-$version-$arch.AppImage"
# Runs without FUSE too.
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=$arch "$tool" --no-appstream "$appdir" "$out"
echo "$out"
