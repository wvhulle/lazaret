{
  pkgs,
  screenshots,
  updateGeneratedDocs,
}:
let
  inherit (pkgs) lib;
in
pkgs.stdenvNoCC.mkDerivation {
  pname = "lazaret-documentation-site";
  version = "0";
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../book.toml
      ../docs
      ../README.md
      ../CHANGELOG.md
      ../CONTRIBUTING.md
      ../data/desktop_integration/page.codeberg.wvhulle.Lazaret.gschema.xml
      ../data/desktop_integration/icons/hicolor/scalable/apps/page.codeberg.wvhulle.Lazaret.svg
      ../clamd_configuration/setting_lists/tunable-clamd-settings.txt
    ];
  };

  nativeBuildInputs = [
    pkgs.mdbook
    pkgs.mdbook-mermaid
  ];
  nativeInstallCheckInputs = [ pkgs.lychee ];

  postPatch = ''
    ${lib.getExe updateGeneratedDocs} --repository-root .
    mdbook-mermaid install .
    shopt -s globstar
    for markdown in README.md CONTRIBUTING.md docs/**/*.md; do
      substituteInPlace "$markdown" \
        --replace-quiet https://codeberg.org/wvhulle/lazaret/raw/branch/main/data/desktop_integration/icons/hicolor/scalable/apps/page.codeberg.wvhulle.Lazaret.svg /icon.svg \
        --replace-quiet https://lazaret.app/ /
    done
    cd ${screenshots}
    for screenshot in *.webp; do
      content_hash=$(sha256sum "$screenshot" | head -c 12)
      screenshot_url="/screenshots/$screenshot"
      sed -i "s#''${screenshot_url//./\\.}#&?v=$content_hash#g" "$OLDPWD"/README.md "$OLDPWD"/docs/**/*.md
    done
    cd "$OLDPWD"
  '';

  buildPhase = ''
    runHook preBuild
    mdbook build . --dest-dir site
    runHook postBuild
  '';

  installPhase = ''
    runHook preInstall
    mv site $out
    mkdir $out/screenshots
    cp ${screenshots}/*.webp $out/screenshots/
    cp data/desktop_integration/icons/hicolor/scalable/apps/page.codeberg.wvhulle.Lazaret.svg $out/icon.svg
    runHook postInstall
  '';

  dontFixup = true;

  doInstallCheck = true;
  SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
  installCheckPhase = ''
    runHook preInstallCheck
    if grep -rl --include='*.html' 'raw/branch/' $out; then
      echo "hotlinks to Codeberg raw branches remain in the pages above"
      exit 1
    fi
    if [ -n "$(find $out -type l)" ]; then
      find $out -type l
      echo "static-web-server rejects symlinks that resolve outside the site root"
      exit 1
    fi
    lychee --no-progress --offline --include-fragments --root-dir $out "$out/**/*.html"
    runHook postInstallCheck
  '';
}
