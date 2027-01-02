#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Packages openbnet's programs, built with `cargo build --release`, as an
# AppImage for x86_64:
#
#   packaging/appimage/build.sh <version> <gamelogin.exe> <out-dir> [target-dir]
#
# The helpers go in where packaging/install.sh puts them, so openbattlenet
# finds them in ../libexec/openbnet inside the image. The shop's pages are
# not in the image: without WPE WebKit they open in the browser.
#
# The AppImage still uses the host's python3 (the bundled umu-run is a Python
# program), keyring, and GTK 4 and WebKitGTK 6.0 for the sign-in window (or
# the browser fallback when they are not there).
#
# appimagetool is taken from APPIMAGETOOL when set, else from PATH, else
# downloaded once to target/ and checked against its published checksum.

set -eu

[ $# -ge 3 ] && [ $# -le 4 ] || {
    echo "usage: $0 <version> <gamelogin.exe> <out-dir> [target-dir]" >&2
    exit 2
}
version=$1
exe=$2
out=$3
root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
target=${4:-$root/target/release}
tool_version=1.9.1
tool_sum=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0

appdir=$(mktemp -d)
trap 'rm -rf "$appdir"' EXIT

sh "$root/packaging/install.sh" "$appdir" /usr "$target" "$exe"
install -Dm644 "$root/crates/openbnet/assets/openbattlenet.desktop" \
    "$appdir/openbattlenet.desktop"
install -Dm644 "$root/crates/openbnet/assets/openbattlenet.svg" \
    "$appdir/openbattlenet.svg"
cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
# Run openbattlenet from this AppDir's layout.
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$(readlink -f "$0")")" && pwd)
exec "$here/usr/bin/openbattlenet" "$@"
EOF
chmod 0755 "$appdir/AppRun"

tool=${APPIMAGETOOL:-}
if [ -z "$tool" ]; then
    tool=$(command -v appimagetool || true)
fi
if [ -z "$tool" ]; then
    tool=$root/target/appimagetool-$tool_version-x86_64.AppImage
    if [ ! -f "$tool" ]; then
        url="https://github.com/AppImage/appimagetool/releases/download/$tool_version/appimagetool-x86_64.AppImage"
        echo "==> downloading appimagetool $tool_version"
        curl -fsSL --retry 3 -o "$tool.part" "$url"
        mv "$tool.part" "$tool"
        chmod 0755 "$tool"
    fi
fi
if [ ! -x "$tool" ]; then
    echo "$0: appimagetool is not executable: $tool" >&2
    exit 1
fi
if [ "$tool" = "$root/target/appimagetool-$tool_version-x86_64.AppImage" ]; then
    echo "$tool_sum  $tool" | sha256sum -c -
fi

# True when $1 is an AppImage file (ELF header followed by the "AI" magic).
is_appimage() {
    [ -f "$1" ] || return 1
    magic_elf=$(dd if="$1" bs=1 count=4 2>/dev/null | od -An -tx1 | tr -d ' \n')
    magic_ai=$(dd if="$1" bs=1 skip=8 count=3 2>/dev/null | od -An -tx1 | tr -d ' \n')
    [ "$magic_elf" = "7f454c46" ] || return 1
    case "$magic_ai" in
        414901 | 414902) return 0 ;;
        *) return 1 ;;
    esac
}

mkdir -p "$out"
image=$out/openbattlenet-$version-x86_64.AppImage
rm -f "$image" "${image}.zsync"
update_info=${APPIMAGE_UPDATE_INFO:-gh-releases-zsync|GloriousEggroll|openbnet|latest|openbattlenet-*-x86_64.AppImage.zsync}
# The AppImage runtime of appimagetool itself needs FUSE to mount; extracting
# first avoids that, as on machines and runners without it.
if is_appimage "$tool"; then
    ARCH=x86_64 VERSION="$version" APPIMAGE_EXTRACT_AND_RUN=1 \
        "$tool" --appimage-extract-and-run --no-appstream -u "$update_info" "$appdir" "$image"
else
    ARCH=x86_64 VERSION="$version" \
        "$tool" --no-appstream -u "$update_info" "$appdir" "$image"
fi
chmod 0755 "$image"
[ -f "${image}.zsync" ] && echo "==> ${image}.zsync"
echo "==> $image"
