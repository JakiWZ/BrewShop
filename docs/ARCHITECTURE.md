# Architecture

BrewShop is one Rust binary: a GUI built with [egui](https://github.com/emilk/egui) (`eframe`), plus a headless mode (`--notify`) used by a LaunchAgent. This page explains how the parts fit and which rules hold them together.

## The one-way flow

```
            reads                    returns
  ui::render ─────▶ App (state) ◀──────────── worker threads
      │                 ▲                            ▲
      │ Vec<Intent>     │ App::apply                 │ Msg over a channel
      └─────────────────┘──────▶ BrewRunner ─────────┘
                                 (brew child process)
```

1. **Rendering** (`src/ui/`) reads the `App` and returns a list of `Intent`s. It never changes state, runs a process or touches a file. A test scans the UI sources for forbidden calls.
2. **`App::apply`** (`src/app.rs`) is the only place where an intent changes state or starts Homebrew work. It ignores mutating intents while an operation runs and network intents while offline.
3. **Workers** are plain threads. They run `brew` through a `BrewRunner` and send `Msg` values back (log lines, the new state, the catalog, `Done`). A forwarder thread wakes the UI after each message, so the window needs no polling timer.
4. **`App::pump`** applies the messages. It also runs while the window is hidden; the periodic refresh does not.

## Modules

| Module | What it owns |
|--------|--------------|
| `main.rs` | Entry point, the eframe glue, `--notify`. |
| `app.rs` | `App`, `Intent`, `apply`, `pump`, the visible list, settings files. |
| `ui/` | `render`, pages (`browse`, `detail`, `services`, `settings`, `log`, `help`), `navbar`, `activity`, `widgets`, `theme`, `icons`. |
| `brew.rs` | `BrewRunner`, `RealRunner`, argument builders, `load_state`, `run_brew` with retries and hints. |
| `lock.rs` | `flock`-based lock and `LockingRunner`, which wraps a runner and locks around mutations. |
| `catalog.rs` | `Pkg`, parsing, the cache and its atomic refresh. |
| `category.rs` | The category of a package, guessed from the words of its name and description. |
| `favicon.rs` | Package icons, fetched on demand and cached. |
| `agent.rs` | The LaunchAgent plist and `launchctl` calls. |
| `agentlog.rs` | Timestamps, `notify.log`, CSV export. |
| `i18n.rs` | Italian/English: `t(it, en)` and `tf!`. |

## Running Homebrew

`BrewRunner` is a trait with two real operations: `run` (stream merged stdout+stderr line by line) and `output` (capture stdout). `RealRunner` spawns `brew` directly, with argv; `FakeRunner` records calls and replays scripted results for tests.

- **Whitelists**: `action_args`, `services_args`, `tap_args` and `upgrade_args` are the only producers of mutating argument lists. They accept a fixed set of verbs and names that pass `validate_pkg`.
- **Auto-update policy**: `auto_update_policy` decides per verb whether Homebrew may refresh its index first. Only `install`, `upgrade`, `reinstall`, `update` and `bundle install` may; everything else gets `HOMEBREW_NO_AUTO_UPDATE=1`.
- **Retries and hints**: `run_attempts` reruns once after a network error or a corrupt partial download, and turns known failure lines into a plain-language hint.
- **Cancel**: the child runs in its own process group; `cancel` sends SIGTERM to the group. A cancelled command is neither retried nor reported as an error.
- **sudo**: a command whose first argument is the `SUDO` marker runs as `sudo -A brew ...`, with `SUDO_ASKPASS` pointing at the dialog script in the bundle. Only system services use it.

## The lock

Two BrewShop processes (the GUI and `--notify`, or two windows) must not change Homebrew at once. `LockingRunner` takes an exclusive `flock` on `~/Library/Application Support/BrewShop/brew.lock` around every command that `is_read_only` does not list.

- The lock file is passed to the `brew` child as its stdin. The kernel keeps the lock while any process holds that file description, so it survives a BrewShop crash and ends when `brew` and its children are gone. Nothing stale can be left behind.
- Reads never wait.
- A waiting command says so in the log, can be cancelled, and gives up after 15 minutes (60 s for `--notify`).

## The catalog

`load_catalog` returns a `CatalogOutcome`: optional new data and a status (`Fresh`, `Cached`, `Stale`, `Unavailable`).

- Both API files are downloaded to temporary files, parsed, checked (not empty, not less than half the previous size) and only then renamed over the cache. A failure at any point leaves the old pair in place.
- One refresh runs at a time (`catalog.lock`); a second one waits briefly, then uses the cache.
- At launch the cache is sent to the UI first, whatever its age, then the refresh runs. When the UI already has data, a failed refresh reads only the files' modification time: this is what keeps the offline retry (every 10 s) cheap.
- Installed packages missing from the API (third-party taps) are added from `brew info --installed`.

## Local state

`load_state` runs the read-only `brew` commands in parallel threads and returns a `State` or an error. `App::apply_state` never replaces good data with a failed read. On top of the raw state the app applies, in order: the "self-updating apps" setting (`drop_greedy`), ignored updates (`drop_ignored`), then derived prompts (service restarts after an upgrade).

## Offline behaviour

`catalog_down()` is the fact (the last refresh failed, or a reachability probe failed). `offline()` is the policy: network actions are disabled while the catalog is down, unless the user chose "work anyway". The retry loop follows the fact, the buttons follow the policy.

## The background check

`brewshop --notify` runs `brew update -q` (skipped if the GUI holds the lock), reads the state, applies the same filters as the GUI and sends a notification if the count is positive and different from the previous run. `agent.rs` and `install.sh` write the same LaunchAgent plist; a test keeps them identical.

## Installing

`install.sh` builds the bundle in a staging directory, signs and verifies it, backs up the installed app and agent, swaps, loads the agent, and rolls everything back if a step after the swap fails. `BREWSHOP_BUNDLE_ONLY` stops after the verified bundle; the release workflow uses it with a universal binary.

## Testing approach

- Logic is tested through `App::apply` with a `FakeRunner`; `brew_calls` lists the mutating commands an intent produced.
- Rendering is tested headlessly: full frames at several sizes and themes, text extracted from the painted shapes.
- The lock and the installer are tested with real processes: the test binary re-executes itself as a second process, and `install.sh` runs in a temporary `HOME` with stubbed tools.
- Some tests read the sources on purpose (for example, UI files must not contain `Command::new`): they protect the rules in this document.
