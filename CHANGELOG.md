# Changelog

All notable changes to BrewShop. Versions follow [Semantic Versioning](https://semver.org).

## Unreleased

### Added
- "Discover" lists the most installed packages of the last 30 days first, with a filter per category.
- "Install" and "Open" buttons on the cards.
- New app icon in the macOS style: four glass tiles, one being installed.
- New look: cards with a label in their category's colour, rank and install count, Bricolage Grotesque, ink instead of the system accent colour.
- The top bar is two pills: the sections in the middle, Guide, Log and Settings on the right.
- `install.sh` can sign with your own certificate (`git config brewshop.signid`), so Full Disk Access survives a rebuild.

### Changed
- A package whose only issue is coming from a third-party tap is labelled "Third-party" in orange instead of "Unsafe" in red. Downloading it still asks for the password.
- "My apps" opens on "Installed by you", which now includes your apps and anything to check; dependencies are under "All".
- Service rows show the description and a Start or Stop button.
- "Pin (block updates)" moved into the "…" menu of the details.
- Card descriptions use two lines.

### Fixed
- "Update all" is no longer offered when there is nothing to update.
- The choices in Settings are aligned on the right like the switches.
- VoiceOver reads cards as buttons and tabs as radio buttons instead of checkboxes, and names the package of each star and "…".

## 0.3.0 - 2026-12-21

### Added
- Background check every 15 minutes, next to 1, 6 and 24 hours.
- Packages are shown as cards grouped by category, with updates and warnings on top; navigation moved to a top bar.
- Unsafe packages, and unsafe dependencies about to be downloaded, are flagged and ask for the password first.
- `brew autoremove` in Maintenance; service commands that fit the service's current state, with its status in words.

### Changed
- The update notification announces each outdated package once, instead of whenever the count changes; a failed notification is retried on the next run.
- The window checks the network only while it is in front, and skips its own `brew update` when the background check runs every 15 minutes.
- Uninstall stops a loaded service first, removes every version (pinned ones too), finishes half-done uninstalls and gives a root-owned keg back to the user.
- App uninstall and zap are blocked while Full Disk Access is off; a cask whose app is gone says "App not found".
- `install.sh` keeps the background check as set in Settings and waits for a running background check.

### Fixed
- Updates to the same version that never went away.
- Non-UTF-8 brew output no longer stops brew; exported CSV cells no longer open as formulas.
- A double click on Uninstall no longer also confirms it; arrow keys follow the Installed list sorted Z–A.
- Favourites, ignored updates and the notification memory are written whole or not at all.
- After an upgrade, the hint to restart a service no longer gets lost when a setting is changed while the upgrade runs.
- Packages from third-party taps show their new version right after an upgrade.

### Security
- Updated rustls-webpki, webpki-roots, url and rustix (RUSTSEC-2026-0381/0382/0486/0592).
- Updated serde_json (RUSTSEC-2026-0649/0650/0659; BrewShop did not use the affected features).

## 0.2.1 - 2026-11-17

### Added
- Automatic refresh: BrewShop runs `brew update` and rereads the installed packages by itself at launch, when you return to the window (at most every 10 minutes) and periodically; a brief Homebrew lock or a failed read is retried once.

### Changed
- While the automatic check is still running, Updates says “Checking for updates…” instead of “Everything is up to date”.
- `install.sh` installs to `/Applications/BrewShop.app`, the same copy the DMG and the Dock use, and removes the old copy in `~/Applications`.

## 0.2.0 - 2026-11-12

### Added
- English interface next to Italian, chosen in the settings (default: the language of macOS). English user manual.
- Cancel button for the running operation; closing the window during an operation asks first.
- Updates: tick boxes with "Update selected", and "Ignore this version" to hide an update until a newer one is out.
- Reinstall action in the package details.
- Taps: list, add and remove them in the settings. Packages from taps show their description, version and website.
- Deprecated and disabled packages are labelled; Homebrew's caveats are shown; disabled packages cannot be installed.
- Search results are ranked: exact name, name prefix, name match, description.
- After an upgrade, running services of upgraded formulae get a restart prompt.
- "Install from the Brewfile on the Desktop" in the maintenance commands.
- Background check switch and interval (1 h, 6 h, 24 h) in the settings; it also works for an app installed from the DMG.
- "Work anyway" keeps network actions enabled while the catalog host is unreachable.
- Window size and position, and the sort order, are remembered.
- GitHub release workflow: a universal DMG with its SHA-256 for every `v*` tag.
- `CONTRIBUTING.md`, `SECURITY.md`, `docs/ARCHITECTURE.md`, issue and pull request templates, Italian README.

### Changed
- The cached catalog is shown at launch and refreshed in the background; offline retries no longer parse the cache.
- Pinned formulae are no longer listed as outdated.
- Apps that update themselves are detected with `--greedy-auto-updates`, so `version :latest` casks are no longer always outdated.
- A cask whose app was deleted or moved by hand stays listed as "app not found" instead of offering an upgrade that fails.
- The notification counts what the sidebar counts and is sent only when the count changes.
- The formula/cask filter applies only in Browse.
- The session log uses local time.
- The version is read from `Cargo.toml` by `install.sh`; the DMG step is optional.

### Fixed
- `brew info` waited for the lock of the commands that change Homebrew.
- Starting a root service could delete a third-party LaunchAgent whose file name ended like the service.
- `install.sh` failed on any Mac without the author's DMG folder, after the app had already been replaced.
- The in-app guide showed Markdown links as raw text.
- Favicon downloads had no timeout.

## 0.1.0

First version: catalog browsing and search, install, upgrade, uninstall and zap, pin, services, maintenance commands, background notifications, interprocess lock, atomic catalog refresh, safe installer.
