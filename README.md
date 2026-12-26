# BrewShop

[![CI](https://github.com/JakiWZ/BrewShop/actions/workflows/ci.yml/badge.svg)](https://github.com/JakiWZ/BrewShop/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A fast, native macOS app for [Homebrew](https://brew.sh): browse the whole catalog, install, update and remove formulae and casks, manage services and taps, and get a notification when something is outdated. No terminal needed.

Free and open source (MIT). Written in Rust with [egui](https://github.com/emilk/egui). The interface is in English and Italian.

*Leggi in italiano: [README.it.md](README.it.md).*

## Contents

- [Features](#features)
- [Install](#install)
- [Usage](#usage)
- [How it works](#how-it-works)
- [Privacy and security](#privacy-and-security)
- [Troubleshooting](#troubleshooting)
- [Development](#development)
- [Known limits and roadmap](#known-limits-and-roadmap)
- [Contributing](#contributing)

## Features

- **Discover** apps as cards, ordered by Homebrew's install counts of the last 30 days, with a filter per category (guessed from their descriptions) and updates and packages to check on top. Every formula and cask of the official Homebrew API is there. Search covers name, display title and description, and ranks exact and prefix matches first.
- **Install, update, reinstall, uninstall**, uninstall with `--zap` (also moves app data to the Trash; needs a second confirmation), pin and unpin formulae.
- **Updates your way**: one package, a ticked selection, or everything. A version can be ignored until a newer one is out. Apps that update themselves are listed only on request and upgraded only after a confirmation.
- **Cancel** a running operation; closing the window during one asks first.
- **Services**: start, stop and restart `brew services`, including system (root) services through the macOS password dialog. After an upgrade, BrewShop offers to restart the services that were upgraded.
- **Taps**: list, add and remove third-party repositories. Packages from taps show their real description and version.
- **Warnings where they matter**: deprecated and disabled packages are labelled, Homebrew's caveats are shown, and a formula's dependants are listed before you remove it.
- **Maintenance**: `brew doctor`, `brew cleanup`, export a `Brewfile` and install from one.
- **Background notifications**: an optional LaunchAgent checks for updates every 15 minutes or every 1, 6 or 24 hours, and notifies only when a new package is outdated.
- **Offline-friendly**: the cached catalog is on screen at once, network actions switch off while the catalog host is unreachable (with a "work anyway" override) and come back by themselves.
- **Fast and quiet**: parallel `brew` reads, cached search results, and a UI that idles at about 0% CPU.
- **Keyboard**: ⌘F search, ⌘1–⌘7 sections, ↑/↓ selection, Esc. No shortcut can start an install, upgrade or removal.

## Install

Requirements: macOS (Apple Silicon or Intel) and [Homebrew](https://brew.sh).

### From a release (no Rust needed)

1. Download `BrewShop-<version>.dmg` from the [Releases](https://github.com/JakiWZ/BrewShop/releases) page. A `.sha256` file is published next to it: `shasum -a 256 -c BrewShop-<version>.dmg.sha256`.
2. Open the DMG and drag **BrewShop** to **Applications**.
3. First launch: BrewShop is ad-hoc signed, not notarized by Apple (notarization needs a paid developer account). macOS will refuse a double click. Right-click the app, choose **Open**, then **Open** again. If macOS still refuses, run `xattr -dr com.apple.quarantine /Applications/BrewShop.app`.
4. Optional: turn on **Settings > Notifications > Background check**.

### From source

```sh
git clone https://github.com/JakiWZ/BrewShop.git
cd BrewShop
./install.sh
```

Needs [Rust](https://rustup.rs) 1.89 or newer. `install.sh` builds a release binary and creates:

| What | Where |
|------|-------|
| The app bundle (code signed, ad-hoc unless you set an identity) | `/Applications/BrewShop.app` |
| Password dialog helper | `BrewShop.app/Contents/Resources/askpass.sh` |
| Background check (every 6 h and at login; a reinstall keeps what you set in Settings) | `~/Library/LaunchAgents/com.jaki.brewshop.notify.plist` |

The script stages, signs and verifies the new app before touching the installed one, keeps a verified backup of the previous install in `~/BrewShop-backup-<date>.noindex`, refuses to run while BrewShop is open, and restores the previous app and agent if anything fails after the swap.

### Uninstall

```sh
launchctl bootout gui/$(id -u)/com.jaki.brewshop.notify
rm ~/Library/LaunchAgents/com.jaki.brewshop.notify.plist
rm -rf ~/Applications/BrewShop.app /Applications/BrewShop.app
rm -rf ~/Library/Caches/brewshop ~/Library/Application\ Support/BrewShop ~/Library/Logs/BrewShop
```

## Usage

The full guide is the user manual, also available inside the app (⌘7): [English](MANUAL.en.md), [Italiano](MANUALE.md).

| Where | What it does |
|-------|--------------|
| **Top bar** | Discover / My apps / Updates / Services, then Guide, Log, Settings and the catalog state. |
| **Cards** | Name, description and labels: *Unsafe*, *Third-party*, *Installed*, *Update available*, *Pinned*, *Tool*. Click a card to open its detail page. |
| **Updates** | **Update** on a row, tick boxes plus **Update selected**, or **Update all**. "…" > *Ignore this version* hides an update until a newer one is out. |
| **Reload** | Downloads the catalog again and runs `brew update`. |
| **Details** | Description, version, website, dependencies, Homebrew's notes and the actions. Uninstall sits in a *Danger zone* and needs a second click. |
| **Activity drawer** | Streams the output of every `brew` command live, with **Cancel**. |
| **Settings** | Formulae on/off, language, theme, density, background check, maintenance commands, taps. |

By default only casks (GUI apps) are shown. Turn on *Also show command-line tools* in the settings to see formulae, leaves and services.

## How it works

A short tour; [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) has the details.

- **Catalog**: `formula.json` and `cask.json` from [formulae.brew.sh](https://formulae.brew.sh/docs/api/), cached in `~/Library/Caches/brewshop`. At launch the cache is shown immediately and refreshed in the background. The refresh is all-or-nothing: both files are downloaded to temporary files, fully parsed and sanity-checked, and only then renamed over the old ones. A network error, an invalid response or a crash leaves the previous cache in use.
- **State**: installed, outdated, leaves, pinned, taps, services and the details of installed packages come from `brew list`, `brew outdated --json=v2` (plus `--greedy-auto-updates`), `brew leaves`, `brew tap`, `brew info --installed --json=v2` and `brew services list --json`, run in parallel. It is re-read after every action and, while the window is visible, every 15 minutes.
- **Commands**: every action runs `brew` as a child process with arguments passed as argv, never through a shell. Verbs and package names are checked against whitelists before anything runs.
- **Concurrency**: commands that change Homebrew take an exclusive `flock` shared by the app and the background check. The `brew` child inherits the lock, so it stays held even if BrewShop crashes.
- **Environment** for every command: `HOMEBREW_NO_AUTOREMOVE=1` (never silently remove dependencies), `HOMEBREW_NO_ENV_HINTS=1`, `SUDO_ASKPASS` (graphical password prompt). Homebrew's own auto-update runs only before `install`, `upgrade` and `reinstall`.
- **Errors**: if Homebrew cannot be read, the last good state stays on screen with a red banner. Common failures get a plain-language hint in the log.
- **Background check**: `brewshop --notify` runs `brew update`, reads the state and notifies. It logs outcomes (never package names) to `~/Library/Logs/BrewShop/notify.log`.

## Privacy and security

- BrewShop talks to `formulae.brew.sh` (catalog and public install counts), to whatever Homebrew itself downloads, and, if *Show app icons* is on, to a Google favicon service that sees the hostnames of the packages you scroll past. Turn the icons off in the settings to avoid that.
- No telemetry, no account, no analytics.
- Administrator rights are requested by Homebrew (some casks), for system services, and before downloading an unsafe or third-party package (deprecated, over http, from a third-party tap, or needing such a dependency) or restoring a Brewfile, always through the macOS password dialog.

Details and how to report a vulnerability: [SECURITY.md](SECURITY.md).

## Troubleshooting

- **"Full Disk Access" error while uninstalling a cask**: enable BrewShop in *System Settings > Privacy & Security > Full Disk Access* and restart the app.
- **`Cannot resume` on a download**: BrewShop removes the partial file and retries once; if it still fails, delete `*.incomplete` in `~/Library/Caches/Homebrew/downloads`.
- **HTTP 429 / 502 on a download**: the vendor's server is overloaded; try again later.
- **Greyed-out buttons**: the catalog host is unreachable. They come back by themselves; press *Work anyway* if the rest of the network is fine.
- **An operation never ends**: press *Cancel* in the Activity drawer.
- **No notifications**: allow BrewShop in *System Settings > Notifications* and check *Settings > Notifications > Background check*; `launchctl list | grep brewshop` shows whether the agent is loaded.
- **A new release is not listed**: press *Reload*.

## Development

```sh
cargo run                                   # run the GUI
cargo test                                  # tests (they never touch the real Homebrew)
cargo fmt --check                           # formatting, as in CI
cargo clippy --all-targets -- -D warnings   # lint, as in CI
./install.sh                                # build and reinstall the app
```

- `BREWSHOP_BREW=<path>` points BrewShop at another `brew` executable (for example a fake one).
- `BREWSHOP_BUNDLE_ONLY=<dir> ./install.sh` only builds, signs and verifies `<dir>/BrewShop.app`.
- `git config brewshop.signid <hash>` (or `BREWSHOP_SIGN_ID`) signs with your own certificate, listed by `security find-identity -v -p codesigning`. Without it the signature is ad-hoc, and macOS drops Full Disk Access at every new build. The certificate name, which may hold your email, is readable in the signed app and in the DMG.
- `BREWSHOP_DMG_DIR=<dir> ./install.sh` also writes `BrewShop.dmg` into an existing folder.
- `brewshop --notify` runs the headless check used by the LaunchAgent.

**Releasing**: set the version in `Cargo.toml`, update `CHANGELOG.md`, commit, then `git tag v<version> && git push --tags`. The release workflow checks that the tag matches, runs the tests, builds a universal binary and publishes the DMG with its checksum.

## Known limits and roadmap

- The app is not notarized, so the first launch needs the right-click step above.
- BrewShop does not update itself and is not yet installable with `brew install --cask`.
- Nothing coordinates with `brew` run from Terminal at the same time.
- A command running as root (a system service) cannot be cancelled.
- Categories are guessed from descriptions, so some packages land in the wrong one; there is no popularity ranking.

## Contributing

Issues and pull requests are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md). Changes are listed in [CHANGELOG.md](CHANGELOG.md).

## License

[MIT](LICENSE)
