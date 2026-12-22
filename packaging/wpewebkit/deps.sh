#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# What packaging/wpewebkit/build.sh needs on the distribution it runs on,
# and what openbnet-webpane needs to be built against its result:
#
#   packaging/wpewebkit/deps.sh install    installs them (as root)
#   packaging/wpewebkit/deps.sh versions   prints the versions that would be
#                                           installed, which say when a build
#                                           has to be made again
#
# The lists are deps-<distribution>.txt beside this file.

set -eu

[ $# -eq 1 ] || { echo "usage: $0 install|versions" >&2; exit 2; }
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
. /etc/os-release
case $ID in
    ubuntu | debian) family=ubuntu ;;
    fedora) family=fedora ;;
    arch) family=arch ;;
    *) echo "error: no list of packages for $ID" >&2; exit 1 ;;
esac
packages=$(grep -v '^#' "$here/deps-$family.txt")

# shellcheck disable=SC2086 # one argument each
case $1-$family in
    install-ubuntu)
        apt-get update
        DEBIAN_FRONTEND=noninteractive apt-get -y install --no-install-recommends $packages
        ;;
    install-fedora) dnf -y install $packages ;;
    install-arch) pacman -Syu --noconfirm --needed $packages ;;
    versions-ubuntu)
        apt-get update > /dev/null
        apt-cache policy $packages | grep -E '^[^ ]|Candidate'
        ;;
    versions-fedora) dnf -q repoquery --latest-limit 1 --qf '%{name} %{evr}\n' $packages ;;
    versions-arch)
        pacman -Sy > /dev/null
        pacman -Si $packages | grep -E '^(Name|Version)'
        ;;
    *) echo "usage: $0 install|versions" >&2; exit 2 ;;
esac
