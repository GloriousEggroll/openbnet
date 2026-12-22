#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Installs openbnet's programs, built with `cargo build --release`, and its
# desktop files into a staging directory, as the distribution packages lay
# them out:
#
#   <prefix>/bin/openbattlenet
#   <prefix>/libexec/openbnet/   the helpers, which openbattlenet looks for
#                                 in ../libexec/openbnet
#   <prefix>/share/applications/openbattlenet.desktop
#   <prefix>/share/icons/hicolor/scalable/apps/openbattlenet.svg
#   <prefix>/lib/openbattlenet/wpewebkit/   the WPE WebKit openbnet-webpane
#                                            runs with, if given
#
# Usage: packaging/install.sh <destdir> [prefix] [target-dir] [gamelogin.exe] [wpewebkit]
#
# A helper that was not built is left out: openbattlenet works without it.
# [wpewebkit] is the build of packaging/wpewebkit/build.sh, unpacked; only
# what it runs with goes in, not its headers.

set -eu

[ $# -ge 1 ] && [ $# -le 5 ] || {
    echo "usage: $0 <destdir> [prefix] [target-dir] [gamelogin.exe] [wpewebkit]" >&2
    exit 2
}
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
dest=$1
prefix=${2:-/usr}
target=${3:-$root/target/release}
exe=${4:-$target/openbnet-gamelogin.exe}
wpe=${5:-}

bin=$dest$prefix/bin
libexec=$dest$prefix/libexec/openbnet
share=$dest$prefix/share

install -Dm755 "$target/openbattlenet" "$bin/openbattlenet"
for helper in openbnet-webview openbnet-webpane openbnet-voice; do
    if [ -f "$target/$helper" ]; then
        install -Dm755 "$target/$helper" "$libexec/$helper"
    fi
done
if [ -f "$exe" ]; then
    install -Dm644 "$exe" "$libexec/openbnet-gamelogin.exe"
fi
if [ -n "$wpe" ]; then
    mkdir -p "$dest$prefix/lib/openbattlenet/wpewebkit"
    (cd "$wpe" && tar cf - --exclude=./include --exclude=./lib/pkgconfig .) |
        tar xf - -C "$dest$prefix/lib/openbattlenet/wpewebkit"
fi
install -Dm644 "$root/crates/openbnet/assets/openbattlenet.desktop" \
    "$share/applications/openbattlenet.desktop"
install -Dm644 "$root/crates/openbnet/assets/openbattlenet.svg" \
    "$share/icons/hicolor/scalable/apps/openbattlenet.svg"
install -Dm644 "$root/COPYING" "$share/licenses/openbattlenet/COPYING"
install -Dm644 "$root/NOTICE" "$share/doc/openbattlenet/NOTICE"
install -Dm644 "$root/README.md" "$share/doc/openbattlenet/README.md"
