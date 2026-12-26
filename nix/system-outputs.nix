{
  self,
  nixpkgs,
  crane,
  rust-overlay,
  advisory-db,
  system,
}:
let
  pkgs = import nixpkgs {
    inherit system;
    overlays = [ (import rust-overlay) ];
  };
  inherit (pkgs) lib;

  toolchain = pkgs.rust-bin.fromRustupToolchainFile ../rust-toolchain.toml;
  rustfmtToolchain = pkgs.rust-bin.selectLatestNightlyWith (
    nightly: nightly.minimal.override { extensions = [ "rustfmt" ]; }
  );

  craneLib = (crane.mkLib pkgs).overrideToolchain toolchain;
  rustfmtCrane = (crane.mkLib pkgs).overrideToolchain rustfmtToolchain;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      (craneLib.fileset.commonCargoSources ../.)
      ../.rustfmt.toml
      ../AUTHORS
      ../Makefile
      ../xtask/assets
      ../gtk_scene_capture/assets
      ../locales
      ../data
      ../clamav_admin_service/system_files
      ../clamd_configuration/setting_lists
      ../migrations
      ../src/host_services/lazaret_database/test_migrations
      ../deny.toml
      ../docs/usage.md
    ];
  };

  documentationSources = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../README.md
      ../CONTRIBUTING.md
      ../LICENSE
      ../AUTHORS
      ../docs
    ];
  };

  commonArgs = {
    inherit src;
    pname = "lazaret";
    version = (lib.importTOML ../Cargo.toml).package.version;
    cargoExtraArgs = "--locked --package lazaret --package lazaret-protection-status-proxy";
    strictDeps = true;
    nativeBuildInputs = [
      pkgs.pkg-config
      pkgs.glib
    ];
    buildInputs = [
      pkgs.gtk4
      pkgs.libadwaita
      pkgs.systemdLibs
    ];
    meta = {
      description = "Native GTK desktop frontend for host-installed ClamAV";
      license = lib.licenses.mit;
      mainProgram = "lazaret";
      platforms = lib.platforms.linux;
    };
  };

  cargoArtifacts = craneLib.buildDepsOnly commonArgs;

  lazaretPackage = nixpkgs.legacyPackages.${system}.callPackage ./local-source-package.nix { };

  clamavAdminArgs = {
    inherit src;
    pname = "lazaret-clamav-admin";
    version = "0.1.0";
    cargoExtraArgs = "--locked --package lazaret-clamav-admin --package lazaret-clamav-admin-proxy";
    strictDeps = true;
    meta = {
      description = "Validates and applies runtime ClamAV setting changes for Lazaret";
      license = lib.licenses.mit;
      mainProgram = "lazaret-clamav-admin";
      platforms = lib.platforms.linux;
    };
  };

  clamavAdminArtifacts = craneLib.buildDepsOnly clamavAdminArgs;

  clamavAdminTests = craneLib.cargoTest (
    clamavAdminArgs // { cargoArtifacts = clamavAdminArtifacts; }
  );

  clamavAdminClippy = craneLib.cargoClippy (
    clamavAdminArgs
    // {
      cargoArtifacts = clamavAdminArtifacts;
      cargoClippyExtraArgs = "--all-targets -- --deny warnings";
    }
  );

  xtaskArgs = {
    inherit src;
    pname = "xtask";
    version = "0.1.0";
    cargoExtraArgs = "--locked --package xtask";
    strictDeps = true;
    meta.mainProgram = "xtask";
  };

  xtaskArtifacts = craneLib.buildDepsOnly xtaskArgs;

  xtaskPackage = craneLib.buildPackage (
    xtaskArgs
    // {
      cargoArtifacts = xtaskArtifacts;
      doCheck = false;
    }
  );

  staticCraneLib = (crane.mkLib pkgs.pkgsStatic).overrideToolchain (
    staticPkgs:
    (staticPkgs.rust-bin.fromRustupToolchainFile ../rust-toolchain.toml).override {
      targets = [ staticPkgs.stdenv.hostPlatform.rust.rustcTarget ];
    }
  );

  staticXtaskPackage = staticCraneLib.buildPackage (
    xtaskArgs
    // {
      cargoArtifacts = staticCraneLib.buildDepsOnly xtaskArgs;
      doCheck = false;
    }
  );

  ciTools = import ./ci-tools.nix {
    inherit pkgs;
    xtask = xtaskPackage;
    xtaskStatic = staticXtaskPackage;
    rustToolchain = toolchain;
  };

  xtaskTests = craneLib.cargoTest (xtaskArgs // { cargoArtifacts = xtaskArtifacts; });

  xtaskClippy = craneLib.cargoClippy (
    xtaskArgs
    // {
      cargoArtifacts = xtaskArtifacts;
      cargoClippyExtraArgs = "--all-targets -- --deny warnings";
    }
  );

  vmTests = import ../vm-tests {
    lazaretModule = self.nixosModules.default;
    xtask = xtaskPackage;
  };

  moduleChecks = import ./module-checks.nix {
    inherit self nixpkgs pkgs;
  };

  screenshotRendering = import ./screenshots.nix {
    inherit pkgs;
    lazaret = lazaretPackage;
    xtask = xtaskPackage;
  };

  tests = craneLib.cargoTest (
    commonArgs
    // {
      inherit cargoArtifacts;
      nativeBuildInputs = commonArgs.nativeBuildInputs ++ [ pkgs.cacert ];
    }
  );

  clippy = craneLib.cargoClippy (
    commonArgs
    // {
      inherit cargoArtifacts;
      cargoClippyExtraArgs = "--all-targets -- --deny warnings";
    }
  );

  dependencyAdvisories = craneLib.cargoAudit {
    inherit src advisory-db;
    pname = "lazaret";
    inherit (commonArgs) version;
  };

  dependencyPolicy = craneLib.cargoDeny {
    inherit src;
    pname = "lazaret";
    inherit (commonArgs) version;
    cargoDenyChecks = "bans licenses sources";
  };

  unusedDependencies =
    pkgs.runCommand "lazaret-unused-dependencies" { nativeBuildInputs = [ pkgs.cargo-machete ]; }
      ''
        cd ${src}
        cargo-machete
        touch "$out"
      '';

  documentationLinks =
    pkgs.runCommand "lazaret-documentation-links"
      {
        nativeBuildInputs = [ pkgs.lychee ];
        SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
      }
      ''
        cd ${documentationSources}
        lychee --offline --no-progress --include-fragments docs README.md CONTRIBUTING.md
        touch "$out"
      '';

  fmt = rustfmtCrane.cargoFmt {
    inherit src;
    pname = "lazaret";
    inherit (commonArgs) version;
    cargoExtraArgs = "--all";
  };

  treefmtWrapper = pkgs.writeShellApplication {
    name = "treefmt";
    runtimeInputs = [
      pkgs.treefmt
      pkgs.nixfmt
      rustfmtToolchain
    ];
    text = ''
      exec treefmt "$@"
    '';
  };
  developmentSchemas =
    pkgs.runCommand "lazaret-development-schemas"
      {
        nativeBuildInputs = [ pkgs.glib ];
      }
      ''
        mkdir -p "$out"
        cp ${../data/desktop_integration/page.codeberg.wvhulle.Lazaret.gschema.xml} "$out/page.codeberg.wvhulle.Lazaret.gschema.xml"
        cp ${pkgs.glib.getSchemaPath pkgs.gtk4}/*.gschema.xml "$out"/
        cp ${pkgs.glib.getSchemaPath pkgs.gsettings-desktop-schemas}/*.gschema.xml "$out"/
        cp ${pkgs.glib.getSchemaPath pkgs.gsettings-desktop-schemas}/*.enums.xml "$out"/
        glib-compile-schemas --strict "$out"
      '';
  optionDocs = import ./option-docs.nix { inherit nixpkgs pkgs; };

  generatedDocsArguments = lib.escapeShellArgs [
    "--nixos-options-json"
    "${optionDocs}/nixos-options.json"
    "--home-manager-options-json"
    "${optionDocs}/home-manager-options.json"
    "--lazaret-program"
    (lib.getExe lazaretPackage)
  ];

  updateGeneratedDocs = pkgs.writeShellApplication {
    name = "update-generated-docs";
    text = ''
      exec ${lib.getExe xtaskPackage} update-generated-docs ${generatedDocsArguments} "$@"
    '';
  };

  documentationSite = import ./documentation-site.nix {
    inherit pkgs updateGeneratedDocs;
    inherit (screenshotRendering) screenshots;
  };

  documentationPreview = pkgs.writeShellApplication {
    name = "documentation-preview";
    runtimeInputs = [
      pkgs.static-web-server
      pkgs.xdg-utils
    ];
    text = ''
      port="''${1:-8000}"
      site_url="http://localhost:$port"
      static-web-server --port "$port" --root ${documentationSite} --index-files index.html &
      server_process=$!
      trap 'kill "$server_process"' EXIT
      echo "serving the documentation site on $site_url, stop with Ctrl+C"
      xdg-open "$site_url"
      wait "$server_process"
    '';
  };
in
{
  packages = {
    default = lazaretPackage;
    lazaret = lazaretPackage;
    deps = cargoArtifacts;
    xtask = xtaskPackage;
    update-generated-docs = updateGeneratedDocs;
    documentation-site = documentationSite;
    documentation-preview = documentationPreview;
    render-screenshots = screenshotRendering.renderScreenshots;
    push-to-cachix = screenshotRendering.cachixPush;
    fetch-from-cache = screenshotRendering.cacheFetch;
    dependency-checks = pkgs.linkFarmFromDrvs "lazaret-dependency-checks" [
      dependencyAdvisories
      dependencyPolicy
      unusedDependencies
    ];
    text-checks = pkgs.linkFarmFromDrvs "lazaret-text-checks" [
      documentationLinks
    ];
    inherit (screenshotRendering) screenshots;
  }
  // screenshotRendering.singleScenarioScreenshots
  // ciTools;

  checks =
    moduleChecks
    // vmTests.checksFor pkgs
    // {
      vm-nixpkgs-module = pkgs.testers.runNixOSTest {
        imports = [ ./nixos-test.nix ];
        defaults.imports = [ self.nixosModules.default ];
      };
    }
    // {
      inherit
        lazaretPackage
        tests
        clippy
        fmt
        xtaskTests
        xtaskClippy
        clamavAdminTests
        clamavAdminClippy
        dependencyAdvisories
        dependencyPolicy
        unusedDependencies
        documentationLinks
        ;
    };

  apps =
    lib.mapAttrs (_toolName: toolPackage: {
      type = "app";
      program = lib.getExe toolPackage;
    }) ciTools
    // {
      default = {
        type = "app";
        program = lib.getExe self.packages.${system}.default;
      };
      documentation-preview = {
        type = "app";
        program = lib.getExe documentationPreview;
      };
      update-generated-docs = {
        type = "app";
        program = lib.getExe updateGeneratedDocs;
      };
      render-screenshots = {
        type = "app";
        program = lib.getExe screenshotRendering.renderScreenshots;
      };
      push-to-cachix = {
        type = "app";
        program = lib.getExe screenshotRendering.cachixPush;
      };
      fetch-from-cache = {
        type = "app";
        program = lib.getExe screenshotRendering.cacheFetch;
      };
    };

  formatter = treefmtWrapper;

  devShells.default = craneLib.devShell {
    inputsFrom = [
      cargoArtifacts
      xtaskPackage
    ];
    packages = [
      treefmtWrapper
      rustfmtToolchain
      pkgs.clamav
      pkgs.git
      pkgs.glib
      pkgs.gnumake
      pkgs.nixfmt
      pkgs.sqlite
      (pkgs.diesel-cli.override {
        postgresqlSupport = false;
        mysqlSupport = false;
      })
      pkgs.cargo-deny
      pkgs.cargo-machete
      pkgs.lychee
      pkgs.minisign
      pkgs.dbus
      pkgs.grim
      pkgs.libwebp
      pkgs.sway
    ];
    GSETTINGS_SCHEMA_DIR = developmentSchemas;
    LAZARET_SCREENSHOT_FONTCONFIG = screenshotRendering.screenshotFonts;
    shellHook = ''
      export PATH="$PATH:${pkgs.at-spi2-core}/libexec"
      export LAZARET_SCREENSHOT_PROGRAM="$PWD/target/debug/lazaret"
    '';
  };
}
