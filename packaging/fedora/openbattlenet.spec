# SPDX-License-Identifier: GPL-3.0-or-later
#
# Built by .github/workflows/release.yml:
#   rpmbuild -bb --define "pkg_version 0.1.0" --define "source_version 0.1.0" \
#       packaging/fedora/openbattlenet.spec
# with the source tarball and openbnet-gamelogin.exe in %%{_sourcedir}.
# pkg_version is source_version, the tag's, with a "-" made "~": a release
# candidate sorts before its release.
#
# The shop's pages need WPE WebKit 2.54, which Fedora does not ship; Terra
# does. They are in openbattlenet-webpane, which only that needs: without it
# openbattlenet opens the shop in the web browser.

# Cargo strips the programs (profile.release.strip).
%global debug_package %{nil}

Name:           openbattlenet
Version:        %{?pkg_version}%{!?pkg_version:0.1.0}
%{!?source_version:%global source_version %{version}}
Release:        1%{?dist}
Summary:        Unofficial launcher for Battle.net games
License:        GPL-3.0-or-later
URL:            https://github.com/GloriousEggroll/openbnet
Source0:        %{name}-%{source_version}.tar.gz
Source1:        openbnet-gamelogin.exe
ExclusiveArch:  x86_64

BuildRequires:  cargo >= 1.95
BuildRequires:  rust >= 1.95
BuildRequires:  gcc
BuildRequires:  gcc-c++
BuildRequires:  cmake
BuildRequires:  pkgconfig(gtk4)
BuildRequires:  pkgconfig(webkitgtk-6.0)
BuildRequires:  pkgconfig(wpe-webkit-2.0) >= 2.54
BuildRequires:  pkgconfig(wpe-platform-2.0) >= 2.54
BuildRequires:  pkgconfig(libsoup-3.0)
BuildRequires:  pkgconfig(xkbcommon)
BuildRequires:  desktop-file-utils

# The bundled umu-run is a Python program.
Requires:       python3
# Loaded while it runs, so not found by rpm: windows, drawing, sound.
Requires:       libEGL.so.1()(64bit)
Requires:       libwayland-client.so.0()(64bit)
Requires:       libwayland-egl.so.1()(64bit)
Requires:       libxkbcommon.so.0()(64bit)
Requires:       libxkbcommon-x11.so.0()(64bit)
Requires:       libX11.so.6()(64bit)
Requires:       libX11-xcb.so.1()(64bit)
Requires:       libxcb.so.1()(64bit)
Requires:       libXcursor.so.1()(64bit)
Requires:       libXi.so.6()(64bit)
Requires:       libdbus-1.so.3()(64bit)
Requires:       libpulse.so.0()(64bit)
Requires:       libpulse-simple.so.0()(64bit)
Recommends:     libvulkan.so.1()(64bit)
Recommends:     %{name}-webpane%{?_isa} = %{version}-%{release}

%description
OpenBattlenet is an unofficial, open-source launcher for Battle.net games on
Linux. It installs and updates games and runs them through umu and Proton.

%package webpane
Summary:        The shop's pages inside OpenBattlenet
Requires:       %{name}%{?_isa} = %{version}-%{release}

%description webpane
Renders the publisher's shop and game pages inside OpenBattlenet with WPE
WebKit. Without it, OpenBattlenet opens them in the web browser.

%prep
%autosetup -n %{name}-%{source_version}

%build
cargo build --release --locked \
    -p openbnet -p openbnet-webview -p openbnet-webpane -p openbnet-voice

%install
sh packaging/install.sh %{buildroot} %{_prefix} target/release %{SOURCE1}
# %%license and %%doc install these.
rm -r %{buildroot}%{_datadir}/licenses %{buildroot}%{_datadir}/doc

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/%{name}.desktop

%files
%license COPYING
%doc README.md NOTICE
%{_bindir}/%{name}
%dir %{_libexecdir}/openbnet
%{_libexecdir}/openbnet/openbnet-webview
%{_libexecdir}/openbnet/openbnet-voice
%{_libexecdir}/openbnet/openbnet-gamelogin.exe
%{_datadir}/applications/%{name}.desktop
%{_datadir}/icons/hicolor/scalable/apps/%{name}.svg

%files webpane
%{_libexecdir}/openbnet/openbnet-webpane
