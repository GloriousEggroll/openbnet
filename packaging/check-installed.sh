#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Checks an installed OpenBattlenet package: its files are where
# packaging/install.sh puts them, and each program and library in it finds
# the libraries it needs. The release workflow runs it in a clean container
# of the package's release, after installing the package there.
#
# Usage: packaging/check-installed.sh [prefix]

set -eu

prefix=${1:-/usr}
failed=0
fail() {
    echo "check-installed: $*" >&2
    failed=1
}

for file in bin/openbattlenet libexec/openbnet/openbnet-webview \
    libexec/openbnet/openbnet-voice libexec/openbnet/openbnet-webpane \
    libexec/openbnet/openbnet-gamelogin.exe \
    share/applications/openbattlenet.desktop \
    share/icons/hicolor/scalable/apps/openbattlenet.svg \
    share/doc/openbattlenet/NOTICE; do
    [ -f "$prefix/$file" ] || fail "missing $prefix/$file"
done
[ -d "$prefix/lib/openbattlenet/wpewebkit" ] || fail "missing $prefix/lib/openbattlenet/wpewebkit"

# The sandbox's helpers, by the paths WebKit was built with: they are where
# their packages put them, and not by a way that only the build image has.
webkit=$prefix/lib/openbattlenet/wpewebkit/lib/libWPEWebKit-2.0.so
for helper in bwrap xdg-dbus-proxy; do
    [ -f "$webkit" ] || break
    path=$(grep -a -o -E "/[a-z/]+/$helper" "$webkit" | head -n1 || true)
    case $path in
        /usr/bin/"$helper") [ -x "$path" ] || fail "$path is not installed" ;;
        *) fail "WebKit runs $helper as ${path:-?}, not /usr/bin/$helper" ;;
    esac
done

# Every ELF file: the programs, and WPE WebKit's libraries and processes.
places=
for place in bin/openbattlenet libexec/openbnet lib/openbattlenet; do
    [ ! -e "$prefix/$place" ] || places="$places $prefix/$place"
done
# shellcheck disable=SC2086 # one argument each
elves=$(find $places -type f ! -name '*.exe' -exec sh -c \
    'head -c4 "$1" | grep -q "^.ELF"' _ {} \; -print)
[ -n "$elves" ] || fail "no programs found"
for elf in $elves; do
    missing=$(ldd "$elf" 2>/dev/null | grep 'not found' || true)
    [ -z "$missing" ] || fail "$elf lacks: $(echo "$missing" | tr -s ' \t\n' ' ')"
done

if [ "$failed" = 0 ]; then
    echo "check-installed: $(echo "$elves" | wc -l) programs and libraries, all found"
fi
exit "$failed"
