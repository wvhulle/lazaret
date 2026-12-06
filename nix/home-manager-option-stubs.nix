{ lib, ... }:
{
  options = {
    assertions = lib.mkOption {
      type = lib.types.listOf lib.types.attrs;
      default = [ ];
    };
    home.packages = lib.mkOption {
      type = lib.types.listOf lib.types.package;
      default = [ ];
    };
    dconf.settings = lib.mkOption {
      type = lib.types.attrsOf lib.types.attrs;
      default = { };
    };
    systemd.user.services = lib.mkOption {
      type = lib.types.attrsOf lib.types.attrs;
      default = { };
    };
  };
}
