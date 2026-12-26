# Security

## Reporting a vulnerability

Please do not open a public issue for a security problem. Use GitHub's private reporting instead: on the repository page, **Security > Report a vulnerability**. Describe the problem and how to reproduce it; a fix or an answer will follow as soon as possible.

## What BrewShop does on your Mac

BrewShop is a front end for Homebrew. It can do what `brew` can do with your user account, and nothing runs without a click (except the read-only background check, if you turn it on).

### Commands

- Every Homebrew action runs `brew` as a child process. Arguments are passed as argv, never through a shell, so a package name cannot inject a command.
- Verbs come from fixed whitelists (`action_args`, `services_args`, `tap_args`, `upgrade_args` in `src/brew.rs`). Package and tap names must match `validate_pkg`: letters, digits and `@+._-/`, not starting with `-` or `/`, no `..`.
- Rendering code cannot reach Homebrew or the filesystem: it only emits intents, and a test enforces it.

### Administrator rights

- BrewShop itself never runs as root.
- Some casks make Homebrew call `sudo`. Homebrew then asks for the password through `askpass.sh`, a small script inside the app bundle that shows the standard macOS password dialog (`osascript`). The password goes from that dialog to `sudo`; BrewShop does not read, log or store it.
- System services (those that Homebrew marks as requiring root) are started, stopped and restarted with `sudo -A brew services ...`, through the same dialog. Before starting one, BrewShop removes Homebrew's own conflicting user LaunchAgent for that service (`homebrew.mxcl.<name>.plist` or `sh.brew.<name>.plist` in `~/Library/LaunchAgents`), and nothing else.

### Files BrewShop writes

| Path | Content |
|------|---------|
| `~/Library/Caches/brewshop` | The catalog (two JSON files) and downloaded favicons. |
| `~/Library/Application Support/BrewShop` | Settings (small marker files), favourites, ignored updates, the lock file, window state. |
| `~/Library/Logs/BrewShop` | `notify.log` (outcomes of the background check, no package names; directory `0700`, file `0600`), `notify.last` (names of the packages outdated at the last check) and the logs you export. |
| `~/Library/LaunchAgents/com.jaki.brewshop.notify.plist` | The background check, only if enabled. |
| `~/Desktop/Brewfile` | Only when you press the export button; an existing file is not overwritten. |

It also deletes Homebrew's interrupted downloads (`*.incomplete` in `~/Library/Caches/Homebrew/downloads`) when a download fails with "Cannot resume".

### Network

- `formulae.brew.sh`: the catalog and the public install counts, over HTTPS, and a TCP reachability probe every 10 seconds while the window is in front.
- Whatever Homebrew itself contacts to download packages.
- `t3.gstatic.com` (a Google favicon service), only if *Show app icons* is on: it receives the hostname of each package's homepage as you scroll. Turn the setting off to make no such request.
- Nothing else. No telemetry, no analytics, no update check for BrewShop itself.

### Distribution

Release DMGs are built by the public GitHub Actions workflow in `.github/workflows/release.yml` and published with a SHA-256 checksum. The app is ad-hoc signed and not notarized by Apple, so macOS asks for an explicit confirmation on first launch. You can always build it yourself with `./install.sh`.

## Known limits

- BrewShop trusts Homebrew and the packages you choose to install; it does not review them.
- Nothing coordinates with a `brew` command you run in Terminal at the same time.
- A catalog response that is valid JSON but semantically wrong is not detected (an empty or drastically smaller one is).
