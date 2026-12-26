{
  lib,
  callPackage,
  rustPlatform,
}:
(callPackage ./package.nix { }).overrideAttrs (
  finalAttrs: previousAttrs: {
    version = (lib.importTOML ../Cargo.toml).package.version;

    src = lib.fileset.toSource {
      root = ../.;
      fileset = lib.fileset.difference ../. (
        lib.fileset.unions [
          (lib.fileset.difference ../docs ../docs/usage.md)
          ../book.toml
          ../nix
          ../vm-tests
          ../flake.nix
          ../flake.lock
          ../README.md
          ../CONTRIBUTING.md
        ]
      );
    };

    cargoDeps = rustPlatform.importCargoLock { lockFile = ../Cargo.lock; };

    meta = previousAttrs.meta // {
      changelog = "https://codeberg.org/wvhulle/lazaret/src/branch/main/CHANGELOG.md";
    };
  }
)
