# Contributing to BrewShop

Thanks for helping. BrewShop is a small codebase with strict rules about what may touch Homebrew; this page tells you how to work in it.

## Setup

You need macOS, [Homebrew](https://brew.sh) and [Rust](https://rustup.rs) 1.89 or newer.

```sh
git clone https://github.com/JakiWZ/BrewShop.git
cd BrewShop
cargo run
```

Before you open a pull request, these three must pass (CI runs the same):

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests never run the real Homebrew: they use `FakeRunner` (`src/brew.rs`) or throwaway shell scripts. `install.sh` is tested inside a temporary `HOME` with stubbed `cargo`, `codesign` and `launchctl`.

## Where things live

| Path | Responsibility |
|------|----------------|
| `src/app.rs` | State and logic. `App::apply` is the only place that changes state or starts a Homebrew command. |
| `src/ui/` | Rendering only. Every function reads the `App` and returns `Intent`s. |
| `src/brew.rs` | Running `brew`, argument whitelists, reading the local state, error hints. |
| `src/catalog.rs` | Downloading, validating and caching the catalog. |
| `src/lock.rs` | The cross-process lock for commands that change Homebrew. |
| `src/agent.rs`, `src/agentlog.rs` | The background LaunchAgent and its log. |
| `src/i18n.rs` | Italian and English texts. |
| `install.sh` | Builds the bundle and installs it safely. |

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains the design.

## Rules that keep the app safe

1. **UI code never touches Homebrew or the filesystem.** It only emits `Intent`s. A test (`ui_sources_cannot_reach_homebrew_or_the_filesystem`) fails if a UI file mentions `Command::new`, `std::fs` and similar.
2. **Every `brew` invocation is built by a function in `src/brew.rs`** (`action_args`, `services_args`, `tap_args`, `upgrade_args`) that checks the verb against a whitelist and the name with `validate_pkg`. Arguments are passed as argv, never through a shell.
3. **A new `brew` verb needs two decisions**: is it read-only (`is_read_only` in `src/lock.rs`; anything else takes the lock) and may Homebrew auto-update before it (`auto_update_policy` in `src/brew.rs`).
4. **Destructive actions need two clicks** and no keyboard shortcut may start a Homebrew operation.
5. **A failed read never replaces good data.** Errors are shown; the last good state or catalog stays.

## Adding or changing text

All user-facing text goes through `src/i18n.rs`, with both languages at the point of use:

```rust
use crate::i18n::t;
widgets::button(ui, t("Installa", "Install"), Btn::Primary);
log(crate::tf!("Ancora {n} in attesa.", "{n} still pending."));
```

`t` is for fixed strings, `tf!` for sentences with values (same arguments for both). The test `nothing_on_screen_stays_italian_when_the_language_is_english` draws every screen in English; if your new screen has Italian-only words, add them to its list. Update `MANUALE.md` and `MANUAL.en.md` when behaviour changes: the in-app guide is built from them.

## Tests

- Add a test for new logic. One focused test is enough; reuse `FakeRunner`, `tmp()` and the `Sandbox` helper.
- Prefer testing through `App::apply` and `brew_calls(&fake)`, which shows exactly which `brew` commands an intent produced.

## Style

- `cargo fmt` (configuration in `rustfmt.toml`, 160 columns).
- Comments explain why, not what. Keep changes small and avoid new dependencies when the standard library is enough.
- Commit messages: imperative, one summary line, details below if needed.

## Reporting bugs

Open an issue with what you did, what you expected and what happened. The **Log** page has an **Export** button: attach the CSV if it does not contain anything private.

Security problems: see [SECURITY.md](SECURITY.md).
