{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    crane.url = "github:ipetkov/crane";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    advisory-db = {
      url = "github:rustsec/advisory-db";
      flake = false;
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      crane,
      rust-overlay,
      advisory-db,
    }:
    let
      inherit (nixpkgs) lib;

      outputsBySystem = lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (
        system:
        import ./nix/system-outputs.nix {
          inherit
            self
            nixpkgs
            crane
            rust-overlay
            advisory-db
            system
            ;
        }
      );

      flakePackageDefault =
        modulePath:
        { lib, pkgs, ... }:
        {
          imports = [ modulePath ];
          services.lazaret.package = lib.mkDefault self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        };

      outputPerSystem =
        outputName: lib.mapAttrs (_system: systemOutputs: systemOutputs.${outputName}) outputsBySystem;
    in
    {
      homeManagerModules.default = flakePackageDefault ./nix/home-manager-module.nix;
      nixosModules.default = {
        imports = [ (flakePackageDefault ./nix/nixos-module.nix) ];
        disabledModules = [ "services/security/lazaret.nix" ];
      };
      overlays.default = final: prev: { lazaret = final.callPackage ./nix/local-source-package.nix { }; };

      packages = outputPerSystem "packages";
      checks = outputPerSystem "checks";
      apps = outputPerSystem "apps";
      formatter = outputPerSystem "formatter";
      devShells = outputPerSystem "devShells";
    };
}
