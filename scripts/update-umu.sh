#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Replaces the umu-launcher zipapp bundled in crates/openbnet-runner with the
# one from an upstream release, and rewrites the VERSION and SHA256 files the
# crate embeds alongside it.
#
# Usage: scripts/update-umu.sh <version> [destination-dir]
#
# destination-dir defaults to crates/openbnet-runner/vendor/umu and exists so
# the script can be tried out on a scratch copy.

set -eu

usage() {
    echo "usage: $0 <umu-launcher version, e.g. 1.4.4> [destination-dir]" >&2
    exit 2
}

[ $# -ge 1 ] && [ $# -le 2 ] || usage
version=$1
case $version in
    '' | *[!0-9A-Za-z._-]*) echo "error: invalid version: $version" >&2; exit 2 ;;
esac

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
dest=${2:-$root/crates/openbnet-runner/vendor/umu}
[ -d "$dest" ] || { echo "error: no such directory: $dest" >&2; exit 1; }

repo=https://github.com/Open-Wine-Components/umu-launcher
tarball=umu-launcher-$version-zipapp.tar
tarball_url=$repo/releases/download/$version/$tarball
license_url=https://raw.githubusercontent.com/Open-Wine-Components/umu-launcher/$version/LICENSE

fetch() {
    if command -v curl >/dev/null 2>&1; then
        curl --fail --location --silent --show-error --output "$2" "$1"
    elif command -v wget >/dev/null 2>&1; then
        wget --quiet --output-document="$2" "$1"
    else
        echo "error: need curl or wget" >&2
        return 1
    fi
}

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
trap 'exit 1' HUP INT TERM

echo "downloading $tarball_url"
fetch "$tarball_url" "$work/$tarball"
echo "downloading $license_url"
fetch "$license_url" "$work/LICENSE"

mkdir "$work/x"
tar -xf "$work/$tarball" -C "$work/x" umu/umu-run
zipapp=$work/x/umu/umu-run

# Refuse anything that is not a Python zipapp before it replaces the vendored
# copy.
head -n 1 "$zipapp" | grep -q '^#!.*python' || {
    echo "error: umu/umu-run in $tarball is not a Python zipapp" >&2
    exit 1
}

sum=$(sha256sum "$zipapp" | cut -d ' ' -f 1)
tar_sum=$(sha256sum "$work/$tarball" | cut -d ' ' -f 1)

install -m 644 "$zipapp" "$dest/umu-run"
install -m 644 "$work/LICENSE" "$dest/LICENSE"
printf '%s\n' "$version" >"$dest/VERSION"
printf '%s\n' "$sum" >"$dest/SHA256"

echo
echo "updated $dest to umu-launcher $version"
echo "compare with $repo/releases/tag/$version:"
echo "  $tar_sum  $tarball"
echo "  $sum  umu/umu-run"
