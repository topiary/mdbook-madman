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
        {
          craneLib,
          commonArgs,
          cargoArtifacts,
          ...
        }:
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

          nextest = craneLib.cargoNextest (commonArgs // { inherit cargoArtifacts; });

          # Render the fixture book with the real mdBook, then lint every page.
          # The fixture is referenced directly, rather than added to the
          # Cargo source, so changing it doesn't rebuild the crate.
          integration =
            pkgs.runCommand "mdbook-madman-integration"
              {
                nativeBuildInputs = [
                  self.packages.${pkgs.stdenv.hostPlatform.system}.default
                  pkgs.mdbook
                  pkgs.mandoc
                  pkgs.groff
                ];
              }
              ''
                set -o pipefail

                cp -r ${./tests/fixtures/book} book
                chmod -R u+w book
                cd book

                mdbook build 2>&1 | tee build.log

                # The fixture should only use supported features
                if grep WARN build.log; then
                  echo "Rendering the fixture produced warnings" >&2
                  exit 1
                fi

                for page in fixture.1 fixture.toml.5 fixture-book.7; do
                  test -f "man/$page" || { echo "Missing page: $page" >&2; exit 1; }
                done

                for page in man/*; do
                  echo "Linting $page"

                  # Style notes, such as overlong source lines, are tolerated
                  mandoc -Tlint -Wwarning "$page"

                  # Except for "break" warnings, about lines that can't be
                  # justified, which long URLs make unavoidable
                  groff -t -man -ww -Wbreak -Tutf8 -z "$page" 2> groff.log
                  if [ -s groff.log ]; then
                    cat groff.log >&2
                    exit 1
                  fi
                done

                touch "$out"
              '';
        }
      );

      devShells = forAllSystems (
        { pkgs, craneLib, ... }:
        {
          default = craneLib.devShell {
            checks = self.checks.${pkgs.stdenv.hostPlatform.system};

            packages = with pkgs; [
              cargo-insta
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
