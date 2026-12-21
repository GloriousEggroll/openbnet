# SPDX-License-Identifier: GPL-3.0-or-later
#
# Building, testing and packaging openbnet. CI runs these same recipes, so
# what passes here is what passes there.
#
#   just               list the recipes
#   just pre-commit    format, clippy, docs and unit tests
#   just ci            everything CI's test job runs
#
# Nothing here is needed to build openbnet: it is a plain cargo workspace
# (`cargo build --release --workspace`). Each recipe is a few commands that
# can be run by hand.

version := `sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1`
msrv := `sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml | head -n1`
# Root in a container, sudo on a desktop or a CI runner.
sudo := if `id -u` == "0" { "" } else { "sudo" }

# Where `just install` puts things; DESTDIR and PREFIX as with make.
destdir := env_var_or_default("DESTDIR", "")
prefix := env_var_or_default("PREFIX", "/usr")
libexecdir := env_var_or_default("LIBEXECDIR", prefix + "/libexec/openbnet")

# List the recipes
default:
    @just --list --unsorted

# ---- build and test: CI runs these recipes ---------------------------------

# Check formatting (advisory in CI until upstream reformats the tree)
fmt-check:
    cargo fmt --all -- --check

# Clippy with warnings as errors (advisory in CI until existing warnings are fixed)
clippy:
    cargo clippy --locked --all-targets -- -D warnings

# Docs with warnings as errors (advisory in CI until private doc links are fixed)
doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --document-private-items

# Clippy and docs
lint: clippy doc

# Unit tests for the default workspace members
# (`openbnet-tact` spawns child processes while holding flock locks, so run its tests single-threaded;
# `the_registry_is_imported_by_the_editor` relies on bash's `echo` and fails where /bin/sh is dash)
test:
    OPENBNET_WEBPANE=/nonexistent cargo test --locked --workspace \
        --exclude openbnet-tact \
        --exclude openbnet-webview \
        --exclude openbnet-webpane \
        --exclude openbnet-gamelogin \
        --exclude xkbcommon-sys \
        -- --skip the_registry_is_imported_by_the_editor
    cargo test --locked -p openbnet-tact -- --test-threads=1 --skip a_program_with_an_open_file_is_noticed

# Unit tests for the GTK 4 / WebKitGTK 6.0 sign-in window
test-webview:
    cargo test --locked -p openbnet-webview

# Unit tests for the WPE WebKit web pane (needs WPE WebKit 2.54+)
test-webpane:
    cargo test --locked -p openbnet-webpane

# Build the release binaries for the default workspace members
build:
    cargo build --locked --release

# Build the GTK 4 / WebKitGTK 6.0 sign-in window
build-webview:
    cargo build --locked --release -p openbnet-webview

# Build the WPE WebKit web pane (needs WPE WebKit 2.54+)
build-webpane:
    cargo build --locked --release -p openbnet-webpane

# Build the Windows game sign-in helper (needs mingw-w64 and x86_64-pc-windows-gnu target)
build-gamelogin:
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
        cargo build --locked --release -p openbnet-gamelogin --target x86_64-pc-windows-gnu

# Everything CI's test job runs
ci: fmt-check clippy doc test test-webview build build-webview

# Format, clippy, docs and unit tests: before committing
pre-commit: fmt-check lint test

# Format the code
fmt:
    cargo fmt --all

# Check default members and openbnet-webview build with the oldest supported Rust
msrv toolchain=msrv:
    cargo +{{ toolchain }} check --locked --all-targets
    cargo +{{ toolchain }} check --locked --all-targets -p openbnet-webview

# ---- install ---------------------------------------------------------------

# Install openbattlenet, any built helpers, desktop entry and icon
install:
    #!/bin/sh
    set -eu
    test -x target/release/openbattlenet || { echo "target/release/openbattlenet not built: run 'just build' first" >&2; exit 1; }
    root="{{ destdir }}{{ prefix }}"
    probe=$root
    while [ ! -e "$probe" ] && [ "$probe" != "/" ]; do
        probe=$(dirname "$probe")
    done
    as_root=""
    if [ "$(id -u)" -ne 0 ] && [ ! -w "$probe" ]; then
        as_root="sudo"
    fi
    $as_root install -Dm755 target/release/openbattlenet "{{ destdir }}{{ prefix }}/bin/openbattlenet"
    $as_root install -Dm755 target/release/openbnet-voice "{{ destdir }}{{ libexecdir }}/openbnet-voice"
    if [ -x target/release/openbnet-webview ]; then
        $as_root install -Dm755 target/release/openbnet-webview "{{ destdir }}{{ libexecdir }}/openbnet-webview"
    fi
    if [ -x target/release/openbnet-webpane ]; then
        $as_root install -Dm755 target/release/openbnet-webpane "{{ destdir }}{{ libexecdir }}/openbnet-webpane"
    fi
    if [ -f target/x86_64-pc-windows-gnu/release/openbnet-gamelogin.exe ]; then
        $as_root install -Dm644 target/x86_64-pc-windows-gnu/release/openbnet-gamelogin.exe "{{ destdir }}{{ libexecdir }}/openbnet-gamelogin.exe"
    elif [ -f target/release/openbnet-gamelogin.exe ]; then
        $as_root install -Dm644 target/release/openbnet-gamelogin.exe "{{ destdir }}{{ libexecdir }}/openbnet-gamelogin.exe"
    fi
    $as_root install -Dm644 crates/openbnet/assets/openbattlenet.desktop "{{ destdir }}{{ prefix }}/share/applications/openbattlenet.desktop"
    $as_root install -Dm644 crates/openbnet/assets/openbattlenet.svg "{{ destdir }}{{ prefix }}/share/icons/hicolor/scalable/apps/openbattlenet.svg"

