{
  self,
  nixpkgs,
  pkgs,
}:
let
  backgroundServiceSystem = nixpkgs.lib.nixosSystem {
    inherit (pkgs.stdenv.hostPlatform) system;
    modules = [
      self.nixosModules.default
      {
        services.lazaret.enable = true;
        boot.loader.grub.enable = false;
        fileSystems."/" = {
          device = "nodev";
          fsType = "tmpfs";
        };
        system.stateVersion = "25.11";
      }
    ];
  };

  daemonOptOutSystem = nixpkgs.lib.nixosSystem {
    inherit (pkgs.stdenv.hostPlatform) system;
    modules = [
      self.nixosModules.default
      {
        services.lazaret.enable = true;
        services.clamav.daemon.enable = false;
        services.clamav.updater.enable = false;
        boot.loader.grub.enable = false;
        fileSystems."/" = {
          device = "nodev";
          fsType = "tmpfs";
        };
        system.stateVersion = "25.11";
      }
    ];
  };

  liveTuningEvaluation =
    allowedSettings:
    nixpkgs.lib.nixosSystem {
      inherit (pkgs.stdenv.hostPlatform) system;
      modules = [
        self.nixosModules.default
        {
          services.clamav.daemon.enable = true;
          services.lazaret.liveTuning = {
            enable = true;
            inherit allowedSettings;
          };
          boot.loader.grub.enable = false;
          fileSystems."/" = {
            device = "nodev";
            fsType = "tmpfs";
          };
          system.stateVersion = "25.11";
        }
      ];
    };

  failedAssertions =
    allowedSettings:
    builtins.filter (moduleAssertion: !moduleAssertion.assertion)
      (liveTuningEvaluation allowedSettings).config.assertions;

  shippedTunableSettingNames =
    (liveTuningEvaluation [ ])
    .options.services.lazaret.liveTuning.allowedSettings.type.nestedTypes.elemType.functor.payload.values;

  refusedByOptionType =
    allowedSettings:
    !(builtins.tryEval (
      builtins.deepSeq (liveTuningEvaluation allowedSettings).config.services.lazaret.liveTuning.allowedSettings true
    )).success;

  defaultLiveTuningSystem = nixpkgs.lib.nixosSystem {
    inherit (pkgs.stdenv.hostPlatform) system;
    modules = [
      self.nixosModules.default
      {
        services.lazaret.enable = true;
        services.clamav.daemon.enable = true;
        services.clamav.clamonacc.enable = true;
        boot.loader.grub.enable = false;
        fileSystems."/" = {
          device = "nodev";
          fsType = "tmpfs";
        };
        system.stateVersion = "25.11";
      }
    ];
  };

  defaultLiveTuning = defaultLiveTuningSystem.config.services.lazaret.liveTuning;
  defaultSystemdServices = defaultLiveTuningSystem.config.systemd.services;

  keyFileEvaluation =
    keyFilePath:
    nixpkgs.lib.nixosSystem {
      inherit (pkgs.stdenv.hostPlatform) system;
      modules = [
        self.nixosModules.default
        {
          services.lazaret.apiKeyFiles.abuseCh = keyFilePath;
          boot.loader.grub.enable = false;
          fileSystems."/" = {
            device = "nodev";
            fsType = "tmpfs";
          };
          system.stateVersion = "25.11";
        }
      ];
    };

  fangfrischKeyEvaluation =
    lazaretKeyModule:
    nixpkgs.lib.nixosSystem {
      inherit (pkgs.stdenv.hostPlatform) system;
      modules = [
        self.nixosModules.default
        lazaretKeyModule
        (
          { lib, ... }:
          {
            options.age.secrets = lib.mkOption {
              type = lib.types.attrsOf lib.types.attrs;
              default = { };
            };
            config = {
              services.clamav.fangfrisch.urlhaus.authKeyFile = "/run/agenix/urlhaus-auth-key";
              boot.loader.grub.enable = false;
              fileSystems."/" = {
                device = "nodev";
                fsType = "tmpfs";
              };
              system.stateVersion = "25.11";
            };
          }
        )
      ];
    };

  dconfKeyFileSettings =
    lazaretKeyModule:
    nixpkgs.lib.concatMap (dconfDatabase: [
      (dconfDatabase.settings."page/codeberg/wvhulle/Lazaret" or { })
    ]) (fangfrischKeyEvaluation lazaretKeyModule).config.programs.dconf.profiles.user.databases;

  urlhausSecretWarnings =
    secretSettings:
    builtins.filter (moduleWarning: nixpkgs.lib.hasInfix "age.secrets.urlhaus-auth-key" moduleWarning)
      (fangfrischKeyEvaluation {
        age.secrets.urlhaus-auth-key = {
          path = "/run/agenix/urlhaus-auth-key";
        }
        // secretSettings;
      }).config.warnings;

  failedKeyFileAssertions =
    keyFilePath:
    builtins.filter (moduleAssertion: !moduleAssertion.assertion)
      (keyFileEvaluation keyFilePath).config.assertions;

  homeManagerOptionStubs =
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
    };

  homeManagerEvaluation = pkgs.lib.evalModules {
    specialArgs = { inherit pkgs; };
    modules = [
      self.homeManagerModules.default
      homeManagerOptionStubs
      {
        services.lazaret = {
          enable = true;
          settings.close-action = "minimize";
          apiKeyFiles.abuseCh = "/run/agenix/abuse-ch-key";
        };
      }
    ];
  };
