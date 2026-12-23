{
  description = "Open-source game launcher for Battle.net titles on Linux";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
    }:
    let
      systems = [ "x86_64-linux" ];
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          f (
            import nixpkgs {
              inherit system;
              overlays = [ rust-overlay.overlays.default ];
            }
          )
        );

      # The Rust toolchain with the Windows standard library, for
      # openbnet-gamelogin.exe.
      windowsToolchain =
        pkgs:
        pkgs.rust-bin.stable.latest.minimal.override {
          targets = [ "x86_64-pc-windows-gnu" ];
        };
    in
    {
      packages = forAllSystems (
        pkgs:
        let
          openbnet-gamelogin = pkgs.callPackage ./packaging/nix/gamelogin.nix {
            rustToolchain = windowsToolchain pkgs;
          };
          wpewebkit = pkgs.callPackage ./packaging/nix/wpewebkit.nix { };
          openbnet = pkgs.callPackage ./packaging/nix/package.nix {
            gamelogin = openbnet-gamelogin;
          };
        in
        {
          inherit openbnet openbnet-gamelogin wpewebkit;
          # With the shop's pages inside the launcher. Builds WPE WebKit.
          openbnet-full = openbnet.override {
            withWebpane = true;
            inherit wpewebkit;
          };
          default = openbnet;
        }
      );

      apps = forAllSystems (pkgs: {
        default = {
          type = "app";
          program = nixpkgs.lib.getExe self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        };
      });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.openbnet ];
          packages = [
            ((windowsToolchain pkgs).override {
              extensions = [
                "clippy"
                "rustfmt"
                "rust-src"
                "rust-analyzer"
              ];
            })
            pkgs.pkgsCross.mingw-msvcrt-x86_64.stdenv.cc
          ];
          env = {
            CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "x86_64-w64-mingw32-cc";
            CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-L native=${pkgs.pkgsCross.mingw-msvcrt-x86_64.windows.pthreads}/lib";
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (
              with pkgs;
              [
                wayland
                libxkbcommon
                libGL
                vulkan-loader
                libx11
                libxcursor
                libxi
                libxrandr
                libpulseaudio
              ]
            );
          };
        };
      });

      formatter = forAllSystems (pkgs: pkgs.nixfmt-tree);

      checks = forAllSystems (pkgs: {
        inherit (self.packages.${pkgs.stdenv.hostPlatform.system}) openbnet openbnet-gamelogin;
      });
    };
}
