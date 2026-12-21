# Usage

Each page explains its own rows in their subtitles and tooltips. This page is a short tour: what you do where, and the workflows that cross pages. Press <kbd>F1</kbd> in the window to jump to the section of the page you are on.

## The sidebar

<img src="https://lazaret.app/screenshots/start-page.webp" width="800" alt="Recording of the window opening on the first area that needs attention, with the status of every area in the sidebar">

The sidebar follows the way a detection travels:

- **Signatures**: where detections come from.
- **Scans**: how files get checked.
- **Findings**: what was found and what you did about it.

Each entry shows its state underneath; hover its icon to read what the icon means. Lazaret opens on the first entry that needs attention, or on Detections when everything is fine. <kbd>Ctrl</kbd>+<kbd>?</kbd> lists the keyboard shortcuts for every page.

## Command line

<!-- generated:command-line:start -->
<!-- generated:command-line:end -->

## Signature Sources

<img src="https://lazaret.app/screenshots/signature-sources.webp" width="800" alt="Recording of the Signature Sources page, expanding a signature source that shows how to add it">

See where ClamAV's signatures come from, and add third-party sources such as Sanesecurity or URLhaus with the lines each row gives you. The abuse.ch row opens the key that URLhaus and MalwareBazaar need.

## Database Updates

<img src="https://lazaret.app/screenshots/database-updates.webp" width="800" alt="Recording of the Database Updates page, expanding the signatures step with its last updates and the Update Now button">

