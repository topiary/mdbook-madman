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

      # The manpage book's chapter is a symlink to the README, so both are
      # needed, in their places relative to one another
      manpageSrc = nixpkgs.lib.fileset.toSource {
        root = ./.;
        fileset = nixpkgs.lib.fileset.unions [
          ./README.md
          ./docs/manpage
        ];
      };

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
          pkgs,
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

              # Render the package's own manpage, from the README, with the
              # renderer just built
              nativeBuildInputs = [ pkgs.mdbook ];
              postInstall = ''
                set -o pipefail

                cp -r ${manpageSrc} manpage
                chmod -R u+w manpage
                pushd manpage/docs/manpage

                export MDBOOK_OUTPUT__MADMAN__SOURCE="mdbook-madman ${
                  (craneLib.crateNameFromCargoToml { cargoToml = ./Cargo.toml; }).version
                }"
                export SOURCE_DATE_EPOCH=${toString self.lastModified}
                PATH="$out/bin:$PATH" mdbook build 2>&1 | tee build.log

                if grep WARN build.log; then
                  echo "Rendering the manpage produced warnings" >&2
                  exit 1
                fi

                install -Dm644 man/mdbook-madman.1 "$out/share/man/man1/mdbook-madman.1"
                popd
              '';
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

                # The package's own manpage is linted too; Nix compresses it
                zcat ${
                  self.packages.${pkgs.stdenv.hostPlatform.system}.default
                }/share/man/man1/mdbook-madman.1.gz > man/mdbook-madman.1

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