# Remove what `just install` put in place
uninstall:
    #!/bin/sh
    set -eu
    root="{{ destdir }}{{ prefix }}"
    probe=$root
    while [ ! -e "$probe" ] && [ "$probe" != "/" ]; do
        probe=$(dirname "$probe")
    done
    as_root=""
    if [ "$(id -u)" -ne 0 ] && [ ! -w "$probe" ]; then
        as_root="sudo"
    fi
    $as_root rm -f "{{ destdir }}{{ prefix }}/bin/openbattlenet" \
        "{{ destdir }}{{ prefix }}/share/applications/openbattlenet.desktop" \
        "{{ destdir }}{{ prefix }}/share/icons/hicolor/scalable/apps/openbattlenet.svg"
    $as_root rm -rf "{{ destdir }}{{ libexecdir }}"

# ---- packages: CI's deb and rpm jobs run these -----------------------------

# Arch/CachyOS package in packaging/arch/ (builds committed HEAD)
arch:
    cd packaging/arch && makepkg -sf

# Build and install the Arch/CachyOS package (builds committed HEAD)
arch-install:
    cd packaging/arch && makepkg -si

# Debian/Ubuntu package in target/debian/ (needs cargo-deb, WebKitGTK 6.0 and mingw-w64)
deb: build build-webview build-gamelogin
    cp target/x86_64-pc-windows-gnu/release/openbnet-gamelogin.exe target/release/
    cargo deb --locked --no-build --no-strip -p openbnet

# lintian on the .deb
deb-lint:
    lintian --suppress-tags initial-upload-closes-no-bugs target/debian/*.deb

# Install the .deb, check the installed files and linking, remove and purge it (root)
deb-smoke:
    {{ sudo }} apt-get install -y ./target/debian/*.deb
    test -x /usr/bin/openbattlenet
    test -x /usr/libexec/openbnet/openbnet-voice
    test -x /usr/libexec/openbnet/openbnet-webview
    test -f /usr/libexec/openbnet/openbnet-gamelogin.exe
    ! ldd /usr/bin/openbattlenet /usr/libexec/openbnet/openbnet-voice /usr/libexec/openbnet/openbnet-webview | grep -q 'not found'
    desktop-file-validate /usr/share/applications/openbattlenet.desktop
    {{ sudo }} apt-get purge -y openbattlenet

# Binary tarball (without openbnet-webpane, which requires WPE WebKit 2.54+)
tarball: build build-webview build-gamelogin
    #!/bin/sh
    set -eu
    d=openbattlenet-{{ version }}-$(uname -m)-linux
    rm -rf "target/$d"
    mkdir -p "target/$d"
    cp target/release/openbattlenet target/release/openbnet-voice target/release/openbnet-webview \
        target/x86_64-pc-windows-gnu/release/openbnet-gamelogin.exe \
        crates/openbnet/assets/openbattlenet.desktop crates/openbnet/assets/openbattlenet.svg \
        README.md COPYING NOTICE "target/$d/"
    tar -C target -czf "target/$d.tar.gz" "$d"
    echo "target/$d.tar.gz"

# Fedora .src.rpm and .rpm in target/rpm/, built offline from committed files
rpm:
    packaging/rpm/build.sh

# Only the .src.rpm, for COPR or mock
srpm:
    packaging/rpm/build.sh --srpm

# rpmlint on the packages
rpm-lint:
    rpmlint -r packaging/rpm/openbattlenet.rpmlintrc target/rpm/RPMS/*/*.rpm target/rpm/SRPMS/*.rpm

# Install the .rpm, check the installed files and linking, remove it (root)
rpm-smoke:
    {{ sudo }} dnf -y install target/rpm/RPMS/*/openbattlenet-[0-9]*.rpm
    test -x /usr/bin/openbattlenet
    test -x /usr/libexec/openbnet/openbnet-voice
    test -x /usr/libexec/openbnet/openbnet-webview
    test -f /usr/libexec/openbnet/openbnet-gamelogin.exe
    ! ldd /usr/bin/openbattlenet /usr/libexec/openbnet/openbnet-voice /usr/libexec/openbnet/openbnet-webview | grep -q 'not found'
    desktop-file-validate /usr/share/applications/openbattlenet.desktop
    {{ sudo }} dnf -y remove openbattlenet

# ---- releases --------------------------------------------------------------

# Set a new version everywhere it's recorded, e.g. just bump 0.2.0 "What changed"
bump new *note:
    packaging/bump-version.sh {{ new }} {{ quote(note) }}

# Fail unless TAG is v<the version in Cargo.toml> (CI's release job)
check-tag tag:
    @test "{{ tag }}" = "v{{ version }}" || { echo "tag {{ tag }}, but Cargo.toml says {{ version }}: run 'just bump'"; exit 1; }

# Remove build output
clean:
    cargo clean
