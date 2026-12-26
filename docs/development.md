# Development

## Build and test

```sh
nix develop path:.
cargo test
cargo clippy --all-targets
nix flake check path:.
```

`nix flake check` builds the package and runs:

- the unit tests, Clippy and formatting of the three crates;
- the checks of the NixOS and Home Manager modules;
- the two NixOS VM journeys;
- the dependency checks: `cargo audit` against the pinned RustSec database, `cargo deny` with `deny.toml`, and `cargo machete`;
- `lychee --offline` over the Markdown files, for relative links and anchors.

The dev shell has the same tools, so `cargo deny check`, `cargo machete` and `lychee --offline docs` also run locally.

Tests that need a real ClamAV host are ignored by default:

```sh
cargo test host_ -- --ignored
```

## Run

```sh
nix run path:.
```

Debug builds use the application ID `page.codeberg.wvhulle.Lazaret.Devel` and their own data directory, so they run next to an installed Lazaret without touching its quarantine or settings.

## VM tests

```sh
nix build path:.#checks.x86_64-linux.vm-desktop-user-journey
nix build path:.#checks.x86_64-linux.vm-administrator-journey
```

Each journey boots a desktop session with real ClamAV services and walks through the window like a user:

| Journey | Covers |
|---|---|
| `vm-desktop-user-journey` | What only a real session shows: an on-access block and its alert, Look Up, quarantine, a manual scan from the file manager, a sample on an NFS share, an upload, Update Now during a network outage, and detections made while Lazaret was closed. |
| `vm-administrator-journey` | What needs the administrator password: trust for all users, Run Now on a system scan timer without a password, and live tuning with refused settings and rollback. |

Logic such as submission bookkeeping, trust and restore belongs in `cargo test`, where it runs in seconds.

### Machines

| Machine | Role |
|---|---|
| `desktop` | The session under test, with clamd, clamonacc and freshclam. |
| `internet` | Answers as MalwareBazaar, CIRCL, VirusTotal, URLhaus and a signature mirror over TLS. Its control port sets failure answers, the signature release to serve, and outages. Any connection to another port fails the test. |
| `fileserver` | Exports a team share over NFS, which the desktop watches with on-access scanning. |

The samples are built for the test: an EICAR file, a document that the first signature release wrongly detects, and a dropper that only the second release detects.

### How journeys find widgets

Journeys never read the screen. They find widgets over AT-SPI by role and accessible name, as a screen reader does, and type through a virtual input device, so the password prompt and file chooser get real keystrokes.

- Every widget a test uses needs an accessible name: give an icon-only button a tooltip.
- The labels a journey looks for come from the English catalogue, so rewording a message keeps the tests working and removing one breaks the build.
- A journey stops at the first failure, lists every named widget in the session and saves a screenshot.

In CI the journeys run one after the other, after the checks pass, and push their results to Cachix, so a commit that changes none of a journey's inputs doesn't boot its VM again.

## Rules for changes

- [ ] The feature helps block viruses or exploits, on top of a ClamAV that already runs.
- [ ] No bundled scan engine. Lazaret runs only ClamAV programs your account can't replace, and runs them through the Flatpak sandbox when there is one.
- [ ] No `systemctl` or `journalctl` and no refresh timers: talk to systemd over D-Bus, read the journal through libsystemd, and react to signals and journal wakeups.
- [ ] The window never runs as root. The admin service is the only privileged code: it asks polkit for every request and enforces the protected settings itself, never trusting the window.
- [ ] Scanner output is split as bytes, decoded lossily and sanitized, because file names can be any bytes. Rows that show file names never interpret markup.
- [ ] Quarantine moves don't follow links, check the hash, and run in the order copy, pending record, remove source, commit. A move in progress is never aborted.
- [ ] Every page, dialog and row is a component whose state is plain data, changed only in answer to messages. Background work returns as a stream of messages and is cancelled with the state that started it.
- [ ] Code lives where a user meets it in the window: a page's subpages and dialogs sit inside its directory. Code without a screen sits with the host services.

[Architecture](architecture.md) explains the reasons behind these rules, and [style](style.md) the rules for the docs.

## Changing the database schema

