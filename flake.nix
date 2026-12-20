{
  description = "gripd: monolithic desktop input & telemetry LED daemon for non-gaming handheld Linux workstations";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      cargoToml = builtins.fromTOML (builtins.readFile ./Cargo.toml);
    in
    {
      packages = forAllSystems (pkgs: rec {
        gripd = pkgs.rustPlatform.buildRustPackage {
          pname = cargoToml.package.name;
          version = cargoToml.package.version;
          src = self;
          cargoLock.lockFile = ./Cargo.lock;
          meta = {
            description = cargoToml.package.description;
            mainProgram = "gripd";
            platforms = pkgs.lib.platforms.linux;
          };
        };
        default = gripd;
      });

      checks = forAllSystems (pkgs: {
        default = self.packages.${pkgs.system}.gripd.overrideAttrs (_: {
          doCheck = true;
        });
      });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            rust-analyzer
            rustfmt
            clippy
          ];
          RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
        };
      });

      nixosModules = {
        gripd = import ./nix/module.nix self;
        default = self.nixosModules.gripd;
      };
    };
}
