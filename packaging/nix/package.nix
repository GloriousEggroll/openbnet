{
  lib,
  rustPlatform,
  pkg-config,
  wrapGAppsHook4,
  makeWrapper,
  patchelf,
  stdenv,
  glib,
  glib-networking,
  gtk4,
  webkitgtk_6_0,
  libsoup_3,
  libxkbcommon,
  wayland,
  dbus,
  libGL,
  vulkan-loader,
  libx11,
  libxcursor,
  libxi,
  libxrandr,
  libpulseaudio,
  gst_all_1,
  aws-lc,
  python3,
  umu-launcher,
  # The shop's pages inside the launcher. Needs WPE WebKit with its platform
  # API, which nixpkgs does not have; see ./wpewebkit.nix.
  withWebpane ? false,
  wpewebkit ? null,
  # openbnet-gamelogin.exe, built by ./gamelogin.nix. Without it games still
  # start, and show their own login screen.
  gamelogin ? null,
  # Built into the launcher so GIFs work without the user setting a key.
  giphyKey ? null,
}:

assert withWebpane -> wpewebkit != null;

let
  cargoToml = lib.importTOML ../../Cargo.toml;

  # Loaded at runtime by winit, wgpu and the voice settings.
  launcherLibs = [
    wayland
    libxkbcommon
    libGL
    vulkan-loader
    libx11
    libxcursor
    libxi
    libxrandr
    libpulseaudio
  ];

  # Needed by the Vivox library that openbnet-voice downloads and loads.
  voiceLibs = [
    stdenv.cc.cc.lib
    libpulseaudio
  ];
in
rustPlatform.buildRustPackage {
  pname = "openbnet";
  inherit (cargoToml.workspace.package) version;

  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../COPYING
      ../../NOTICE
      ../../README.md
      ../../Cargo.toml
      ../../Cargo.lock
      ../../crates
      ../../docs
      ../../vendor
    ];
  };

  cargoLock.lockFile = ../../Cargo.lock;

  nativeBuildInputs = [
    pkg-config
    wrapGAppsHook4
    makeWrapper
    patchelf
  ];

  buildInputs = [
    aws-lc
    glib
    glib-networking
    gtk4
    webkitgtk_6_0
    libsoup_3
    libxkbcommon
    wayland
    dbus
    # For WebKit's audio and video; the wrappers name where they are.
    gst_all_1.gst-plugins-base
    gst_all_1.gst-plugins-good
  ]
  ++ lib.optionals withWebpane [ wpewebkit ];

  # The tests of the desktop's shortcuts start a bus of their own, and one of
  # the runner's holds a lock from a Python process.
  nativeCheckInputs = [
    dbus
    python3
  ];

  cargoBuildFlags = [
    "--workspace"
    "--exclude"
    "openbnet-gamelogin"
  ]
  ++ lib.optionals (!withWebpane) [
    "--exclude"
    "openbnet-webpane"
  ];

  cargoTestFlags = [
    "--workspace"
    "--exclude"
    "openbnet-gamelogin"
    "--exclude"
    "openbnet-webpane"
    "--exclude"
    "openbnet-webview"
  ];

  env = {
    # The bundled umu-run zipapp does not run on NixOS.
    OPENBNET_UMU_RUN = lib.getExe umu-launcher;
    # The store path changes with every update, so the desktop entries that
    # openbnet writes name the program on PATH instead.
    OPENBNET_PROGRAM = "openbattlenet";
  }
  // lib.optionalAttrs (giphyKey != null) { OPENBNET_GIPHY_KEY = giphyKey; };

  # Only the WebKit helpers are wrapped: games the launcher starts must not
  # inherit a wrapper's environment.
  dontWrapGApps = true;

  postInstall = ''
    mkdir -p $out/libexec/openbnet
    for helper in openbnet-webview openbnet-voice ${lib.optionalString withWebpane "openbnet-webpane"}; do
      mv $out/bin/$helper $out/libexec/openbnet/
    done
    ${lib.optionalString (gamelogin != null) ''
      install -Dm644 ${gamelogin}/bin/openbnet-gamelogin.exe -t $out/libexec/openbnet
    ''}

    install -Dm644 crates/openbnet/assets/openbattlenet.desktop -t $out/share/applications
    install -Dm644 crates/openbnet/assets/openbattlenet.svg -t $out/share/icons/hicolor/scalable/apps
    install -Dm644 COPYING -t $out/share/licenses/openbattlenet
    install -Dm644 NOTICE README.md -t $out/share/doc/openbattlenet
  '';

  postFixup = ''
    patchelf --add-rpath ${lib.makeLibraryPath launcherLibs} $out/bin/openbattlenet

    wrapProgram $out/libexec/openbnet/openbnet-voice \
      --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath voiceLibs}

    wrapGApp $out/libexec/openbnet/openbnet-webview
    ${lib.optionalString withWebpane "wrapGApp $out/libexec/openbnet/openbnet-webpane"}
  '';

  meta = {
    description = "Open-source game launcher for Battle.net titles on Linux";
    license = lib.licenses.gpl3Plus;
    mainProgram = "openbattlenet";
    platforms = lib.platforms.linux;
  };
}
