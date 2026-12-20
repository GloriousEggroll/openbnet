#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Make the two tarballs openbattlenet.spec builds from, then run rpmbuild.
#
#   packaging/rpm/build.sh          # .src.rpm and .rpm, in target/rpm/
#   packaging/rpm/build.sh --srpm   # .src.rpm only, for COPR or mock
#
# Packages committed changes only (git archive HEAD). Vendors crates into
# cargo-vendor/ so the repository's own vendor/iced_winit stays untouched.
set -eu

mode=-ba
case "${1:-}" in
    --srpm) mode=-bs ;;
    "") ;;
    *) echo "usage: $0 [--srpm]" >&2; exit 2 ;;
esac

cd "$(dirname "$0")/../.."
name=openbattlenet
srcprefix=openbnet
ver=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
spec=packaging/rpm/$name.spec
if ! grep -Eq "^Version:[[:space:]]+$ver\$" "$spec"; then
    echo "$spec: Version does not match Cargo.toml ($ver)" >&2
    exit 1
fi

top=$PWD/target/rpm
rm -rf "$top"
mkdir -p "$top/SOURCES" "$top/work"

git archive --format=tar.gz --prefix="$srcprefix-$ver/" \
    -o "$top/SOURCES/$name-$ver.tar.gz" HEAD

# Vendor from the archived tree so the crates match its Cargo.lock.
tar -xzf "$top/SOURCES/$name-$ver.tar.gz" -C "$top/work"
(cd "$top/work/$srcprefix-$ver" && cargo vendor --locked --quiet cargo-vendor >/dev/null)
tar -cJf "$top/SOURCES/$name-$ver-vendor.tar.xz" -C "$top/work/$srcprefix-$ver" cargo-vendor
rm -rf "$top/work"

rpmbuild "$mode" \
    --define "_topdir $top" \
    --define "_sourcedir $top/SOURCES" \
    "$spec"

find "$top/SRPMS" "$top/RPMS" -name '*.rpm' 2>/dev/null