Check how old the signatures are, and press **Update Now** to download new ones right away. Select an update in the history to read its full output. The ClamAV manual explains [how freshclam updates signatures](https://docs.clamav.net/manual/Usage/SignatureManagement.html).

## Manual Scan

<img src="https://lazaret.app/screenshots/manual-scan.webp" width="800" alt="Recording of the Manual Scan page, then the profile manager opened with Manage Profiles">

Drop files or folders on the page, or pass them on the command line, and press **Start Scan**. Profiles save a set of targets.

The results list every threat with its severity, and files the scanner never reported on as a problem. From a threat you can quarantine, trust, exclude or report the file.

<img src="https://lazaret.app/screenshots/scan-results.webp" width="800" alt="Recording of a finished scan with two threats, the quarantine confirmation and the results after both files moved to quarantine">

## Scan Engine

<img src="https://lazaret.app/screenshots/scan-engine.webp" width="800" alt="Recording of the Scan Engine page with the clamd status and the detection options">

Check that clamd runs and which signatures it loaded, and choose what ClamAV reports: [potentially unwanted programs](https://docs.clamav.net/faq/faq-pua.html), heuristics, Office macros, encrypted or oversized files. Changing a clamd setting here needs live tuning, which your [install guide](install/nixos.md#live-tuning) sets up.

Every setting row says where its value comes from: your choice, the default, your NixOS or Home Manager configuration, or a file such as `clamd.conf`. A row that needs your attention opens by itself, and a lock means you can't change the value here. The ClamAV manual describes [every clamd setting](https://docs.clamav.net/manual/Usage/Configuration.html).

## On-Access Scanning

<img src="https://lazaret.app/screenshots/on-access.webp" width="800" alt="Recording of the On-Access Scanning page with its watched folders and settings">

See which folders clamonacc watches and whether it blocks detected files or only reports them. The page flags setups that clamonacc rejects or that can loop. [On-access scanning](https://docs.clamav.net/manual/OnAccess.html) in the ClamAV manual explains how to set it up.

## Scheduled Scans

<img src="https://lazaret.app/screenshots/scheduled-scans.webp" width="800" alt="Recording of the Scheduled Scans page with the schedule and its next run">

Choose how often Lazaret scans and which targets. Scheduled scans run while Lazaret is closed, and catch up after the computer was off. When your system already has a scan timer, the page shows when it runs next, and the **Manual Scan** page can start it with **Run Now**, without an administrator password.

## Removable Drives

<img src="https://lazaret.app/screenshots/removable-drives.webp" width="800" alt="Recording of the Removable Drives page with the auto-scan settings and the drives seen">

Turn on **Device Auto-Scan** to scan drives a few seconds after they are mounted. The page lists every drive it has seen and why it was or wasn't scanned.

## Detections

<img src="https://lazaret.app/screenshots/detections.webp" width="800" alt="Recording of the Detections page, opening one detection's timeline">

When clamd or on-access scanning detects a file in the background, Lazaret raises a notification, as long as it runs in the background (see your install guide). Open a detection to see its timeline, and quarantine, delete or keep the file. **Look Up** asks MalwareBazaar about the signature name, never the file.

## Quarantine

<img src="https://lazaret.app/screenshots/quarantine.webp" width="800" alt="Recording of the Quarantine page opening an entry that shows its hash, reputation lookups and false positive actions">

Open an entry to look up its hash, restore it or delete it. Lazaret checks every quarantined file again after each signature update, and marks the ones that are no longer detected, so you can restore a false positive once ClamAV fixes it.

## Trusted Detections

<img src="https://lazaret.app/screenshots/trusted-detections.webp" width="800" alt="Recording of the Trusted Detections page with the trusted files and ignored detections">

Review what you trusted for yourself, and ClamAV's own [allow lists](https://docs.clamav.net/manual/Signatures/AllowLists.html), which apply to every user. Malware with administrator rights could hide itself there, so check that every entry was added on purpose.

<img src="https://lazaret.app/screenshots/scan-exclusions.webp" width="800" alt="Recording of the exclusions on the Trusted Detections page, with folders and patterns that scans skip">

Exclusions skip folders and patterns in every scan: manual, scheduled and removable drive scans. Trusting covers one file's exact content; an exclusion covers a path, whatever it contains.

## Sent Samples

<img src="https://lazaret.app/screenshots/sent-samples.webp" width="800" alt="Recording of the Sent Samples page with the list of files sent to public databases">

Follow everything you sent to a public database until it is settled: fixed or detected in a signature update, listed, or analysed.

## When a detection is wrong

1. **Trust the file**, from **Trust…** in Quarantine or **Trust This File…** on a scan result. Trusting covers this exact content only; a changed copy is checked again.
   - **Trust for Me** needs no password, but ClamAV still detects the file, so on-access scanning can still block it.
   - **Trust for All Users…** asks for the administrator password and adds the file to ClamAV's allow list. It isn't available in the Flatpak.
2. **Report it** with **Report…**, so the ClamAV team fixes the signature for everyone. Prefer this over ignoring the detection, which hides it in every file.

The ClamAV FAQ explains [how false positive reports are handled](https://docs.clamav.net/faq/faq-malware-fp-reports.html).

## What leaves your computer

A lookup sends only a SHA-256 hash or a signature name. A file leaves your computer only after you confirm a dialog that names the file, the service and what is sent:

| Service | Receives | Who can see it |
|---|---|---|
| ClamAV (Cisco Talos) | the file, your name and email address | Talos only |
| MalwareBazaar (abuse.ch) | a quarantined file, named by its hash | everyone: samples are public |
| VirusTotal | a quarantined file up to 32 MB, named by its hash | VirusTotal's paying customers |

A service without a key is off: nothing is sent to it.

## Preferences

<img src="https://lazaret.app/screenshots/preferences.webp" width="800" alt="Recording of the general preferences">

The preferences cover the window, starting in the background, notifications and file-manager actions. **Online Services** holds the API keys, stored in your keyring unless your install guide points Lazaret at key files.

<img src="https://lazaret.app/screenshots/online-services.webp" width="800" alt="Recording of the Online Services preferences with what each service receives and the API keys">

Every preference is also a GSettings key, so you can set it with `gsettings` or from Home Manager:

<!-- generated:preferences:start -->
<!-- generated:preferences:end -->
