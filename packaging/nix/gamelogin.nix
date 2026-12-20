# openbnet-gamelogin.exe: a small Windows program that runs inside a game's
# Wine prefix. Built with a Rust toolchain that has the x86_64-pc-windows-gnu
# standard library (from rust-overlay) and the MinGW-w64 cross compiler as
# its linker.
{
  lib,
  makeRustPlatform,
  rustToolchain,
  pkgsCross,
}:

let
  mingw = pkgsCross.mingw-msvcrt-x86_64;
  target = "x86_64-pc-windows-gnu";
  rustPlatform = makeRustPlatform {
    cargo = rustToolchain;
    rustc = rustToolchain;
  };
  cargoToml = lib.importTOML ../../Cargo.toml;
in
rustPlatform.buildRustPackage {
  pname = "openbnet-gamelogin";
  inherit (cargoToml.workspace.package) version;

  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../Cargo.toml
      ../../Cargo.lock
      ../../crates
      ../../docs
      ../../vendor
    ];
  };

  cargoLock.lockFile = ../../Cargo.lock;

  nativeBuildInputs = [ mingw.stdenv.cc ];

  env = {
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "${mingw.stdenv.cc}/bin/${mingw.stdenv.cc.targetPrefix}cc";
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-L native=${mingw.windows.pthreads}/lib";
  };

  buildPhase = ''
    runHook preBuild
    cargo build --frozen --release --package openbnet-gamelogin --target ${target}
    runHook postBuild
  '';

  doCheck = false;

  installPhase = ''
    runHook preInstall
    install -Dm644 target/${target}/release/openbnet-gamelogin.exe -t $out/bin
    runHook postInstall
  '';

  dontFixup = true;

  meta = {
    description = "Windows helper that hands a Battle.net login to a game and starts it";
    license = lib.licenses.gpl3Plus;
    platforms = lib.platforms.linux;
  };
}
