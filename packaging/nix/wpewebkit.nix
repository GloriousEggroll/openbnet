# WPE WebKit with its platform API (wpe-platform-2.0), for openbnet-webpane.
# nixpkgs has no package for it, so this reuses the WebKitGTK derivation with
# the WPE port. Building it takes hours; it is only used with
# `withWebpane = true`.
#
# The release and what is built of it are those of
# packaging/wpewebkit/build.sh, which the distributions' packages bundle:
# only the pane's own platform, without the platform's backends, the legacy
# libwpe API or the features the pane does not use.
{
  lib,
  fetchurl,
  webkitgtk_6_0,
  at-spi2-core,
  enchant,
  flite,
  hyphen,
  libbacktrace,
  libmanette,
  libsecret,
  gtk4,
}:

let
  # WPEWEBKIT_VERSION and WPEWEBKIT_SHA256, from the file the release
  # workflow builds by.
  release = lib.pipe ../wpewebkit/version.sh [
    builtins.readFile
    (lib.splitString "\n")
    (map (builtins.match "(WPEWEBKIT_[A-Z0-9_]+)=(.*)"))
    (lib.filter (match: match != null))
    (map (match: lib.nameValuePair (lib.elemAt match 0) (lib.elemAt match 1)))
    lib.listToAttrs
  ];

  # What only the features turned off below use. sysprof-capture stays, as
  # glib's pkg-config file requires it.
  unused = [
    at-spi2-core
    enchant
    flite
    hyphen
    libbacktrace
    libmanette
    libsecret
  ];
in

webkitgtk_6_0.overrideAttrs (
  finalAttrs: previousAttrs: {
    pname = "wpewebkit";
    version = release.WPEWEBKIT_VERSION;
    name = "wpewebkit-${finalAttrs.version}";

    src = fetchurl {
      url = "https://wpewebkit.org/releases/wpewebkit-${finalAttrs.version}.tar.xz";
      sha256 = release.WPEWEBKIT_SHA256;
    };

    outputs = [
      "out"
      "dev"
    ];

    # The WPE port's API has nothing of GTK's, so it is not passed on to what
    # builds against it; GTK still brings much of what the build looks for
    # (libjpeg, fontconfig, pcre2 for glib, ...), as it does to WebKitGTK's.
    buildInputs = lib.filter (input: !lib.elem input unused) previousAttrs.buildInputs ++ [
      gtk4
    ];
    propagatedBuildInputs = lib.filter (input: input != gtk4) previousAttrs.propagatedBuildInputs;

    cmakeFlags =
      let
        replaced =
          flag:
          lib.any (prefix: lib.hasPrefix prefix flag) [
            "-DPORT="
            "-DUSE_LIBSECRET="
            "-DENABLE_INTROSPECTION="
            "-DENABLE_JOURNALD_LOG="
          ];
      in
      lib.filter (flag: !replaced flag) previousAttrs.cmakeFlags
      ++ [
        "-DPORT=WPE"
        "-DENABLE_WPE_PLATFORM=ON"
        "-DENABLE_WPE_PLATFORM_DRM=OFF"
        "-DENABLE_WPE_PLATFORM_HEADLESS=OFF"
        "-DENABLE_WPE_PLATFORM_WAYLAND=OFF"
        "-DENABLE_WPE_LEGACY_API=OFF"
        "-DENABLE_WPE_QT_API=OFF"
        "-DENABLE_DOCUMENTATION=OFF"
        "-DENABLE_INTROSPECTION=OFF"
        "-DENABLE_JOURNALD_LOG=OFF"
        "-DENABLE_WEBDRIVER=OFF"
        "-DENABLE_SPELLCHECK=OFF"
        "-DENABLE_SPEECH_SYNTHESIS=OFF"
        "-DENABLE_GAMEPAD=OFF"
        "-DENABLE_MINIBROWSER=OFF"
        "-DENABLE_API_TESTS=OFF"
        "-DUSE_ATK=OFF"
        "-DUSE_FLITE=OFF"
        "-DUSE_LIBBACKTRACE=OFF"
        "-DUSE_LIBHYPHEN=OFF"
        "-DUSE_SYSPROF_CAPTURE=OFF"
      ];

    postFixup = "";

    passthru = { };

    meta = removeAttrs previousAttrs.meta [ "mainProgram" ] // {
      description = "Web content rendering engine, WPE port";
      homepage = "https://wpewebkit.org/";
      pkgConfigModules = [
        "wpe-webkit-2.0"
        "wpe-platform-2.0"
      ];
    };
  }
)
