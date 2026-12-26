#!/usr/bin/env bash
# Builds dist/oxideck_<version>_<architecture>.deb. It works on the Ubuntu release it is built on, and later ones.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(scripts/version.sh)
architecture=$(dpkg --print-architecture)
target=${CARGO_TARGET_DIR:-hub/target}
output=${OXIDECK_DIST:-dist}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root=$work/root

cargo build --release --locked --manifest-path hub/Cargo.toml

install -Dm755 -s -t "$root/usr/bin" "$target/release/oxideck-hub" "$target/release/deck"
icons=$root/usr/share/icons/hicolor
install -Dm644 hub/assets/dev.oxideck.Hub.svg "$icons/scalable/apps/dev.oxideck.Hub.svg"
install -Dm644 hub/assets/dev.oxideck.Hub-symbolic.svg "$icons/symbolic/apps/dev.oxideck.Hub-symbolic.svg"
# The same files that `oxideck-hub install` writes when there is no package.
fill() {
  mkdir -p "$(dirname "$2")"
  sed 's|"@PROGRAM@"|/usr/bin/oxideck-hub|' "$1" > "$2"
  chmod 644 "$2"
}
fill hub/assets/oxideck-hub.service "$root/usr/lib/systemd/user/oxideck-hub.service"
fill hub/assets/dev.oxideck.Hub.desktop "$root/usr/share/applications/dev.oxideck.Hub.desktop"

# Debian wants the license here, each line set in by a space and empty lines as a dot.
mkdir -p "$root/usr/share/doc/oxideck"
{
  cat <<COPYRIGHT
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: OxiDeck
Source: https://github.com/Ajinkyasp99/Oxideck

Files: *
Copyright: 2026 Ajinkya Patil
Comment: The licenses of the libraries inside the programs are in THIRD-PARTY.txt
 and RUST-LIBRARY.html.gz, in this folder.
License: MIT
COPYRIGHT
  sed '1,/^Copyright/d' LICENSE | sed '1{/^$/d}; s/^$/./; s/^/ /'
} > "$root/usr/share/doc/oxideck/copyright"
# The programs contain Rust libraries, and Rust's own, whose licenses have to come along.
scripts/third-party-licenses.py > "$root/usr/share/doc/oxideck/THIRD-PARTY.txt"
gzip -9nc "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" \
  > "$root/usr/share/doc/oxideck/RUST-LIBRARY.html.gz"
chmod 644 "$root"/usr/share/doc/oxideck/*

# The libraries come from the programs themselves. The rest is loaded or started while running:
# the screen (GStreamer), the clipboard (xclip), finding the laptop (Avahi) and the icons (librsvg).
mkdir "$work/debian"
echo "Source: oxideck" > "$work/debian/control"
libraries=$(cd "$work" && dpkg-shlibdeps -O root/usr/bin/oxideck-hub root/usr/bin/deck)
libraries=${libraries#shlibs:Depends=}

mkdir -p "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: oxideck
Version: $version
Architecture: $architecture
Maintainer: Ajinkya Patil <Ajinkyasp99@users.noreply.github.com>
Installed-Size: $(du -sk --exclude=DEBIAN "$root" | cut -f1)
Depends: $libraries, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-plugins-bad, gstreamer1.0-plugins-ugly, xclip, avahi-daemon, librsvg2-common
Recommends: adb, scrcpy
Section: utils
Priority: optional
Homepage: https://ajinkyasp99.github.io/Oxideck/
Description: Use your laptop, phone and tablet as one
 OxiDeck joins a Linux laptop, an Android phone and an Android tablet on
 your own Wi-Fi: answer AI agents, use the laptop's screen, and share text
 and files.
CONTROL

mkdir -p "$output"
package=$output/oxideck_${version}_${architecture}.deb
dpkg-deb --root-owner-group --build "$root" "$package" >&2
echo "$package"
