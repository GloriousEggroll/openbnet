#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds openbnet-webpane against the WPE WebKit of packaging/wpewebkit/
# build.sh:
#
#   packaging/wpewebkit/build-webpane.sh <tree> [prefix]
#
# <tree> is that build, unpacked anywhere; [prefix] is where the package puts
# it, /usr/lib/openbattlenet/wpewebkit by default, and where the program finds
# it by its rpath.

set -eu

[ $# -ge 1 ] && [ $# -le 2 ] || { echo "usage: $0 <tree> [prefix]" >&2; exit 2; }
tree=$(CDPATH='' cd -- "$1" && pwd)
prefix=${2:-/usr/lib/openbattlenet/wpewebkit}
root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)

# Its pkg-config files name the prefix: here, they name the tree.
pc=$root/target/webpane/pkgconfig
mkdir -p "$pc"
for file in "$tree"/lib/pkgconfig/*.pc; do
    sed "s|$prefix|$tree|g" "$file" > "$pc/$(basename "$file")"
done

cd "$root"
PKG_CONFIG_PATH=$pc${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH} \
RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,-rpath,$prefix/lib" \
CARGO_TARGET_DIR=$root/target/webpane \
    cargo build --release --locked -p openbnet-webpane
cp target/webpane/release/openbnet-webpane target/release/
