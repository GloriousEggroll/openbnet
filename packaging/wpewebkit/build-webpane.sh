#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds openbnet-webpane against the WPE WebKit of packaging/wpewebkit/
# build.sh, installed at <prefix> (in the build container, where the package
# will put it):
#
#   packaging/wpewebkit/build-webpane.sh <prefix>
#
# The program finds the libraries there by its rpath.

set -eu

[ $# -eq 1 ] || { echo "usage: $0 <prefix>" >&2; exit 2; }
prefix=$1
root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)

cd "$root"
PKG_CONFIG_PATH=$prefix/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH} \
RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,-rpath,$prefix/lib" \
CARGO_TARGET_DIR=$root/target/webpane \
    cargo build --release --locked -p openbnet-webpane
cp target/webpane/release/openbnet-webpane target/release/
