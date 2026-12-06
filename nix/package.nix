{
  lib,
  rustPlatform,
  pkg-config,
  glib,
  gnumake,
  wrapGAppsHook4,
  gtk4,
  libadwaita,
  systemdLibs,
  sqlite,
  dconf,
  adwaita-icon-theme,
  hicolor-icon-theme,
  cacert,
  nix-update-script,
}:
rustPlatform.buildRustPackage (finalAttrs: {
  pname = "lazaret";
  version = (lib.importTOML ../Cargo.toml).package.version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.difference ../. (
      lib.fileset.unions [
        (lib.fileset.difference ../docs ../docs/usage.md)
        ../book.toml
        ../README.md
        ../CONTRIBUTING.md
      ]
    );
  };

  cargoLock.lockFile = ../Cargo.lock;

  cargoBuildFlags = [
    "--package"
    "lazaret"
    "--package"
    "lazaret-clamav-admin"
  ];
  cargoTestFlags = finalAttrs.cargoBuildFlags;

  strictDeps = true;

  nativeBuildInputs = [
    pkg-config
    glib
    gnumake
    wrapGAppsHook4
  ];

  buildInputs = [
    gtk4
    libadwaita
    systemdLibs
    sqlite
    adwaita-icon-theme
    dconf
  ];

  postInstall = ''
    make install-data install-clamav-admin \
      PREFIX="$out" \
      RELEASE_ADMIN_SERVICE_BINARY="$out/bin/lazaret-clamav-admin"
    rm "$out/bin/lazaret-clamav-admin"
  '';

  nativeCheckInputs = [ cacert ];

  dontWrapGApps = true;

  preFixup = ''
    gappsWrapperArgs+=(--prefix XDG_DATA_DIRS : "$out/share:${
      lib.makeSearchPath "share" [
        adwaita-icon-theme
        hicolor-icon-theme
      ]
    }")
  '';

  postFixup = ''
    wrapGApp "$out/bin/lazaret"
  '';

  passthru.updateScript = nix-update-script { };

  meta = {
    description = "Native GTK desktop frontend for host-installed ClamAV";
    homepage = "https://codeberg.org/wvhulle/lazaret";
    changelog = "https://codeberg.org/wvhulle/lazaret/src/tag/v${finalAttrs.version}/CHANGELOG.md";
    license = lib.licenses.mit;
    mainProgram = "lazaret";
    platforms = lib.platforms.linux;
  };
})
