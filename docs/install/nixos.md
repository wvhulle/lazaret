# Install on NixOS

NixOS is the recommended way to run Lazaret, and the one I use. The module sets up ClamAV, background alerts and live tuning in one go.

## Requirements

- NixOS with flakes enabled
- A graphical session with systemd user services

## Install ClamAV

Lazaret uses the ClamAV of your system. The NixOS module turns on clamd and freshclam by default; set `services.clamav.daemon.enable = false` or `services.clamav.updater.enable = false` to opt out.

[On-access scanning](https://docs.clamav.net/manual/OnAccess.html) is up to you, because you choose which directories it watches:

```nix
services.clamav = {
  clamonacc.enable = true;
  daemon.settings.OnAccessIncludePath = [ "/home/alice/Downloads" ];
};
```

The Home Manager module can't change system services, so with it you turn on `services.clamav.daemon.enable` and `services.clamav.updater.enable` yourself.

## Install Lazaret

Add the flake as an input and import one of its modules:

```nix
{
  inputs.lazaret.url = "git+https://codeberg.org/wvhulle/lazaret";

  outputs = { nixpkgs, lazaret, ... }: {
    nixosConfigurations.my-host = nixpkgs.lib.nixosSystem {
      modules = [
        lazaret.nixosModules.default
        { services.lazaret.enable = true; }
      ];
    };
  };
}
```

The flake uses the binary cache `wvhulle.cachix.org`. Accept its settings when Nix asks, or Nix builds Lazaret locally.

Choose one module:

- `lazaret.nixosModules.default` installs Lazaret for every user and is required for live tuning and system-wide key files.
- `lazaret.homeManagerModules.default` installs it for one user, from your Home Manager configuration. It also accepts `services.lazaret.settings`, which fixes preferences from your configuration:

  ```nix
  services.lazaret = {
    enable = true;
    settings = {
      close-action = "minimize";
      notifications-enabled = true;
    };
  };
  ```

  These values are locked: the app shows them as set in your configuration and doesn't let you change them. Nothing is written to your own dconf database. The keys are listed under [Preferences](../usage.md#preferences).

Enable Lazaret in only one of them.

## Background alerts

`services.lazaret.enable` starts `lazaret --background` with your graphical session, so detections by clamd and on-access scanning raise a notification even when the window is closed. Check it with:

```sh
systemctl --user status lazaret.service
```

## Live tuning

Live tuning lets you change chosen [clamd settings](https://docs.clamav.net/manual/Usage/Configuration.html) from the app. It is on whenever `services.lazaret.enable` is set and clamd isn't turned off, and by default allows the six detection switches on the Scan Engine page.

Each change shows what will happen and asks for an administrator password. A change that leaves clamd unable to start is rolled back.

```nix
services.lazaret.liveTuning = {
  allowedSettings = [ "DetectPUA" "OnAccessMaxFileSize" "MaxThreads" ];
  reductionLifetime = 3600;
};
```

Settings that can be allowed:

<!-- generated:tunable-settings:start -->
<!-- generated:tunable-settings:end -->

- Settings that run commands or change identity, such as `VirusEvent` or `User`, fail evaluation.
- Changes are stored in `/var/lib/lazaret/live-overrides.toml`, outside your Nix files. Each changed row offers the line to copy into your configuration, and a button to go back to it.
- A change that reduces protection, such as turning off PUA detection, ends on its own after `reductionLifetime` seconds (one day by default).

Set `services.lazaret.liveTuning.enable = false` to keep clamd fully declarative.

## API keys for reputation lookups

Keys you paste under **Preferences → Online Services** are kept in your keyring. To manage them as secrets instead, point Lazaret at files from agenix or sops-nix. Only the path ends up in the Nix store, and the file has to be readable by your user:

```nix
age.secrets.abuse-ch-key.owner = "alice";
services.lazaret.apiKeyFiles.abuseCh = config.age.secrets.abuse-ch-key.path;
services.lazaret.apiKeyFiles.virustotal = config.age.secrets.virustotal-key.path;
```

When a path is set, Lazaret reads that file and hides the paste field.

## Options

### NixOS module

<!-- generated:nixos-options:start -->
<!-- generated:nixos-options:end -->

### Home Manager module

<!-- generated:home-manager-options:start -->
<!-- generated:home-manager-options:end -->

## Troubleshooting

- **No clamd socket**: clamd isn't running or listens elsewhere. Check `systemctl status clamav-daemon` and the clamd socket path that Scan Engine shows.
- **Detections don't appear**: Lazaret can't read the system journal. Add your user to `systemd-journal` with `users.users.alice.extraGroups = [ "systemd-journal" ];`.
- **No password prompt for live tuning or trust**: your desktop has no polkit agent running. Read `journalctl -u lazaret-clamav-admin`.
- **Key unreadable**: the key file isn't readable by your user. Check the `owner` of the secret.
- **Signatures stay old**: read `journalctl -u clamav-freshclam` and the [freshclam FAQ](https://docs.clamav.net/faq/faq-freshclam.html).

## Update

```sh
nix flake update lazaret
sudo nixos-rebuild switch
```

## Uninstall

Remove the module and `services.lazaret`, and switch. Your quarantine stays in `~/.local/share/lazaret` until you delete it.
