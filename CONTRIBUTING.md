# Contributing

Issues and pull requests are welcome on [Codeberg](https://codeberg.org/wvhulle/lazaret/issues). Translations are welcome too, and need no Rust: see [translations](https://lazaret.app/development.html#translations).

Write [conventional commits](https://www.conventionalcommits.org/), for example `fix(scan): keep the toast open long enough to act on`. CI checks them on every pull request, and release-plz builds the changelog and the releases from them.

## How does it work?

Lazaret runs as the desktop user and drives the ClamAV that the system already has. It never bundles a scan engine and never runs as root. The only privileged part is a small admin service that applies clamd setting changes after polkit has asked for an administrator password.

```mermaid
flowchart LR
    subgraph desktop["lazaret (desktop user)"]
        pages["Pages and dialogs"]
        vault[("Quarantine and history")]
    end

    subgraph host["Host"]
        programs["clamdscan, clamscan, freshclam"]
        clamd[("clamd socket")]
        systemd["systemd"]
        journal[("journal")]
        keyring["keyring"]
    end

    admin["lazaret-clamav-admin (root)"]
    polkit["polkit"]
    services["VirusTotal, MalwareBazaar, CIRCL"]

    pages -->|runs| programs
    programs --> clamd
    pages -->|D-Bus| systemd
    pages -->|reads detections| journal
    pages --> vault
    pages -->|hashes and signature names| services
    pages --> keyring
    pages -->|system bus| admin
    admin -->|asks| polkit
    admin -->|restarts clamd| systemd
```

[Architecture](https://lazaret.app/architecture.html) has the details and the safety rules behind scanning, quarantine and live tuning.

## Debugging

When you report a bug, attach the logs of the part that misbehaves:

- **The window**: start `lazaret` from a terminal and copy what it prints.
- **Background alerts**: `journalctl --user -u lazaret`.
- **Live tuning and trust for all users**: `journalctl -u lazaret-clamav-admin -u lazaret-settings-merge`.
- **ClamAV itself**: `journalctl -u clamav-daemon -u clamav-clamonacc -u clamav-freshclam` (the unit names on NixOS and Debian).

## Development

[Development](https://lazaret.app/development.html) covers the dev shell, tests, VM tests, screenshots, translations, the docs site and releases.
