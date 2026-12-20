# Architecture

Lazaret is a front-end for the ClamAV already installed on the host. It never bundles a scan engine and never runs as root. This page explains how the parts fit together and which rules keep them safe; the checklist for changes is in [development](development.md#rules-for-changes).

## Components

```mermaid
flowchart LR
    subgraph desktop["lazaret (desktop user)"]
        pages["Pages and dialogs"]
        lookups["Reputation lookups"]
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
    internet["VirusTotal, MalwareBazaar, CIRCL"]
    panel["desktop panels"]

    pages -->|runs| programs
    programs --> clamd
    pages -->|D-Bus| systemd
    pages -->|reads detections| journal
    pages --> vault
    lookups -->|HTTPS| internet
    lookups --> keyring
    pages -->|system bus| admin
    admin -->|asks| polkit
    admin -->|restarts clamd| systemd
    panel -->|session bus, read-only| pages
```

The source is laid out like the window: one directory per sidebar group, one per page inside it, and a page's dialogs inside the page. Code without a screen is grouped by what it talks to: ClamAV, the quarantine, systemd, the journal, the admin service and the online services.

The interface follows the Elm architecture. Every page keeps its state as plain data, changed only in answer to messages from widgets and finished work, and the view is derived from that state. Nothing is shared between widgets.

Lazaret reaches the host in three ways, never through `systemctl` or `journalctl`:

- **ClamAV programs**: it runs `clamdscan`, `clamscan` and `freshclam` from `PATH`, but only a copy the desktop user can't replace. The file, every directory above it and every link on the way must be out of the user's control, so malware running as you can't plant a `clamdscan` that reports every file as clean.
- **systemd** over D-Bus, for unit states, starting units and installing timers.
- **The journal** through libsystemd.

Pages react to D-Bus signals and journal wakeups instead of refreshing on timers.

## Scanning

```mermaid
sequenceDiagram
    participant Page as Scan page
    participant Scanner as clamdscan or clamscan

    Page->>Scanner: clamdscan --ping 1
    alt clamd answers
        Page->>Scanner: clamdscan --fdpass --file-list
    else no clamd
        Page->>Scanner: clamscan -r
    end
    loop every output line
        Scanner-->>Page: raw bytes, sanitized before display
    end
    Scanner-->>Page: exit status and summary
```

When clamd answers a ping, Lazaret scans through it and passes file descriptors with `--fdpass`, so clamd reads the files you can read. Otherwise it falls back to `clamscan`, with the same detection settings clamd uses passed as flags, because `clamscan` doesn't read `clamd.conf`.

File names can be any bytes, so output is split as bytes, decoded lossily and sanitized, and rows that show file names never interpret markup.

## Quarantine

```mermaid
sequenceDiagram
    participant Action as Quarantine action
    participant Vault as Quarantine folder
    participant Records as Quarantine records
    participant Source as Detected file

    Action->>Source: open without following links
    Action->>Vault: copy, hash, flush to disk
    Action->>Records: record the move as pending, with the hash
    Action->>Source: remove, after checking it is still the same file
    Action->>Records: commit
```

A crash at any step leaves either the original file or a complete, recorded copy, and the pending record tells the next start which step to finish. A move that has started is never aborted.

- **Neutralized payloads**: each file is stored XORed with its own random key, so other scanners, indexers and thumbnailers don't recognize it and it can't be run by accident. The recorded SHA-256 is that of the original content.
- **Blocked files**: a file that on-access scanning blocked from reading is renamed into quarantine first and neutralized afterwards, through an encoded copy that is checked and renamed over it.
- **Checking again**: quarantined content is piped into `clamdscan -` (or `clamscan -`), so it never touches the disk unencoded. This happens before every restore and after every signature update.

## Live tuning

```mermaid
sequenceDiagram
    participant Settings as Settings row
    participant Admin as lazaret-clamav-admin
    participant Polkit as polkit
    participant Systemd as systemd
    participant Clamd as clamd

    Settings->>Admin: SetSettings or ResetSettings (system bus)
    Admin->>Admin: check types and the allowed settings
    Admin->>Polkit: authorize apply-settings
    Polkit-->>Admin: allowed after a password prompt
    Admin->>Admin: store the change, merge /run/lazaret/clamd.conf
    Admin->>Systemd: restart clamd, wait for the job
    Admin->>Clamd: ping on its socket
    alt answers
        Admin-->>Settings: applied
    else unit failed or stopped
        Admin->>Admin: restore the previous changes, restart again
        Admin-->>Settings: rolled back
    end
```

The admin service is started by D-Bus and authorizes each request with polkit, so the window is never trusted.

- **Versioned interface**: the service owns `page.codeberg.wvhulle.Lazaret.ClamavAdmin` and serves `page.codeberg.wvhulle.Lazaret.ClamavAdmin1` at `/page/codeberg/wvhulle/Lazaret/ClamavAdmin1`. Settings travel as an `a{sv}` dictionary of typed values, answers as `applied`, `applied-reload-pending` or `rolled-back`, and each refusal as its own error name under `page.codeberg.wvhulle.Lazaret.ClamavAdmin.Error`, such as `AuthorizationDismissed` when the password prompt was closed.
- **One request at a time**: requests are applied one after another, and the service exits only after a minute without any running request.

- **Typed settings**: every tunable setting has the value type clamd expects, and a change is checked when it is read. Settings that run commands or change identity have no type at all, so no request can express them.
- **Allowed settings**: only those in `/etc/lazaret/tunable-settings`.
- **Stored changes**: `/var/lib/lazaret/live-overrides.toml` holds each change as permanent or as a temporary reduction. Setting a value back to the system configuration removes it. If the file can't be read, the merge uses the system configuration unchanged.
- **Reductions expire**: a change that checks less than the system configuration ends after `/etc/lazaret/reduction-lifetime` seconds, when `lazaret-reduction-expiry.timer` removes it and restarts clamd.
- **Merging**: `lazaret-settings-merge.service` writes `/run/lazaret/clamd.conf` before every start of clamd, including restarts after `nixos-rebuild` or `apt`. clamd and clamonacc see that file in place of the system `clamd.conf`, so their start commands stay as the distribution wrote them.
- **Waiting without timeouts**: the service waits for systemd's restart job, then for clamd to answer on its socket. If the unit fails or stops first, the change is rolled back.
- **Sandbox**: the admin service, the merge and the expiry run read-only, without home directories or network beyond local sockets, with only the capabilities to read files and write ClamAV's allow lists. The administrator VM journey checks that `systemd-analyze security` rates them 3.0 or lower.

## Trusted detections

Trust is per user by default. Your trusted hashes and ignored detection names sit in your own database and need no password. Lazaret applies them to the scans it runs: a matching detection is reported as skipped, not as a threat, and is never quarantined automatically. Background alerts only apply ignored names, and never open the detected file, because with on-access blocking that open would be detected again. ClamAV itself and other users are unaffected.

Trust for all users goes through the admin service, which writes ClamAV's allow lists in the signature folder:

- `lazaret-local.sfp` holds the hash and size of every file trusted for all users.
- `lazaret-local.ign2` holds ignored detection names. Lazaret only removes entries from it, because an ignored name hides every file with that detection, for everyone.
- Each change has its own polkit action, and the prompt names the exact hash or detection name. Heuristic detections can only be trusted by hash.
- The lists are never read or written through a link, and clamd reloads its signatures after each change.

Every settings change, expiry and trust request, refused ones too, goes to the system journal, with fields such as `LAZARET_ACTION`, `LAZARET_OUTCOME` and `LAZARET_REQUESTER_UID`:

```sh
journalctl -u lazaret-clamav-admin -o verbose
```

Lazaret reads these records back only from the admin service running as root, so software running as you can neither forge nor erase them.

## Background alerts and scheduled scans

```mermaid
flowchart LR
    session["graphical session"] --> service["lazaret.service: lazaret --background"]
    journal[("journal: clamd, clamonacc")] -->|wakeup| service
    service --> alert["notification and Detections page"]
    service -->|ProtectionStatus1| panel["desktop panel"]
    timer["lazaret-scheduled-scan.timer"] --> scheduled["lazaret --scheduled-scan"]
    scheduled --> scanner["clamdscan or clamscan"]
    scheduled --> history[("history")]
```

`lazaret --background` runs without a window and follows the journal of the ClamAV services. Scheduled scans are a systemd user timer and service in `~/.config/systemd/user`, running the same scanner code as the Manual Scan page.

While it runs, with or without a window, Lazaret owns `page.codeberg.wvhulle.Lazaret.ProtectionStatus` on the session bus and serves the read-only interface `page.codeberg.wvhulle.Lazaret.ProtectionStatus1` at `/page/codeberg/wvhulle/Lazaret/ProtectionStatus1`, so a desktop panel can show its state without opening the window. Its properties announce every change:

| Property | Holds |
| --- | --- |
| `UnresolvedDetections` | How many detections still wait for a decision. |
| `LatestDetection` | The newest of them: its signature name, file path and when it was last seen. |
| `ProtectionState` | Whether clamd answers, whether on-access scanning runs, and which settings are reduced, permanently or until when. |
| `SignatureFreshness` | Whether the signatures are fresh, aging, stale or missing, and whether the updater fails. |
| `ScanProgress` | A manual scan's phase and file counts, or that a scheduled scan runs. |

The structured properties travel as a variant name with a dictionary of fields, `(sa{sv})`, so a newer Lazaret can add variants that older panels read as unrecognised. When a second Lazaret starts, for example a development build, it leaves the name to the first one.

## Stored data

Lazaret keeps one SQLite database, `lazaret.db`, in `~/.local/share/lazaret` (or `$XDG_DATA_HOME/lazaret`), with the quarantined payloads in `quarantine` next to it. Inside the Flatpak this sits in the sandbox.

- **Migrations**: the Diesel migrations in `migrations/` are compiled in and applied together in one transaction, so a database is never left half upgraded. Databases from releases before Diesel are recognised by their `user_version` and adopted without re-running their steps. A database with a migration this release doesn't know is refused without being changed, and `user_version` is set so that those older releases refuse a database they can't read.
- **Locks**: `lazaret.lock` lets one connection use the database at a time. `quarantine.lock` lets one process move files in or out of quarantine; a scheduled scan that finds it taken leaves its detections in place.
- **Shape**: each state that carries its own data has its own table, deleted with its parent, so no column holds a placeholder such as `0` or an empty string. `CHECK` constraints list the valid values, and foreign keys are always on.
- **Hashes without keys**: submissions and detections name content by hash but don't depend on a quarantine entry, because the file may never have been quarantined or may be restored later.
- **Hand edits**: an entry whose stored hash or date doesn't parse is treated as unverified, so an edited database can't make Lazaret restore unchecked content.

## Deployments

```mermaid
flowchart TB
    subgraph native["NixOS and source installs"]
        nativeApp["lazaret"] -->|runs| nativeScanner["clamdscan on the host"]
        nativeApp -->|system bus| nativeAdmin["lazaret-clamav-admin"]
        nativeService["lazaret.service"]
    end
    subgraph flatpak["Flatpak"]
        sandboxApp["lazaret in the sandbox"] -->|flatpak-spawn --host| sandboxScanner["clamdscan on the host"]
        sandboxApp -->|Background portal| autostart["autostart with --background"]
        sandboxApp -.->|no admin service| missing["live tuning unavailable"]
    end
```

The NixOS module and `make install` install the admin service with its polkit, D-Bus and systemd files, and the user service. A Flatpak can't ship a privileged service, so live tuning isn't available there. Inside the sandbox, Lazaret runs the host's ClamAV programs with `flatpak-spawn --host`, translates paths under `/run/host` back to host paths, and starts in the background through the Background portal.
