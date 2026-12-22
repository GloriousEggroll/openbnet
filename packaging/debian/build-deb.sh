#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Packages openbnet's programs, built with `cargo build --release`, as a .deb
# for the Ubuntu release it runs on. Its library dependencies are worked out
# by dpkg-shlibdeps.
#
# Usage: packaging/debian/build-deb.sh <version> <gamelogin.exe> <out-dir> [wpewebkit]
#
# Ubuntu has no WPE WebKit 2.54, which openbnet-webpane needs: with the
# fourth argument, the one packaging/wpewebkit/build.sh installed at
# /usr/lib/openbattlenet/wpewebkit, it goes into the package there. Without
# it, and without openbnet-webpane, openbattlenet opens the shop's pages in
# the web browser.

set -eu

[ $# -ge 3 ] && [ $# -le 4 ] || {
    echo "usage: $0 <version> <gamelogin.exe> <out-dir> [wpewebkit]" >&2
    exit 2
}
version=$1
exe=$2
out=$3
wpe=${4:-}
wpe_prefix=/usr/lib/openbattlenet/wpewebkit
root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)

. /etc/os-release
package=openbattlenet
revision=1~ubuntu$VERSION_ID
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# dpkg-shlibdeps takes the libraries in debian/<package> for the package's.
stage=$work/debian/$package

sh "$root/packaging/install.sh" "$stage" /usr "$root/target/release" "$exe"
extra=
if [ -n "$wpe" ]; then
    # What it runs with: not its headers.
    mkdir -p "$stage$wpe_prefix"
    (cd "$wpe" && tar cf - --exclude=include --exclude=lib/pkgconfig .) |
        tar xf - -C "$stage$wpe_prefix"
    # Its web pages run in the bubblewrap sandbox; videos play by GStreamer.
    extra=', bubblewrap, xdg-dbus-proxy'
fi
# Debian keeps the licence with the documentation.
mkdir -p "$stage/usr/share/doc/$package"
mv "$stage/usr/share/licenses/$package/COPYING" "$stage/usr/share/doc/$package/copyright"
rm -r "$stage/usr/share/licenses"

# dpkg-shlibdeps wants a source package around the programs.
mkdir -p "$work/debian"
printf 'Source: %s\n\nPackage: %s\nArchitecture: amd64\n' "$package" "$package" \
    > "$work/debian/control"
# By paths from $work, which tell dpkg-shlibdeps whose they are.
elves=$(cd "$work" && find "debian/$package/usr" -type f ! -name '*.exe' -exec sh -c \
    'head -c4 "$1" | grep -q "^.ELF"' _ {} \; -print)
# shellcheck disable=SC2086 # one argument each
shlibs=$(cd "$work" && dpkg-shlibdeps -O -l"$stage$wpe_prefix/lib" -e $elves |
    sed -n 's/^shlibs:Depends=//p')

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
Depends: $shlibs, python3, $loaded$extra
Recommends: libvulkan1${wpe:+, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good}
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
