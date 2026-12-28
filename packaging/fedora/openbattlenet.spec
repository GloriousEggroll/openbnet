# SPDX-License-Identifier: GPL-3.0-or-later
#
# Built by .github/workflows/release.yml:
#   rpmbuild -bb --define "pkg_version 0.1.1" --define "source_version 0.1.1" \
#       --define "wpewebkit wpewebkit-fedora44" packaging/fedora/openbattlenet.spec
# with the source tarball, openbnet-gamelogin.exe and <wpewebkit>.tar.gz in
# %%{_sourcedir}. Without the defines, as in a rebuild of the source package
# (mock, Copr), wpewebkit is wpewebkit-fedora<release> of the system it is
# built for. pkg_version is source_version, the tag's, with a "-" made
# "~": a release candidate sorts before its release.
#
# The shop's pages need WPE WebKit 2.54, which Fedora does not ship: the
# package brings the one of packaging/wpewebkit, built for the release, in
# /usr/lib/openbattlenet/wpewebkit, for openbnet-webpane alone.

# Cargo strips the programs (profile.release.strip).
%global debug_package %{nil}
%global wpe_prefix /usr/lib/openbattlenet/wpewebkit
%{!?wpewebkit:%global wpewebkit wpewebkit-fedora%{?fedora}}
# Its WPE WebKit is for openbnet-webpane: not offered to other packages.
%global __provides_exclude_from ^%{wpe_prefix}/.*$
%global __requires_exclude ^libWPEWebKit-2\\.0\\.so.*$

Name:           openbattlenet
Version:        %{?pkg_version}%{!?pkg_version:0.1.1}
%{!?source_version:%global source_version %{version}}
Release:        1%{?dist}
Summary:        Unofficial launcher for Battle.net games
License:        GPL-3.0-or-later
URL:            https://github.com/GloriousEggroll/openbnet
Source0:        %{name}-%{source_version}.tar.gz
Source1:        openbnet-gamelogin.exe
Source2:        %{wpewebkit}.tar.gz
ExclusiveArch:  x86_64

BuildRequires:  cargo >= 1.95
BuildRequires:  rust >= 1.95
BuildRequires:  gcc
BuildRequires:  gcc-c++
BuildRequires:  cmake
BuildRequires:  pkgconfig(gtk4)
BuildRequires:  pkgconfig(webkitgtk-6.0)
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
# Its WPE WebKit runs web pages in the bubblewrap sandbox, and plays videos
# with GStreamer.
Requires:       bubblewrap
Requires:       xdg-dbus-proxy
Recommends:     gstreamer1-plugins-base
Recommends:     gstreamer1-plugins-good
# The shop's pages were a package of their own.
Obsoletes:      %{name}-webpane < %{version}-%{release}

%description
OpenBattlenet is an unofficial, open-source launcher for Battle.net games on
Linux. It installs and updates games and runs them through umu and Proton.

%prep
%autosetup -n %{name}-%{source_version}
mkdir wpewebkit
tar xzf %{SOURCE2} -C wpewebkit

%build
cargo build --release --locked \
    -p openbnet -p openbnet-webview -p openbnet-voice
sh packaging/wpewebkit/build-webpane.sh wpewebkit %{wpe_prefix}

%install
sh packaging/install.sh %{buildroot} %{_prefix} target/release %{SOURCE1} wpewebkit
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
%{_libexecdir}/openbnet/openbnet-webpane
%dir /usr/lib/openbattlenet
%{wpe_prefix}
%{_datadir}/applications/%{name}.desktop
%{_datadir}/icons/hicolor/scalable/apps/%{name}.svg