The schema of `lazaret.db` is managed with [Diesel](https://diesel.rs) migrations in `migrations/`, one directory per change with an `up.sql` and a `down.sql`. They are compiled into the binary and applied when Lazaret opens the database. `src/host_services/lazaret_database/database_schema.rs` is generated from them; don't edit it by hand.

1. Create the migration in the dev shell: `diesel migration generate <descriptive_name>`, then write `up.sql` and the `down.sql` that undoes it.
2. Apply it to a scratch database, which also regenerates the schema file: `diesel migration run --database-url /tmp/schema.db`. Check that it reverses cleanly with `diesel migration redo --database-url /tmp/schema.db`.
3. SQLite reports `INTEGER` as 32-bit and single-column text keys as nullable, so `diesel.toml` applies `database_schema.patch` to the generated file. If the patch no longer applies, regenerate it as a diff from the plain `diesel print-schema` output.
4. Never edit a migration that a release has shipped: databases that already ran it won't run it again.
5. Test with a database at the previous version: create it without your migration, add rows, then open it with the current code and check the rows.

## Translations

Translating needs no Rust. Each language has a [Fluent](https://projectfluent.org) catalogue in `locales/<language>/lazaret.ftl`; English in `locales/en/lazaret.ftl` is the source. Untranslated messages fall back to English, and the build prints how many each language misses.

```sh
LANGUAGE=de cargo run
```

To add a language, create `locales/<tag>/lazaret.ftl` with a BCP 47 tag such as `pt-BR`, starting with `-brand-name = Lazaret`.

When you add English text, the build turns every message into a typed function, so a missing or misspelt variable fails to compile. Give translators data, not finished text:

- A count is a number: `{ $count -> [one] … *[other] … }`, or `{ NUMBER($count) }` for a second count in one message.
- A variable selected on other keys is a choice. Translations may only use the keys English uses, and one variable has the same keys across a module.
- Never insert one translated message into another. Write a message per case, or pass a choice.
- Name variables after what they hold, such as `$relative-time` for "2 days ago".

Name a message after where it appears, not after its English text: a module prefix (`startup`, `window`, `scans`, `findings`, `signatures`, `preferences`, `widgets`, `host`, `headless`), two to four words, and the widget role (`-title`, `-tooltip`, `-button`). Give each place its own message, even when the English is the same.

The build fails when a catalogue has a syntax error, an id has no module prefix, or a translation uses a variable, choice key or term that English doesn't have.

## Docs site

The site at [lazaret.app](https://lazaret.app/) is built with mdbook from `docs/`, the README and the contributing guide:

```sh
nix run path:.#documentation-preview          # build, serve and open it on port 8000
nix build path:.#documentation-site
```

The build renders every recording, fills the generated sections from the NixOS modules, the settings schema, the tunable settings list and `lazaret --help`, and checks every link offline. To see the generated sections in your working copy, without committing them:

```sh
nix run path:.#update-generated-docs
```

## Screenshots and recordings

```sh
nix build path:.#screenshot-manual-scan
nix build path:.#screenshots
```

Each scenario renders an animated webp in a headless sway session with stand-in ClamAV programs, and is its own build, so a deploy shows progress per recording. Scenarios find widgets by role and accessible name, like the VM journeys, so layout changes don't break them. To see the names on a page:

```sh
nix build path:.#render-screenshots
result/bin/list-widgets -- --page=manual-scan
```

Never commit images; the docs site hosts them.

## Packaging

Native installs go through the Makefile: `make deps`, `make build`, `make install`, `make install-live-tuning` and `make uninstall`. CI checks that route in Debian, Ubuntu, Fedora and Arch containers:

```sh
nix run path:.#prepare-ci-tools
podman run --rm -v $PWD:/src -w /src -e CARGO_TARGET_DIR=target/debian debian:trixie .ci-tools/xtask check-source-install
```

The check installs, verifies every installed file, and uninstalls again. For Fedora, pass `-e CLAMD_CONFIG=/etc/clamd.d/scan.conf -e CLAMD_UNIT=clamd@scan.service`.

The Flatpak bundle:

```sh
nix run path:.#build-flatpak-bundle -- dist
flatpak install --user dist/lazaret-x86_64.flatpak
```

## Releases

[release-plz](https://release-plz.dev/) cuts releases from the conventional commits: a `feat`, `fix` or `perf` commit on `main` leads to a release. Only the `lazaret` crate is released.

- **`.woodpecker/release.yaml`**: opens or updates a release pull request on every push to `main`, with the version bump and changelog. Merging it tags `v<version>` and creates the Codeberg release.
- **`.forgejo/workflows/flatpak.yaml`**: the only Forgejo Actions workflow, because flatpak-builder needs a privileged container that Codeberg's Woodpecker can't grant. It attaches the Flatpak bundle to a release, with a `.sha256` checksum and a `.minisig` signature made with the `MINISIGN_SECRET_KEY` secret. Without the secret the upload fails rather than publishing an unsigned file. The public key is `minisign.pub`.
- **`.woodpecker/checks.yaml`**: the cargo, module, dependency and text checks, and conventional commits on pull requests.
- **`.woodpecker/vm-tests.yaml`**: the two VM journeys on every push to `main`, after the checks.
- **`.woodpecker/source-install.yaml`**: the install from source on four distributions, one after the other.
- **`.woodpecker/online-links.yaml`**: external links, weekly, never failing the build.
- **`.woodpecker/dependency-update-pr.yaml`**: a weekly pull request that updates `Cargo.lock` and `flake.lock`.

Automation that pushes, opens pull requests or creates releases acts as `wvhulle-bot`.

## nixpkgs

Three files under `nix` are the same files nixpkgs carries. The flake builds and tests them too, with the source replaced by the working tree. Change them here, then copy them over:

```sh
cp nix/package.nix ../nixpkgs/pkgs/by-name/la/lazaret/package.nix
```

```sh
cp nix/nixos-module.nix ../nixpkgs/nixos/modules/services/security/lazaret.nix
```

```sh
cp nix/nixos-test.nix ../nixpkgs/nixos/tests/lazaret.nix
```

The source hash in the package always points at an earlier release, because a release can't contain its own hash. After a release, update the version and hashes in nixpkgs and copy the package back.
