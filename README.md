<img src="https://codeberg.org/wvhulle/lazaret/raw/branch/main/data/desktop_integration/icons/hicolor/scalable/apps/page.codeberg.wvhulle.Lazaret.svg" width="96" align="right" alt="Lazaret icon: a walled quarantine station with a yellow flag on an island">

# Lazaret

A GTK desktop front-end for the [ClamAV](https://www.clamav.net/) that is already installed on your system. Lazaret scans files and folders, moves detections into a quarantine, alerts you when ClamAV finds something in the background, and schedules scans. It has no virus scanner of its own.

<img src="https://lazaret.app/screenshots/scan-results.webp" width="800" alt="Recording of a scan that found two threats, moving both to quarantine">

## Why an anti-virus on Linux?

Malware written for Linux desktops is rare, but not absent, and your machine also passes files on to others:

- **Package registries**: poisoned packages on npm, PyPI and crates.io end up in `~/.npm` or `~/.cargo/registry`. Lazaret's home folder scan checks these folders on purpose.
- **Files you pass on**: downloads, mail attachments and documents on a shared drive can be harmless on Linux and harmful to the Windows users who open them next.
- **Removable drives** from other computers.
- **Developer machines and servers**: cryptominers and droppers target machines with SSH keys and build credentials.

ClamAV finds known malware by its signatures and some unknown malware by heuristics. It is one layer, next to updates, limited privileges and backups, not a replacement for them.

## Quick start

1. Install ClamAV and turn on its daemon and signature updates.
2. Install Lazaret:

   | System | Guide | Live tuning of clamd |
   |---|---|---|
   | NixOS (recommended, and used by the author) | [NixOS or Home Manager module](https://lazaret.app/install/nixos.html) | yes |
   | Debian 13, Ubuntu 26.04, Fedora, Arch Linux | [Build from source with `make`](https://lazaret.app/install/from-source.html) | yes |
   | Any distribution | [Flatpak bundle from the releases](https://lazaret.app/install/flatpak.html) | no |

3. Scan your downloads:

   ```sh
   lazaret ~/Downloads
   ```

Lazaret opens on the first area that needs your attention. Press <kbd>F1</kbd> for the help of the page you are on, or <kbd>Ctrl</kbd>+<kbd>?</kbd> for the keyboard shortcuts.

## Documentation

- [Usage](https://lazaret.app/usage.html): what you do on each page, from signatures to sent samples.
- [Install guides](https://lazaret.app/install/nixos.html): ClamAV setup, background alerts, live tuning and API keys for each system.
- [ClamAV manual](https://docs.clamav.net/): clamd, freshclam, on-access scanning and signatures, from the ClamAV project.
- [Contributing](https://lazaret.app/contributing.html): how Lazaret works, debugging, development and releases.

## Background

Lazaret started as a hard fork of [ClamUI](https://github.com/linx-systems/clamui), which had a back-end written with Tauri. I wanted a tighter integration with the host, so I switched to full-stack Rust, apart from the GTK bindings.

## License

MIT. See [LICENSE](https://codeberg.org/wvhulle/lazaret/src/branch/main/LICENSE) and [AUTHORS](https://codeberg.org/wvhulle/lazaret/src/branch/main/AUTHORS).
