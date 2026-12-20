#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Set a new version everywhere it is recorded (`just bump` runs this):
#
#   packaging/bump-version.sh 0.2.0 "Short summary"
#   git commit -am "Release 0.2.0"
#   git tag -a v0.2.0                # its message becomes the release notes
#   git push origin main v0.2.0      # CI builds the packages and the release
#
# Updates Cargo.toml ([workspace.package]), Cargo.lock (all openbnet* crates),
# packaging/rpm/openbattlenet.spec, and packaging/debian/changelog.
set -eu

[ $# -ge 1 ] || { echo "usage: $0 NEW_VERSION [CHANGE]" >&2; exit 2; }
new=$1
note=${2:-New release.}
case $new in
    [0-9]*.[0-9]*.[0-9]*) ;;
    *) echo "version must look like 1.2.3" >&2; exit 2 ;;
esac
case $new in *[!0-9.]*) echo "version must look like 1.2.3" >&2; exit 2 ;; esac

cd "$(dirname "$0")/.."
maint=${MAINTAINER:-"GloriousEggroll <gloriouseggroll@gmail.com>"}
old=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
[ "$old" != "$new" ] || { echo "already at $new" >&2; exit 1; }

# Cargo.toml: the first top-level `version =` is [workspace.package].
sed -i "0,/^version = \"$old\"/s//version = \"$new\"/" Cargo.toml
# Cargo.lock: update every workspace crate matching openbnet or openbnet-*.
awk -v new="$new" '
    prev ~ /^name = "openbnet(-[a-z]+)*"$/ && /^version = / { $0 = "version = \"" new "\"" }
    { print; prev = $0 }
' Cargo.lock > Cargo.lock.tmp && mv Cargo.lock.tmp Cargo.lock

spec=packaging/rpm/openbattlenet.spec
sed -i -e "s/^\(Version:[[:space:]]*\).*/\1$new/" \
       -e "s/^\(Release:[[:space:]]*\).*/\11%{?dist}/" "$spec"
entry="* $(LC_ALL=C date +'%a %b %d %Y') $maint - $new-1\\
- $note"
sed -i "/^%changelog/a\\
$entry\\
" "$spec"

deb=packaging/debian/changelog
{
    printf 'openbattlenet (%s-1) unstable; urgency=medium\n\n  * %s\n\n -- %s  %s\n\n' \
        "$new" "$note" "$maint" "$(LC_ALL=C date -R)"
    cat "$deb"
} > "$deb.tmp" && mv "$deb.tmp" "$deb"

echo "openbnet $old -> $new. Next:"
echo "  git commit -am \"Release $new\" && git tag -a v$new   # message = release notes"
echo "  git push origin main v$new"
