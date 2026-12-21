# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds offline from two tarballs: the source and the crates it needs
# (`cargo vendor` into cargo-vendor/, so the repo's own vendor/iced_winit
# stays untouched). Each GitHub release carries both; packaging/rpm/build.sh
# makes the same two files from a checkout and runs rpmbuild.
#
# openbnet-webpane is off by default because official Fedora repos do not
# ship WPE WebKit 2.54+. When wpewebkit-devel 2.54+ is packaged separately
# (e.g. via Copr), rebuild with `--with webpane` to produce the separate
# `openbattlenet-webpane` optional subpackage.
%bcond webpane 0
%bcond gamelogin 1

Name:           openbattlenet
Version:        0.1.0
Release:        1%{?dist}
Summary:        Open-source game launcher for Battle.net titles on Linux

# openbnet and the bundled umu-launcher zipapp are GPL-3.0-or-later / GPL-3.0;
# see COPYING and NOTICE for full dependency and asset licensing.
License:        GPL-3.0-or-later AND GPL-3.0-only AND CC-BY-4.0 AND Unicode-3.0
URL:            https://github.com/GloriousEggroll/openbnet
Source0:        %{url}/archive/v%{version}/%{name}-%{version}.tar.gz
Source1:        %{url}/releases/download/v%{version}/%{name}-%{version}-vendor.tar.xz

ExclusiveArch:  x86_64

BuildRequires:  cargo >= 1.95
BuildRequires:  rust >= 1.95
BuildRequires:  cmake
BuildRequires:  gcc
BuildRequires:  gcc-c++
BuildRequires:  /usr/bin/pkg-config
BuildRequires:  dbus-daemon
BuildRequires:  desktop-file-utils
BuildRequires:  python3
BuildRequires:  xorg-x11-server-Xvfb
BuildRequires:  pkgconfig(gtk4)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(webkitgtk-6.0)
%if %{with webpane}
BuildRequires:  libsoup3-devel
BuildRequires:  libxkbcommon-devel
BuildRequires:  wpewebkit-devel >= 2.54
%endif
%if %{with gamelogin}
BuildRequires:  mingw64-gcc
BuildRequires:  mingw64-winpthreads-static
BuildRequires:  rust-std-static-x86_64-pc-windows-gnu
%endif

# Required by the bundled umu-launcher zipapp.
Requires:       python3
Recommends:     libxkbcommon
Recommends:     mesa-vulkan-drivers
Recommends:     pulseaudio-libs
%if %{with webpane}
Suggests:       %{name}-webpane = %{version}-%{release}
%endif

%description
OpenBattlenet (openbnet) is an open-source game launcher for Battle.net
titles on Linux. It talks to the public content-delivery protocols directly
and runs the Windows builds through umu-launcher and Proton, without the
official desktop app.

%if %{with webpane}
%package webpane
Summary:        WPE WebKit embedded web pane helper for OpenBattlenet
Requires:       %{name} = %{version}-%{release}

%description webpane
Optional helper program (openbnet-webpane) that renders Battle.net's shop
and home web pages inside OpenBattlenet using system WPE WebKit 2.54+.
Without this package, OpenBattlenet shows its built-in home page and opens
the shop in your web browser.
%endif

%prep
%autosetup -n openbnet-%{version} -a1
mkdir -p .cargo
cat > .cargo/config.toml <<'CARGO'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "cargo-vendor"
CARGO

%build
# The distribution's Rust flags, where its macros define them (Fedora).
export RUSTFLAGS="%{?build_rustflags}"
# The release profile strips debug info; keep it for the -debuginfo package.
export CARGO_PROFILE_RELEASE_STRIP=none
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
cargo build --release --frozen
cargo build --release --frozen -p openbnet-webview
%if %{with webpane}
cargo build --release --frozen -p openbnet-webpane
%endif
%if %{with gamelogin}
# Clear Linux RUSTFLAGS so Fedora's ELF linker flags are not passed to MinGW.
RUSTFLAGS="" \
CARGO_PROFILE_RELEASE_STRIP=true \
CARGO_PROFILE_RELEASE_DEBUG=none \
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
    cargo build --release --frozen -p openbnet-gamelogin --target x86_64-pc-windows-gnu
%endif

%install
install -Dpm0755 target/release/openbattlenet %{buildroot}%{_bindir}/openbattlenet
install -Dpm0755 target/release/openbnet-voice %{buildroot}%{_libexecdir}/openbnet/openbnet-voice
install -Dpm0755 target/release/openbnet-webview %{buildroot}%{_libexecdir}/openbnet/openbnet-webview
%if %{with webpane}
install -Dpm0755 target/release/openbnet-webpane %{buildroot}%{_libexecdir}/openbnet/openbnet-webpane
%endif
%if %{with gamelogin}
install -Dpm0644 target/x86_64-pc-windows-gnu/release/openbnet-gamelogin.exe %{buildroot}%{_libexecdir}/openbnet/openbnet-gamelogin.exe
%endif
install -Dpm0644 crates/openbnet/assets/openbattlenet.desktop %{buildroot}%{_datadir}/applications/openbattlenet.desktop
install -Dpm0644 crates/openbnet/assets/openbattlenet.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/openbattlenet.svg

%check
export RUSTFLAGS="%{?build_rustflags}"
export CARGO_PROFILE_RELEASE_STRIP=none
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1
# With --with webpane, openbnet-webpane sits in target/release/ where the tests
# would find it and run the pane tests headless; hide it as `just test` does.
OPENBNET_WEBPANE=/nonexistent cargo test --release --frozen --workspace \
    --exclude openbnet-tact \
    --exclude openbnet-webview \
    --exclude openbnet-webpane \
    --exclude openbnet-gamelogin \
    --exclude xkbcommon-sys \
    -- --skip the_registry_is_imported_by_the_editor \
       --skip an_exit_is_noticed_while_a_child_holds_the_output_open
cargo test --release --frozen -p openbnet-tact -- --test-threads=1 --skip a_program_with_an_open_file_is_noticed
xvfb-run -a cargo test --release --frozen -p openbnet-webview
%if %{with webpane}
cargo test --release --frozen -p openbnet-webpane -- --skip cookies_are_there_for_the_first_request
%endif
desktop-file-validate %{buildroot}%{_datadir}/applications/openbattlenet.desktop

%files
%license COPYING NOTICE
%doc README.md
%{_bindir}/openbattlenet
%dir %{_libexecdir}/openbnet
%{_libexecdir}/openbnet/openbnet-voice
%{_libexecdir}/openbnet/openbnet-webview
%if %{with gamelogin}
%{_libexecdir}/openbnet/openbnet-gamelogin.exe
%endif
%{_datadir}/applications/openbattlenet.desktop
%{_datadir}/icons/hicolor/scalable/apps/openbattlenet.svg

%if %{with webpane}
%files webpane
%license COPYING NOTICE
%{_libexecdir}/openbnet/openbnet-webpane
%endif

%changelog
* Sun Dec 20 2026 GloriousEggroll <gloriouseggroll@gmail.com> - 0.1.0-1
- Initial package.
