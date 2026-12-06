{
  nixpkgs,
  pkgs,
}:
let
  hiddenDeclarations = optionDescription: optionDescription // { declarations = [ ]; };

  nixosEvaluation = nixpkgs.lib.nixosSystem {
    inherit (pkgs.stdenv.hostPlatform) system;
    modules = [
      ./nixos-module.nix
      {
        boot.loader.grub.enable = false;
        fileSystems."/" = {
          device = "nodev";
          fsType = "tmpfs";
        };
        system.stateVersion = "25.11";
      }
    ];
  };

  homeManagerEvaluation = pkgs.lib.evalModules {
    specialArgs = { inherit pkgs; };
    modules = [
      ./home-manager-module.nix
      ./home-manager-option-stubs.nix
    ];
  };

  optionsJson =
    evaluatedOptions:
    (pkgs.nixosOptionsDoc {
      options.services.lazaret = evaluatedOptions.services.lazaret;
      transformOptions = hiddenDeclarations;
    }).optionsJSON;
in
pkgs.linkFarm "lazaret-option-docs" [
  {
    name = "nixos-options.json";
    path = "${optionsJson nixosEvaluation.options}/share/doc/nixos/options.json";
  }
  {
    name = "home-manager-options.json";
    path = "${optionsJson homeManagerEvaluation.options}/share/doc/nixos/options.json";
  }
]
