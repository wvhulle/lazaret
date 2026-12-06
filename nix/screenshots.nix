{
  pkgs,
  lazaret,
  xtask,
}:
let
  screenshotFonts = pkgs.replaceVars ./screenshot-fonts.conf {
    fontDirectories = pkgs.makeFontsConf {
      fontDirectories = [ pkgs.adwaita-fonts ];
    };
  };

  renderScreenshots = pkgs.symlinkJoin {
    name = "render-screenshots";
    paths = [ xtask ];
    nativeBuildInputs = [ pkgs.makeWrapper ];
    postBuild = ''
      fixtureDirectory=$out/libexec/lazaret-fixture-programs
      mkdir -p $fixtureDirectory
      for programName in clamscan clamdscan freshclam clamd; do
        ln -s ${pkgs.lib.getExe xtask} $fixtureDirectory/$programName
      done
      for taskName in render-screenshots list-widgets; do
        makeWrapper $out/bin/xtask $out/bin/$taskName \
          --add-flags $taskName \
          --prefix PATH : ${
            pkgs.lib.makeBinPath [
              lazaret
              pkgs.dbus
              pkgs.grim
              pkgs.libwebp
              pkgs.sqlite
              pkgs.sway
            ]
          } \
          --prefix PATH : ${pkgs.at-spi2-core}/libexec \
          --set LAZARET_FIXTURE_PROGRAM_DIRECTORY $fixtureDirectory \
          --set FONTCONFIG_FILE ${screenshotFonts}
      done
    '';
    meta.mainProgram = "render-screenshots";
  };

  cachixPush =
    pkgs.runCommand "push-to-cachix"
      {
        nativeBuildInputs = [ pkgs.makeBinaryWrapper ];
        meta.mainProgram = "push-to-cachix";
      }
      ''
        makeWrapper ${pkgs.lib.getExe xtask} $out/bin/push-to-cachix \
          --add-flags push-to-cachix \
          --prefix PATH : ${
            pkgs.lib.makeBinPath [
              pkgs.cachix
              pkgs.nix
            ]
          }
      '';

  cacheFetch =
    pkgs.runCommand "fetch-from-cache"
      {
        nativeBuildInputs = [ pkgs.makeBinaryWrapper ];
        meta.mainProgram = "fetch-from-cache";
      }
      ''
        makeWrapper ${pkgs.lib.getExe xtask} $out/bin/fetch-from-cache \
          --add-flags fetch-from-cache \
          --prefix PATH : ${pkgs.lib.makeBinPath [ pkgs.nix ]}
      '';

  scenarioNames = pkgs.lib.concatMap (
    scenarioPiece: if pkgs.lib.isList scenarioPiece then scenarioPiece else [ ]
  ) (builtins.split ''animation_name: "([a-z-]+)"'' (builtins.readFile ../xtask/src/page_screenshots.rs));

  singleScenarioScreenshots = pkgs.lib.listToAttrs (
    map (scenarioName: {
      name = "screenshot-${scenarioName}";
      value = pkgs.runCommand "lazaret-screenshot-${scenarioName}" { } ''
        ${pkgs.lib.getExe renderScreenshots} $out --only ${scenarioName}
      '';
    }) scenarioNames
  );

  screenshots = pkgs.runCommand "lazaret-screenshots" { } ''
    mkdir $out
    ${pkgs.lib.concatMapStrings (scenarioScreenshots: ''
      cp ${scenarioScreenshots}/*.webp $out/
    '') (pkgs.lib.attrValues singleScenarioScreenshots)}
  '';
in
{
  inherit
    cacheFetch
    cachixPush
    renderScreenshots
    screenshotFonts
    screenshots
    singleScenarioScreenshots
    ;
}
