#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds the WPE WebKit that openbnet-webpane needs, for distributions that
# do not ship 2.54 or newer (Ubuntu), into a prefix of openbnet's own:
#
#   packaging/wpewebkit/build.sh <prefix> <destdir> [work-dir]
#
# installs it to <destdir><prefix>, where the package puts it; it runs from
# <prefix>, as WebKit finds its own processes by the path it was built for.
# openbnet-webpane is then built against it with packaging/wpewebkit/env.sh.
#
# Only what the pane uses is built: its own WPE platform (no Wayland, DRM or
# libwpe backends), with video and the web process sandbox, without
# accessibility, spell checking, gamepads, speech, WebDriver or docs.

set -eu

[ $# -ge 2 ] && [ $# -le 3 ] || { echo "usage: $0 <prefix> <destdir> [work-dir]" >&2; exit 2; }
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
. "$here/version.sh"
prefix=$1
dest=$2
work=${3:-$(mktemp -d)}
mkdir -p "$work"
work=$(CDPATH='' cd -- "$work" && pwd)

tarball=$work/wpewebkit-$WPEWEBKIT_VERSION.tar.xz
if [ ! -f "$tarball" ]; then
    curl -fsSL --retry 3 -o "$tarball.part" "$WPEWEBKIT_URL"
    mv "$tarball.part" "$tarball"
fi
echo "$WPEWEBKIT_SHA256  $tarball" | sha256sum -c -

source=$work/wpewebkit-$WPEWEBKIT_VERSION
[ -d "$source" ] || tar xJf "$tarball" -C "$work"

# WebKit keeps the paths of the sandbox's helpers as it found them. Fedora's
# build images reach them by /usr/sbin, which is /usr/bin there but not on
# every computer (Nobara, for one): /usr/bin is where all three put them.

cmake -S "$source" -B "$work/build" -G Ninja \
    -DPORT=WPE \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX="$prefix" \
    -DCMAKE_INSTALL_LIBDIR=lib \
    -DCMAKE_INSTALL_RPATH="$prefix/lib" \
    -DBWRAP_EXECUTABLE=/usr/bin/bwrap \
    -DDBUS_PROXY_EXECUTABLE=/usr/bin/xdg-dbus-proxy \
    -DENABLE_WPE_PLATFORM=ON \
    -DENABLE_WPE_PLATFORM_DRM=OFF \
    -DENABLE_WPE_PLATFORM_HEADLESS=OFF \
    -DENABLE_WPE_PLATFORM_WAYLAND=OFF \
    -DENABLE_WPE_LEGACY_API=OFF \
    -DENABLE_WPE_QT_API=OFF \
    -DENABLE_DOCUMENTATION=OFF \
    -DENABLE_INTROSPECTION=OFF \
    -DENABLE_JOURNALD_LOG=OFF \
    -DENABLE_WEBDRIVER=OFF \
    -DENABLE_SPELLCHECK=OFF \
    -DENABLE_SPEECH_SYNTHESIS=OFF \
    -DENABLE_GAMEPAD=OFF \
    -DENABLE_MINIBROWSER=OFF \
    -DENABLE_API_TESTS=OFF \
    -DUSE_ATK=OFF \
    -DUSE_FLITE=OFF \
    -DUSE_LIBBACKTRACE=OFF \
    -DUSE_LIBHYPHEN=OFF \
    -DUSE_SYSPROF_CAPTURE=OFF \
    -DUSE_SYSTEM_UNIFDEF=OFF
cmake --build "$work/build"
DESTDIR=$dest cmake --install "$work/build" --strip
# Headers and the like only serve to build openbnet-webpane: they stay in
# the build's own copy.
