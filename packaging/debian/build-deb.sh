#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Packages openbnet's programs, built with `cargo build --release`, as a .deb
# for the Ubuntu release it runs on. Its library dependencies are worked out
# by dpkg-shlibdeps.
#
# Usage: packaging/debian/build-deb.sh <version> <gamelogin.exe> <out-dir>
#
# Ubuntu has no WPE WebKit 2.x, so openbnet-webpane is not built there and
# openbattlenet opens the shop's pages in the web browser.

set -eu

[ $# -eq 3 ] || { echo "usage: $0 <version> <gamelogin.exe> <out-dir>" >&2; exit 2; }
version=$1
exe=$2
out=$3
root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)

. /etc/os-release
package=openbattlenet
revision=1~ubuntu$VERSION_ID
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
stage=$work/stage

sh "$root/packaging/install.sh" "$stage" /usr "$root/target/release" "$exe"
# Debian keeps the licence with the documentation.
mkdir -p "$stage/usr/share/doc/$package"
mv "$stage/usr/share/licenses/$package/COPYING" "$stage/usr/share/doc/$package/copyright"
rm -r "$stage/usr/share/licenses"

# dpkg-shlibdeps wants a source package around the programs.
mkdir -p "$work/debian"
printf 'Source: %s\n\nPackage: %s\nArchitecture: amd64\n' "$package" "$package" \
    > "$work/debian/control"
elves=$(find "$stage/usr/bin" "$stage/usr/libexec" -type f ! -name '*.exe')
# shellcheck disable=SC2086 # one argument each
shlibs=$(cd "$work" && dpkg-shlibdeps -O -e $elves 2>/dev/null | sed -n 's/^shlibs:Depends=//p')

# Loaded while it runs, so not found by dpkg-shlibdeps: windows, drawing,
# sound.
loaded='libegl1, libwayland-client0, libwayland-egl1, libxkbcommon0, libxkbcommon-x11-0,
 libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libdbus-1-3, libpulse0'

size=$(du -sk "$stage" | cut -f1)
mkdir -p "$stage/DEBIAN"
cat > "$stage/DEBIAN/control" <<EOF
Package: $package
Version: $version-$revision
Architecture: amd64
Maintainer: OpenBattlenet <https://github.com/GloriousEggroll/openbnet>
Installed-Size: $size
Depends: $shlibs, python3, $loaded
Recommends: libvulkan1
Section: games
Priority: optional
Homepage: https://github.com/GloriousEggroll/openbnet
Description: Unofficial launcher for Battle.net games
 OpenBattlenet is an unofficial, open-source launcher for Battle.net games on
 Linux. It installs and updates games and runs them through umu and Proton.
EOF

mkdir -p "$out"
dpkg-deb --root-owner-group --build "$stage" \
    "$out/${package}_${version}-${revision}_amd64.deb"