in
assert !(homeManagerEvaluation.config.dconf.settings ? "page/codeberg/wvhulle/Lazaret");
assert failedAssertions [ "OnAccessMaxFileSize" ] == [ ];
assert
  nixpkgs.lib.filter (settingName: settingName != "") (
    nixpkgs.lib.splitString "\n" (
      builtins.readFile ../clamd_configuration/setting_lists/tunable-clamd-settings.txt
    )
  ) == shippedTunableSettingNames;
assert refusedByOptionType [ "VirusEvent" ];
assert refusedByOptionType [ "User" ];
assert !refusedByOptionType [ "DetectPUA" ];
assert defaultLiveTuning.enable;
assert builtins.elem "DetectPUA" defaultLiveTuning.allowedSettings;
assert backgroundServiceSystem.config.services.clamav.daemon.enable;
assert backgroundServiceSystem.config.services.clamav.updater.enable;
assert backgroundServiceSystem.config.services.lazaret.liveTuning.enable;
assert !daemonOptOutSystem.config.services.clamav.daemon.enable;
assert !daemonOptOutSystem.config.services.clamav.updater.enable;
assert !daemonOptOutSystem.config.services.lazaret.liveTuning.enable;
assert
  defaultSystemdServices.clamav-daemon.serviceConfig.BindReadOnlyPaths == [
    "-/run/lazaret/clamd.conf:/etc/clamav/clamd.conf"
  ];
assert
  defaultSystemdServices.clamav-clamonacc.serviceConfig.BindReadOnlyPaths == [
    "-/run/lazaret/clamd.conf:/etc/clamav/clamd.conf"
  ];
assert
  !(pkgs.lib.hasInfix "--config-file" defaultSystemdServices.clamav-daemon.serviceConfig.ExecStart);
assert builtins.elem "clamav-daemon.service"
  defaultSystemdServices.lazaret-settings-merge.requiredBy;
assert builtins.elem "clamav-clamonacc.service"
  defaultSystemdServices.lazaret-settings-merge.requiredBy;
assert !(defaultSystemdServices ? lazaret-clamav-admin);
assert !(defaultSystemdServices.lazaret-settings-merge.serviceConfig ? ExecStart);
assert builtins.elem defaultLiveTuningSystem.config.services.lazaret.package
  defaultLiveTuningSystem.config.systemd.packages;
assert defaultLiveTuningSystem.config.systemd.timers ? lazaret-reduction-expiry;
assert failedKeyFileAssertions "/run/agenix/abuse-ch-key" == [ ];
assert failedKeyFileAssertions "/nix/store/abc-abuse-ch-key" != [ ];
assert failedKeyFileAssertions "relative/abuse-ch-key" != [ ];
assert
  (keyFileEvaluation "/run/agenix/abuse-ch-key").config.programs.dconf.profiles.user.databases != [ ];
assert dconfKeyFileSettings { } == [ { abuse-ch-key-file = "/run/agenix/urlhaus-auth-key"; } ];
assert
  dconfKeyFileSettings { services.lazaret.apiKeyFiles.abuseCh = "/run/agenix/abuse-ch-key"; } == [
    { abuse-ch-key-file = "/run/agenix/abuse-ch-key"; }
  ];
assert !((keyFileEvaluation null).config.programs.dconf.profiles ? user);
assert urlhausSecretWarnings { } != [ ];
assert
  urlhausSecretWarnings {
    group = "users";
    mode = "0440";
  } == [ ];
assert urlhausSecretWarnings { owner = "wvhulle"; } == [ ];
{
  home-manager-declared-settings =
    pkgs.runCommand "lazaret-home-manager-declared-settings"
      {
        nativeBuildInputs = [ (pkgs.lib.getBin pkgs.glib) ];
        declaredSettingsDatabase = homeManagerEvaluation.config.services.lazaret.declaredSettingsDatabase;
        schemaDirectory = "${
          self.packages.${pkgs.stdenv.hostPlatform.system}.default
        }/share/gsettings-schemas/lazaret-${
          self.packages.${pkgs.stdenv.hostPlatform.system}.default.version
        }/glib-2.0/schemas";
        GIO_EXTRA_MODULES = "${pkgs.dconf.lib}/lib/gio/modules";
        GSETTINGS_BACKEND = "dconf";
      }
      ''
        export HOME=$(pwd) XDG_CONFIG_HOME=$(pwd)/config XDG_RUNTIME_DIR=$(pwd)/runtime
        mkdir -p "$XDG_CONFIG_HOME" "$XDG_RUNTIME_DIR"
        printf 'user-db:user\nfile-db:%s\n' "$declaredSettingsDatabase" > profile
        export DCONF_PROFILE=$(pwd)/profile GSETTINGS_SCHEMA_DIR=$schemaDirectory
        settingValue() { gsettings "$1" page.codeberg.wvhulle.Lazaret "$2"; }
        [ "$(settingValue get close-action)" = "'minimize'" ] || { settingValue get close-action; exit 1; }
        [ "$(settingValue writable close-action)" = "false" ] || { echo "close-action is writable"; exit 1; }
        [ "$(settingValue writable abuse-ch-key-file)" = "false" ] || { echo "abuse-ch-key-file is writable"; exit 1; }
        [ "$(settingValue writable notifications-enabled)" = "true" ] || { echo "an undeclared key is locked"; exit 1; }
        touch $out
      '';
  nixos-background-service = backgroundServiceSystem.config.systemd.user.units."lazaret.service".unit;
  home-manager-background-service = pkgs.writeText "lazaret-home-manager-service.json" (
    builtins.toJSON {
      service = homeManagerEvaluation.config.systemd.user.services.lazaret;
      settings = homeManagerEvaluation.config.dconf.settings;
    }
  );
}
