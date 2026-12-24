{
  description = "OxideTerm packages for Nix";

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
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };
      rustToolchainFor =
        pkgs:
        (pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml).override {
          extensions = [
            "rust-src"
            "rust-analyzer"
            "rustfmt"
          ];
        };
    in
    {
      legacyPackages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        {
          oxideterm = pkgs.callPackage ./nix/package.nix {
            rustPlatform = pkgs.makeRustPlatform {
              cargo = rustToolchainFor pkgs;
              rustc = rustToolchainFor pkgs;
            };
          };
        }
      );

      packages = forAllSystems (
        system:
        let
          package = self.legacyPackages.${system}.oxideterm;
        in
        {
          default = package;
          oxideterm = package;
        }
      );

      apps = forAllSystems (
        system:
        let
          package = self.packages.${system}.oxideterm;
        in
        {
          default = {
            type = "app";
            program = "${package}/bin/oxideterm-native";
          };
          cli = {
            type = "app";
            program = "${package}/bin/oxideterm";
          };
        }
      );

      devShells = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          runtimeLibs = with pkgs; [
            alsa-lib
            dbus
            fontconfig
            freetype
            gst_all_1.gst-plugins-base
            gst_all_1.gst-plugins-good
            gst_all_1.gst-libav
            gst_all_1.gstreamer
            krb5
            libdrm
            libGL
            libunwind
            libx11
            libxcb
            libxcursor
            libxfixes
            libxinerama
            libxkbcommon
            libxrandr
            mesa
            openh264
            openssl
            udev
            vulkan-loader
            wayland
          ];
        in
        {
          default = pkgs.mkShell {
            name = "oxideterm-dev-shell";
            packages =
              with pkgs;
              [
                clang
                cmake
                git
                just
                makeWrapper
                nasm
                perl
                pkg-config
                libclang
                (rustToolchainFor pkgs)
              ]
              ++ runtimeLibs;
            LIBCLANG_PATH = "${pkgs.libclang.lib}/lib";
            # Expose Nix-provided runtime libraries so the cargo-built binary can
            # dlopen Vulkan/EGL/GPU drivers when running via `cargo run`.
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;
          };
        }
      );

      overlays.default = final: _prev: {
        oxideterm = final.callPackage ./nix/package.nix { };
      };

      nixosModules.oxideterm =
        { lib, pkgs, ... }:
        let
          system = pkgs.stdenv.hostPlatform.system;
          package =
            self.packages.${system}.oxideterm
              or (throw "OxideTerm NixOS module does not support system '${system}'");
        in
        {
          imports = [ ./nix/module.nix ];
          programs.oxideterm.package = lib.mkDefault package;
        };
      nixosModules.default = self.nixosModules.oxideterm;

      checks = forAllSystems (system: {
        oxideterm = self.packages.${system}.oxideterm;
      });
    };
}
