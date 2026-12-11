{
  description = "mdBook renderer for manpages";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    crane.url = "github:ipetkov/crane";
  };

  outputs =
    {
      self,
      nixpkgs,
      crane,
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];

      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          let
            pkgs = nixpkgs.legacyPackages.${system};
            craneLib = crane.mkLib pkgs;

            commonArgs = {
              src = craneLib.cleanCargoSource ./.;
              strictDeps = true;
            };

            # Built separately so that only changes to Cargo.{toml,lock} force
            # the dependency tree to be rebuilt
            cargoArtifacts = craneLib.buildDepsOnly commonArgs;
          in
          f {
            inherit
              pkgs
              craneLib
              commonArgs
              cargoArtifacts
              ;
          }
        );
    in
    {
      packages = forAllSystems (
        { craneLib, commonArgs, cargoArtifacts, ... }:
        rec {
          mdbook-madman = craneLib.buildPackage (
            commonArgs
            // {
              inherit cargoArtifacts;
              # Tests are run by the nextest check instead
              doCheck = false;
            }
          );
          default = mdbook-madman;
        }
      );

      checks = forAllSystems (
        {
          pkgs,
          craneLib,
          commonArgs,
          cargoArtifacts,
          ...
        }:
        {
          build = self.packages.${pkgs.stdenv.hostPlatform.system}.default;

          clippy = craneLib.cargoClippy (
            commonArgs
            // {
              inherit cargoArtifacts;
              cargoClippyExtraArgs = "--all-targets -- --deny warnings";
            }
          );

          fmt = craneLib.cargoFmt { inherit (commonArgs) src; };

          nextest = craneLib.cargoNextest (
            commonArgs
            // {
              inherit cargoArtifacts;
              # Until there are tests, an empty suite shouldn't fail the check
              cargoNextestExtraArgs = "--no-tests=warn";
            }
          );
        }
      );

      devShells = forAllSystems (
        { pkgs, craneLib, ... }:
        {
          default = craneLib.devShell {
            checks = self.checks.${pkgs.stdenv.hostPlatform.system};

            packages = with pkgs; [
              cargo-nextest
              rust-analyzer

              # For exercising the renderer against real books and inspecting
              # the roff it produces
              mdbook
              mandoc
              groff
            ];
          };
        }
      );

      formatter = forAllSystems ({ pkgs, ... }: pkgs.nixfmt-rfc-style);
    };
}
