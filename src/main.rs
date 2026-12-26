mod agent;
mod agentlog;
mod app;
mod brew;
mod catalog;
mod category;
mod favicon;
mod i18n;
mod lock;
mod ui;

use crate::i18n::t;
use app::App;
use brew::{BrewRunner, RealRunner, load_state};
use eframe::egui;
use lock::LockingRunner;
use std::sync::Arc;
use std::time::Duration;

/// Frames painted so far; reported every 10 s on stderr when `BREWSHOP_PERF=1` (diagnostic only, off by default).
static REPAINTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The macOS accent colour choice, read once (no polling: a change needs a restart). Absent = multicolor = our blue.
fn read_system_accent() -> Option<i32> {
    let out = std::process::Command::new("/usr/bin/defaults").args(["read", "-g", "AppleAccentColor"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

fn start_perf_report() {
    if std::env::var_os("BREWSHOP_PERF").is_none() {
        return;
    }
    std::thread::spawn(|| {
        let mut last = 0;
        loop {
            std::thread::sleep(Duration::from_secs(10));
            let now = REPAINTS.load(std::sync::atomic::Ordering::Relaxed);
            eprintln!("perf: {} repaint negli ultimi 10 s ({} totali)", now - last, now);
            last = now;
        }
    });
}

impl eframe::App for App {
    /// Runs even while the window is minimized or covered (when a worker wakes the UI): records finished work, no UI.
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        REPAINTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.pump();
        self.focus_changed(ctx.input(|i| i.focused));
        self.poll_if_due();
        // workers wake the UI themselves (see `wake_channel`); the only timer is the time left to the next state poll
        if let Some(d) = self.poll_delay() {
            ctx.request_repaint_after(d);
        }
        // closing the window would leave brew running with nobody watching: ask first (answer in the Activity drawer)
        if self.busy && !self.quit && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            (self.confirm_quit, self.activity_open) = (true, true);
        }
        let intents = ui::render(self, ui);
        for i in intents {
            self.apply(i);
        }
        if self.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ui::theme::set_pref(&ctx, self.theme_pref);
    }
}

/// Headless mode for the LaunchAgent: refresh brew, notify (as BrewShop) if anything is outdated.
/// `post` shows the notification and says whether macOS accepted it.
fn notify_outdated(runner: &dyn BrewRunner, log: Option<&std::path::Path>, post: &dyn Fn(&str) -> bool) -> Result<(), String> {
    let say = |m: &str| agentlog::log(log, m);
    say(&crate::tf!("avvio --notify (BrewShop {})", "start --notify (BrewShop {})", env!("CARGO_PKG_VERSION")));
    // None: brew failed, or the lock was not obtained in time (the GUI is busy); the reads below do not need it
    say(if runner.output(&["update", "-q"]).is_some() {
        "brew update: ok"
    } else {
        t("brew update: non riuscito o non eseguito (app occupata?)", "brew update: failed or not run (app busy?)")
    });
    let names = match load_state(runner) {
        Ok(mut st) => {
            if !app::flag_path("show_greedy").exists() {
                st.drop_greedy(); // same default as the GUI
            }
            st.drop_ignored(&app::read_ignored());
            // what the updates count in the top bar says: hidden formulae are not announced
            let formulae = app::flag_path("show_formulae").exists();
            let mut v: Vec<String> = st
                .outdated
                .iter()
                .filter(|k| app::is_shown(k.0, formulae))
                .map(|(cask, name)| format!("{}:{name}", if *cask { "cask" } else { "formula" }))
                .collect();
            v.sort();
            v
        }
        Err(e) => {
            say(&crate::tf!("errore: {e}", "error: {e}"));
            return Err(e);
        }
    };
    let n = names.len();
    // the packages of the previous run, next to the log (no log, no memory: tests)
    let seen = log.map(|l| l.with_file_name("notify.last"));
    let send = notify_needed(&names, seen.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).as_deref());
    let sent = send && post(&notify_text(n));
    // a failed notification is not remembered, so the next run tries again
    if let Some(p) = &seen
        && sent == send
    {
        let _ = app::write_atomic(p, &names.join("\n"));
    }
    say(&crate::tf!(
        "fine: {}, notifica {}",
        "end: {}, notification {}",
        notify_text(n),
        match (send, sent) {
            (false, _) => t("non necessaria", "not needed"),
            (true, true) => t("inviata", "sent"),
            (true, false) => t("non riuscita", "failed"),
        }
    ));
    Ok(())
}

/// "3 pacchetti da aggiornare": the notification's text, also logged.
fn notify_text(n: usize) -> String {
    format!("{} {}", ui::browse::count_text(n), t("da aggiornare", "to update"))
}

/// At every run the same "3 pacchetti" would be nagging: notify only when a package is outdated that the last run
/// had not seen (`last`: its packages, one per line); updating some of them announces nothing.
fn notify_needed(names: &[String], last: Option<&str>) -> bool {
    let seen: std::collections::HashSet<&str> = last.unwrap_or("").lines().map(str::trim).collect();
    names.iter().any(|n| !seen.contains(n.as_str()))
}

fn main() -> eframe::Result {
    i18n::init();
    let notify = std::env::args().any(|a| a == "--notify");
    // the background check gives up quickly when the GUI is busy; the GUI waits longer for another BrewShop
    let wait = Duration::from_secs(if notify { 60 } else { 15 * 60 });
    let runner = Arc::new(LockingRunner::new(RealRunner::new(), lock::lock_path(), wait));
    if notify {
        let log = agentlog::log_path();
        // "sent" means macOS accepted it: a notification turned off in System Settings is not reported back
        let post = |text: &str| {
            let _ = mac_notification_sys::set_application("com.jaki.brewshop");
            mac_notification_sys::send_notification("BrewShop", None, text, None)
                .map_err(|e| agentlog::log(log.as_deref(), &crate::tf!("notifica non riuscita: {e}", "notification failed: {e}")))
                .is_ok()
        };
        if let Err(e) = notify_outdated(&*runner, log.as_deref(), &post) {
            // no false "0 updates"; a non-zero exit shows up in `launchctl print`
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    eframe::run_native(
        "BrewShop",
        eframe::NativeOptions {
            // macOS: the content runs under a transparent titlebar, so the traffic lights sit on the top bar and the title is not
            // drawn twice; moving, resizing, full screen and closing stay the native ones
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1180.0, 760.0])
                .with_min_inner_size([720.0, 480.0])
                .with_fullsize_content_view(true)
                .with_titlebar_shown(false)
                .with_title_shown(false)
                // while running, the Dock shows this instead of the bundle's icon.icns (eframe would put its own logo there)
                .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../icon.png")).expect("icon.png is a valid PNG")),
            ..Default::default()
        },
        Box::new(|cc| {
            start_perf_report();
            ui::theme::set_system_accent(read_system_accent());
            ui::theme::install(&cc.egui_ctx, app::read_theme_pref());
            Ok(Box::new(App::new(runner, cc.egui_ctx.clone())))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use app::{Tab, is_shown};
    use brew::{FakeRunner, Msg, State};
    use catalog::{CatalogOutcome, CatalogStatus, Pkg};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::channel;

    #[test]
    fn casks_always_shown_formulae_only_when_enabled() {
        assert!(is_shown(true, false) && is_shown(true, true) && is_shown(false, true));
        assert!(!is_shown(false, false));
    }

    fn bare_app() -> App {
        let (tx, rx) = channel();
        let mut a = App::build(Arc::new(FakeRunner::new(vec![], vec![])), tx, rx, true, app::ThemePref::System);
        a.loading = false;
        a
    }

    fn state_with(name: &str) -> State {
        State { installed: [(false, name.to_string())].into(), ..Default::default() }
    }

    #[test]
    fn failed_state_read_keeps_the_last_good_state_and_reports_the_error() {
        let mut a = bare_app();
        a.apply_state(Ok(state_with("wget")));
        assert!(a.state_error.is_none() && a.installed.len() == 1);
        a.apply_state(Err("brew non risponde".into()));
        assert_eq!(a.installed.len(), 1, "an error must not empty the list");
        assert_eq!(a.state_error.as_deref(), Some("brew non risponde"));
        assert!(a.log.iter().any(|l| l.contains("brew non risponde")));
        a.apply_state(Ok(State::default())); // a really empty installation is valid and clears the error
        assert!(a.installed.is_empty() && a.state_error.is_none());
    }

    #[test]
    fn first_start_with_failing_brew_shows_the_error_not_an_empty_installation() {
        let mut a = bare_app();
        a.apply_state(Err("manca brew".into()));
        assert!(a.installed.is_empty() && a.state_error.is_some());
    }

    #[test]
    fn unlisted_installed_packages_are_added_once() {
        let mut a = bare_app();
        a.catalog.push(Pkg { name: "wget".into(), ..Default::default() });
        a.installed = [(false, "wget".to_string()), (false, "mytool".to_string()), (true, "myapp".to_string())].into();
        a.selected = Some(0); // wget
        a.apply_state(Ok(State {
            installed: a.installed.clone(),
            info: vec![Pkg { name: "mytool".into(), desc: "From a tap".into(), ..Default::default() }],
            ..Default::default()
        }));
        assert_eq!(a.catalog.iter().find(|p| p.name == "mytool").map(|p| p.desc.as_str()), Some("From a tap"), "brew's own details fill tap packages");
        a.add_unlisted();
        a.add_unlisted();
        assert_eq!(a.catalog.len(), 3);
        assert_eq!(a.catalog.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["myapp", "mytool", "wget"], "sorted by name like the catalog");
        assert_eq!(a.selected_pkg().map(|p| p.name.as_str()), Some("wget"), "the selection follows its package");
        a.tab = Tab::Installed;
        assert_eq!(a.visible().len(), 3);
    }

    #[test]
    fn search_matches_cask_display_title() {
        let mut a = bare_app();
        a.catalog.push(Pkg { cask: true, name: "visual-studio-code".into(), title: "Visual Studio Code".into(), ..Default::default() }.with_hay());
        a.query = "studio code".into();
        assert_eq!(a.visible().len(), 1);
        assert_eq!(a.visible_cached().len(), 1);
        a.query = "nope".into();
        assert!(a.visible_cached().is_empty());
        // relevance: exact name, then names starting with the query, then names containing it, then descriptions
        for (name, desc) in [("barcode", ""), ("zcode", ""), ("code", ""), ("code-server", ""), ("editor", "writes code")] {
            a.catalog.push(Pkg { cask: true, name: name.into(), desc: desc.into(), ..Default::default() }.with_hay());
        }
        a.query = "Code".into();
        let names: Vec<_> = a.visible().into_iter().map(|i| a.catalog[i].name.as_str()).collect();
        assert_eq!(names, ["code", "code-server", "visual-studio-code", "barcode", "zcode", "editor"]);
    }

    #[test]
    fn leaves_tab_lists_apps_and_leaf_formulae() {
        let mut a = bare_app();
        a.catalog.push(Pkg { name: "wget".into(), ..Default::default() });
        a.catalog.push(Pkg { name: "openssl@3".into(), ..Default::default() });
        a.catalog.push(Pkg { cask: true, name: "wget".into(), ..Default::default() });
        a.leaves = ["wget".to_string()].into();
        a.installed = [(false, "wget".to_string()), (false, "openssl@3".to_string()), (true, "wget".to_string())].into();
        a.tab = Tab::Leaves;
        assert_eq!(a.visible(), [0, 2], "the dependency is left out");
    }

    fn pkg(cask: bool, name: &str) -> Pkg {
        Pkg { cask, name: name.into(), desc: "d".into(), ..Default::default() }.with_hay()
    }

    #[test]
    fn a_new_catalog_keeps_the_selected_package_even_when_its_index_moves() {
        let mut a = bare_app();
        a.apply_catalog(CatalogOutcome { pkgs: Some(vec![pkg(false, "b"), pkg(true, "c")]), status: CatalogStatus::Cached { age: Duration::ZERO } });
        a.selected = Some(1); // cask "c"
        a.apply_catalog(CatalogOutcome { pkgs: Some(vec![pkg(false, "a"), pkg(false, "b"), pkg(true, "c")]), status: CatalogStatus::Fresh });
        assert_eq!(a.selected.map(|i| a.catalog[i].name.as_str()), Some("c"));
        // a package that disappeared from the catalog just clears the selection
        a.apply_catalog(CatalogOutcome { pkgs: Some(vec![pkg(false, "a")]), status: CatalogStatus::Fresh });
        assert_eq!(a.selected, None);
        assert!(!a.loading);
    }

    #[test]
    fn a_failed_refresh_keeps_the_catalog_and_reports_the_status() {
        let mut a = bare_app();
        a.apply_catalog(CatalogOutcome { pkgs: Some(vec![pkg(false, "a"), pkg(false, "b")]), status: CatalogStatus::Fresh });
        assert!(a.has_catalog());
        a.loading = true;
        a.apply_catalog(CatalogOutcome { pkgs: None, status: CatalogStatus::Stale { age: Duration::from_secs(90000), error: "offline".into() } });
        assert_eq!(a.catalog.len(), 2);
        assert!(a.has_catalog() && !a.loading);
        assert!(matches!(a.catalog_status, Some(CatalogStatus::Stale { .. })));
    }

    #[test]
    fn with_no_catalog_at_all_installed_packages_still_show_up() {
        let mut a = bare_app();
        a.installed = [(false, "wget".to_string())].into();
        a.apply_catalog(CatalogOutcome { pkgs: None, status: CatalogStatus::Unavailable { error: "offline".into() } });
        assert!(!a.has_catalog());
        assert_eq!(a.catalog.len(), 1);
        a.tab = Tab::Installed;
        assert_eq!(a.visible().len(), 1);
    }

    #[test]
    fn the_reload_button_does_not_touch_the_cache() {
        let src = include_str!("main.rs");
        let prod = &src[..src.find("#[cfg(test)]").unwrap()];
        assert!(!prod.contains("remove_file(format!") && !prod.contains("Library/Caches/brewshop"), "cache handling lives in catalog.rs");
    }

    /// Rendering code only emits intents: it must never spawn processes, call Homebrew or touch the filesystem itself.
    #[test]
    fn ui_sources_cannot_reach_homebrew_or_the_filesystem() {
        let files = [
            include_str!("ui/mod.rs"),
            include_str!("ui/browse.rs"),
            include_str!("ui/detail.rs"),
            include_str!("ui/services.rs"),
            include_str!("ui/settings.rs"),
            include_str!("ui/navbar.rs"),
            include_str!("ui/activity.rs"),
            include_str!("ui/help.rs"),
            include_str!("ui/log.rs"),
            include_str!("ui/widgets.rs"),
            include_str!("ui/theme.rs"),
            include_str!("ui/icons.rs"),
        ];
        for f in files {
            let prod = &f[..f.find("#[cfg(test)]").unwrap_or(f.len())];
            for banned in
                ["Command::new", "spawn_brew", "spawn_catalog", "spawn_state", "action_args", "services_args", "std::fs", "remove_dir", "ureq", "std::net"]
            {
                assert!(!prod.contains(banned), "ui code must not use {banned}");
            }
        }
    }

    /// The maintenance buttons run exactly the commands the old settings window ran.
    #[test]
    fn maintenance_commands_are_unchanged() {
        let m = ui::settings::maintenance_commands("/Users/x");
        assert_eq!(m[0].2, ["doctor"]);
        assert_eq!(m[1].2, ["cleanup"]);
        assert_eq!(m[2].2, ["autoremove"]);
        assert_eq!(m[3].2, ["bundle", "dump", "--file=/Users/x/Desktop/Brewfile"]);
    }

    /// The LaunchAgent path: explicit `update -q` first, then read-only state calls, never a mutation.
    #[test]
    fn notify_updates_metadata_then_only_reads() {
        let fake = FakeRunner::new(vec![], vec![]);
        assert!(notify_outdated(&fake, None, &no_post).is_err(), "unreadable state is an error, not 0 updates");
        let calls = fake.calls();
        assert_eq!(calls[0], ["update", "-q"]);
        assert!(calls.len() > 1);
        assert!(calls[1..].iter().all(|c| matches!(c[0].as_str(), "list" | "leaves" | "outdated" | "services" | "info" | "tap")), "{calls:?}");
        assert!(calls.iter().all(|c| brew::auto_update_policy(c) == brew::AutoUpdate::Suppress || c[0] == "update"));
    }

    /// Blocks inside `run` until released: a GUI upgrade in progress.
    struct Gate {
        entered: std::sync::mpsc::Sender<()>,
        release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    }
    impl BrewRunner for Gate {
        fn run(&self, _: &[String], _: &mut dyn FnMut(String)) -> bool {
            self.entered.send(()).unwrap();
            self.release.lock().unwrap().recv().is_ok()
        }
        fn output(&self, _: &[&str]) -> Option<Vec<u8>> {
            None
        }
    }

    #[test]
    fn notify_skips_update_while_the_gui_works_then_runs_it() {
        let path = std::env::temp_dir().join(format!("brewshop-notify-{}/brew.lock", std::process::id()));
        let (entered_tx, entered) = channel();
        let (release, release_rx) = channel();
        let gui = Arc::new(LockingRunner::new(Gate { entered: entered_tx, release: std::sync::Mutex::new(release_rx) }, path.clone(), Duration::from_secs(30)));
        let g = gui.clone();
        let t = std::thread::spawn(move || g.run(&["upgrade".to_string()], &mut |_| {}));
        entered.recv_timeout(Duration::from_secs(5)).unwrap();

        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let agent = LockingRunner::new(fake.clone(), path.clone(), Duration::from_millis(400));
        let _ = notify_outdated(&agent, None, &no_post); // `update -q` times out, the reads still go through
        let calls = fake.calls();
        assert!(!calls.iter().any(|c| c[0] == "update"), "{calls:?}");
        assert!(calls.iter().any(|c| c[0] == "outdated"));

        release.send(()).unwrap();
        assert!(t.join().unwrap());
        let _ = notify_outdated(&agent, None, &no_post);
        assert!(fake.calls().iter().any(|c| c == &["update", "-q"]));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn run_goes_through_the_injected_runner_only() {
        let mut a = bare_app();
        a.run(vec!["upgrade".into()]);
        assert!(a.busy);
        // wait for the worker: Done arrives after the single command
        loop {
            if let Msg::Done = a.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                break;
            }
        }
    }

    const NO_UPDATES: [(&str, &str); 6] = [
        ("update -q", ""),
        ("list --formula --versions", "secret-tool\n"),
        ("list --cask --versions", ""),
        ("leaves", ""),
        ("list --pinned", ""),
        ("outdated --json=v2", r#"{"formulae":[],"casks":[]}"#),
    ];

    #[test]
    fn the_notification_speaks_of_one_package_in_the_singular() {
        assert_eq!(notify_text(3), "3 pacchetti da aggiornare");
        assert_eq!(notify_text(1), "1 pacchetto da aggiornare", "singular");
        i18n::set_en(true);
        let (one, many) = (notify_text(1), notify_text(1200));
        i18n::set_en(false);
        assert_eq!((one.as_str(), many.as_str()), ("1 package to update", "1,200 packages to update"), "singular");
    }

    #[test]
    fn only_a_package_not_seen_last_time_is_notified() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let last = Some("cask:firefox\nformula:wget");
        assert!(notify_needed(&v(&["cask:firefox"]), None), "first run");
        assert!(!notify_needed(&v(&["cask:firefox", "formula:wget"]), last), "same packages");
        assert!(!notify_needed(&v(&["cask:firefox"]), last), "one was updated, nothing new");
        assert!(notify_needed(&v(&["cask:chrome", "cask:firefox"]), Some("cask:firefox\ncask:slack")), "same count, a new one");
        assert!(notify_needed(&v(&["formula:firefox"]), last), "a formula is not the cask of the same name");
        assert!(!notify_needed(&[], None) && !notify_needed(&[], last), "nothing to update");
        assert!(notify_needed(&v(&["cask:firefox"]), Some("3")), "the old count format counts as nothing seen");
        assert!(!notify_needed(&v(&["cask:firefox"]), Some("  cask:firefox  \r\n\n")), "stray blanks");
    }

    /// Tests never show a real notification.
    fn no_post(text: &str) -> bool {
        panic!("unexpected notification: {text}")
    }

    /// The memory of the previous run, through notify.last: a package is announced once, a failed notification
    /// is retried, a new package is announced even if the count stays the same.
    #[test]
    fn each_outdated_package_is_announced_once() {
        let d = std::env::temp_dir().join(format!("brewshop-notify-memory-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let log = d.join("notify.log");
        let with = |outdated: &'static str| {
            let mut o: Vec<_> = NO_UPDATES.iter().filter(|(k, _)| *k != "outdated --json=v2").copied().collect();
            o.push(("outdated --json=v2", outdated));
            FakeRunner::new(vec![], o)
        };
        let firefox = r#"{"formulae":[],"casks":[{"name":"firefox","installed_versions":"1","current_version":"2"}]}"#;
        let chrome = r#"{"formulae":[],"casks":[{"name":"chrome","installed_versions":"1","current_version":"2"}]}"#;
        let posted = std::cell::RefCell::new(vec![]);
        let run = |out: &'static str, ok: bool| {
            notify_outdated(&with(out), Some(&log), &|t: &str| {
                posted.borrow_mut().push(t.to_string());
                ok
            })
            .unwrap();
            posted.borrow_mut().drain(..).count()
        };
        assert_eq!(run(firefox, false), 1, "first sight");
        assert_eq!(run(firefox, true), 1, "the failed one is tried again");
        assert_eq!(run(firefox, true), 0, "already announced");
        assert_eq!(run(chrome, true), 1, "same count, another package");
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("notifica non riuscita") && text.contains("notifica inviata") && text.contains("non necessaria"), "{text}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn notify_logs_outcomes_only() {
        let d = std::env::temp_dir().join(format!("brewshop-notify-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let log = d.join("notify.log");
        notify_outdated(&FakeRunner::new(vec![], NO_UPDATES.to_vec()), Some(&log), &no_post).unwrap();
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("avvio --notify") && text.contains("brew update: ok") && text.contains("fine: 0 pacchetti"), "{text}");
        assert!(!text.contains("secret-tool"), "package names are not logged");
        // unreadable state: the error reaches the log and the caller
        let e = notify_outdated(&FakeRunner::new(vec![], vec![]), Some(&log), &no_post).unwrap_err();
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("brew update: non riuscito") && text.contains(&format!("errore: {e}")), "{text}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// The agent plist that install.sh writes: valid, same label/arguments, and the 6 h interval is unchanged.
    #[test]
    fn install_script_plist_is_valid_and_keeps_the_schedule() {
        let sh = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh")).unwrap();
        let start = sh.find("cat > \"$STAGE/agent.plist\" <<PLIST\n").unwrap();
        let body = &sh[start..][sh[start..].find('\n').unwrap() + 1..];
        let plist = body[..body.find("\nPLIST").unwrap()]
            .replace("$APP", "/Applications/BrewShop.app")
            .replace("$LABEL", "com.jaki.brewshop.notify")
            .replace("$INTERVAL", "21600");
        let d = std::env::temp_dir().join(format!("brewshop-plist-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("agent.plist");
        std::fs::write(&f, &plist).unwrap();
        let plutil = |args: &[&str]| std::process::Command::new("plutil").args(args).arg(&f).output().unwrap();
        assert!(plutil(&["-lint"]).status.success(), "plutil -lint");
        let get = |key: &str| String::from_utf8(plutil(&["-extract", key, "raw", "-o", "-"]).stdout).unwrap().trim().to_string();
        assert_eq!((get("Label").as_str(), get("StartInterval").as_str(), get("RunAtLoad").as_str()), ("com.jaki.brewshop.notify", "21600", "true"));
        assert_eq!(
            (get("ProgramArguments.0").as_str(), get("ProgramArguments.1").as_str()),
            ("/Applications/BrewShop.app/Contents/MacOS/brewshop", "--notify")
        );
        // only the keys we know about: no surprise redirects or environment
        let keys = String::from_utf8(plutil(&["-convert", "json", "-o", "-"]).stdout).unwrap();
        let v: serde_json::Value = serde_json::from_str(&keys).unwrap();
        let mut names: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        names.sort();
        assert_eq!(names, ["Label", "ProgramArguments", "RunAtLoad", "StartInterval"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    // ---- install.sh, run only inside a throwaway HOME with stubbed cargo/codesign/launchctl ----

    const LABEL: &str = "com.jaki.brewshop.notify";
    type Tree = std::collections::BTreeMap<String, Vec<u8>>;

    struct Sandbox {
        root: PathBuf,
    }

    impl Sandbox {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!("brewshop-install-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            for d in ["repo", "home/Applications", "home/Library/LaunchAgents", "bin", "state"] {
                std::fs::create_dir_all(root.join(d)).unwrap();
            }
            let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
            std::fs::copy(repo.join("install.sh"), root.join("repo/install.sh")).unwrap();
            std::fs::write(root.join("repo/icon.icns"), "ICON").unwrap();
            let stubs = [
                (
                    "cargo",
                    "[ \"$MODE\" = fail_cargo ] && exit 1\nmkdir -p target/release && printf NEWBIN > target/release/brewshop && chmod +x target/release/brewshop\n",
                ),
                (
                    "codesign",
                    "case \"$1\" in\n--force) printf %s \"$4\" > \"$STATE_DIR/signid\"; [ \"$MODE\" = fail_sign ] && exit 1; printf SIG >> \"$5/Contents/MacOS/brewshop\"; exit 0;;\n--verify) case \"$*\" in *BrewShop-backup-*) [ \"$MODE\" = fail_backup ] && exit 1;; esac; exit 0;;\nesac\n",
                ),
                (
                    "launchctl",
                    "echo \"$*\" >> \"$STATE_DIR/calls\"\ncase \"$1\" in\nprint) [ -e \"$STATE_DIR/loaded\" ];;\nbootout) rm -f \"$STATE_DIR/loaded\";;\nbootstrap) if [ \"$MODE\" = fail_bootstrap ] && [ ! -e \"$STATE_DIR/failed_once\" ]; then touch \"$STATE_DIR/failed_once\"; exit 5; fi; touch \"$STATE_DIR/loaded\";;\nesac\n",
                ),
            ];
            for (name, body) in stubs {
                let f = root.join("bin").join(name);
                std::fs::write(&f, format!("#!/bin/sh\n{body}")).unwrap();
                std::fs::set_permissions(&f, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            }
            Self { root }
        }

        fn cmd(&self, mode: &str, prog: &str) -> std::process::Command {
            let mut c = std::process::Command::new(prog);
            c.current_dir(self.root.join("repo"))
                .env("HOME", self.root.join("home"))
                .env("PATH", format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", self.root.join("bin").display()))
                .env("MODE", mode)
                .env("STATE_DIR", self.root.join("state"))
                // the signing identity must come from the sandbox only, not from this clone (a git hook sets GIT_DIR)
                .env_remove("BREWSHOP_SIGN_ID")
                .env_remove("GIT_DIR")
                .env_remove("GIT_CONFIG_GLOBAL")
                .env_remove("XDG_CONFIG_HOME")
                // never the real /Applications: every sandbox command gets its own
                .env("BREWSHOP_APPS_DIR", self.home("Applications"));
            c
        }

        /// Runs the copied install.sh; first proves the stubs shadow the real tools (the real launchctl must never run).
        fn install(&self, mode: &str) -> std::process::Output {
            self.install_in(mode, &self.home("Applications"))
        }
        fn install_in(&self, mode: &str, apps: &Path) -> std::process::Output {
            let out = self.cmd(mode, "sh").args(["-c", "command -v cargo codesign launchctl"]).output().unwrap();
            let found = String::from_utf8(out.stdout).unwrap();
            assert!(found.lines().count() == 3 && found.lines().all(|l| l.starts_with(self.root.join("bin").to_str().unwrap())), "stubs must win: {found}");
            self.cmd(mode, "sh").env("BREWSHOP_APPS_DIR", apps).arg("install.sh").output().unwrap()
        }

        fn home(&self, p: &str) -> PathBuf {
            self.root.join("home").join(p)
        }
        fn app(&self) -> PathBuf {
            self.home("Applications/BrewShop.app")
        }
        fn agent(&self) -> PathBuf {
            self.home(&format!("Library/LaunchAgents/{LABEL}.plist"))
        }

        /// A previous install: an app with a marker binary, an agent plist, optionally loaded in (fake) launchd.
        fn seed_old(&self, loaded: bool) {
            std::fs::create_dir_all(self.app().join("Contents/MacOS")).unwrap();
            std::fs::write(self.app().join("Contents/MacOS/brewshop"), "OLDBIN").unwrap();
            std::fs::write(self.app().join("Contents/Info.plist"), "OLDINFO").unwrap();
            std::fs::write(self.agent(), "OLDPLIST").unwrap();
            if loaded {
                std::fs::write(self.root.join("state/loaded"), "").unwrap();
            }
        }

        fn tree(dir: &Path) -> Tree {
            fn walk(base: &Path, d: &Path, out: &mut Tree) {
                for e in std::fs::read_dir(d).unwrap().flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        walk(base, &p, out);
                    } else {
                        out.insert(p.strip_prefix(base).unwrap().display().to_string(), std::fs::read(&p).unwrap());
                    }
                }
            }
            let mut out = Tree::new();
            walk(dir, dir, &mut out);
            out
        }

        fn calls(&self) -> Vec<String> {
            std::fs::read_to_string(self.root.join("state/calls")).unwrap_or_default().lines().map(|l| l.split(' ').next().unwrap().to_string()).collect()
        }
        fn loaded(&self) -> bool {
            self.root.join("state/loaded").exists()
        }
        fn entries(&self, dir: &str) -> Vec<String> {
            let mut v: Vec<_> = std::fs::read_dir(self.home(dir)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        }
        fn backups(&self) -> Vec<String> {
            self.entries("").into_iter().filter(|n| n.starts_with("BrewShop-backup-")).collect()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// Nothing at all was touched: same app tree, same plist, no leftovers, launchctl never asked to unload/load.
    fn assert_untouched(sb: &Sandbox, old_app: &Tree) {
        assert_eq!(&Sandbox::tree(&sb.app()), old_app);
        assert_eq!(std::fs::read(sb.agent()).unwrap(), b"OLDPLIST");
        assert_eq!(sb.entries("Applications"), ["BrewShop.app"], "no staging or .old left");
        assert_eq!(sb.entries("Library/LaunchAgents"), [format!("{LABEL}.plist")]);
        assert!(!sb.calls().iter().any(|c| c == "bootout" || c == "bootstrap"), "{:?}", sb.calls());
    }

    #[test]
    fn install_replaces_the_app_after_a_verified_backup() {
        let sb = Sandbox::new("ok");
        sb.seed_old(true);
        let old = Sandbox::tree(&sb.app());
        let out = sb.install("ok");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(std::fs::read(sb.app().join("Contents/MacOS/brewshop")).unwrap(), b"NEWBINSIG", "signed binary installed");
        assert!(sb.app().join("Contents/Resources/askpass.sh").exists() && sb.app().join("Contents/Info.plist").exists());
        let plist = std::fs::read_to_string(sb.agent()).unwrap();
        assert!(plist.contains("<integer>21600</integer>") && plist.contains(&format!("{}/Contents/MacOS/brewshop", sb.app().display())), "{plist}");
        assert_eq!(sb.calls(), ["print", "bootout", "bootstrap", "print"]);
        assert!(sb.loaded());
        let b = sb.backups();
        assert_eq!(b.len(), 1, "{b:?}");
        assert_eq!(Sandbox::tree(&sb.home(&format!("{}/BrewShop.app", b[0]))), old, "backup is the old app, byte for byte");
        assert_eq!(std::fs::read(sb.home(&format!("{}/{LABEL}.plist", b[0]))).unwrap(), b"OLDPLIST");
        assert_eq!(sb.entries("Applications"), ["BrewShop.app"], "no staging or .old left");
    }

    /// macOS ties Full Disk Access to the signature: ad-hoc changes at every build, a certificate does not.
    #[test]
    fn install_signs_with_the_configured_identity_and_ad_hoc_without_one() {
        let sb = Sandbox::new("signid");
        let used = |env: Option<&str>| {
            let mut c = sb.cmd("ok", "sh");
            // bundle only: signs the same way, without two installs colliding on the backup name
            c.env("BREWSHOP_BUNDLE_ONLY", sb.root.join("dist"));
            if let Some(v) = env {
                c.env("BREWSHOP_SIGN_ID", v);
            }
            let out = c.arg("install.sh").output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            std::fs::read_to_string(sb.root.join("state/signid")).unwrap()
        };
        assert_eq!(used(None), "-");
        assert_eq!(used(Some("")), "-");
        std::fs::write(sb.home(".gitconfig"), "[brewshop]\n\tsignid = My Cert (ABC)\n").unwrap();
        assert_eq!(used(None), "My Cert (ABC)");
        assert_eq!(used(Some("OTHER")), "OTHER", "the variable wins over git config");
    }

    /// What the release workflow uses: a signed bundle in a folder, nothing installed, launchd never called.
    #[test]
    fn bundle_only_builds_the_app_without_installing_anything() {
        let sb = Sandbox::new("bundle");
        std::fs::write(sb.root.join("repo/Cargo.toml"), "[package]\nname = \"brewshop\"\nversion = \"9.8.7\"\n").unwrap();
        let prebuilt = sb.root.join("prebuilt");
        std::fs::write(&prebuilt, "UNIVERSAL").unwrap();
        std::fs::set_permissions(&prebuilt, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let out_dir = sb.root.join("dist");
        let out = sb.cmd("fail_cargo", "sh").env("BREWSHOP_BUNDLE_ONLY", &out_dir).env("BREWSHOP_BIN", &prebuilt).arg("install.sh").output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let app = out_dir.join("BrewShop.app");
        assert_eq!(std::fs::read(app.join("Contents/MacOS/brewshop")).unwrap(), b"UNIVERSALSIG", "the given binary, signed; cargo was not needed");
        let info = std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
        assert!(
            info.contains("<key>CFBundleShortVersionString</key><string>9.8.7</string>") && info.contains("<key>CFBundleVersion</key><string>9.8.7</string>")
        );
        assert!(app.join("Contents/Resources/askpass.sh").exists());
        assert_eq!(std::fs::read_dir(&out_dir).unwrap().count(), 1, "no staging left");
        assert!(!sb.app().exists() && !sb.agent().exists() && sb.calls().is_empty() && sb.backups().is_empty());
    }

    /// A reinstall keeps what Settings chose: the background check off stays off, a custom interval stays.
    #[test]
    fn install_keeps_the_background_check_as_set_in_the_settings() {
        let off = Sandbox::new("agent-off");
        off.seed_old(false);
        std::fs::remove_file(off.agent()).unwrap(); // turned off in Settings: `agent::set(None)` deletes the plist
        let out = off.install("ok");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(off.app().join("Contents/MacOS/brewshop").exists());
        assert!(!off.agent().exists() && !off.loaded() && !off.calls().iter().any(|c| c == "bootstrap"), "background check turned back on");

        let hourly = Sandbox::new("agent-1h");
        hourly.seed_old(true);
        std::fs::write(hourly.agent(), agent::plist("/x/brewshop", 3600)).unwrap();
        let out = hourly.install("ok");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let plist = std::fs::read_to_string(hourly.agent()).unwrap();
        assert!(plist.contains("<integer>3600</integer>") && hourly.loaded(), "background check interval reset: {plist}");
    }

    #[test]
    fn first_install_needs_no_backup() {
        let sb = Sandbox::new("first");
        let out = sb.install("ok");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(sb.backups().is_empty() && sb.app().exists() && sb.agent().exists() && sb.loaded());
    }

    #[test]
    fn signing_cargo_or_backup_failures_leave_the_existing_install_untouched() {
        for mode in ["fail_sign", "fail_cargo", "fail_backup"] {
            let sb = Sandbox::new(mode);
            sb.seed_old(true);
            let old = Sandbox::tree(&sb.app());
            let out = sb.install(mode);
            assert!(!out.status.success(), "{mode}");
            assert_untouched(&sb, &old);
            assert!(sb.loaded(), "{mode}: the agent is still loaded");
        }
    }

    #[test]
    fn failed_bootstrap_restores_app_and_agent() {
        let sb = Sandbox::new("boot");
        sb.seed_old(true);
        let old = Sandbox::tree(&sb.app());
        let out = sb.install("fail_bootstrap");
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("installazione annullata"), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(Sandbox::tree(&sb.app()), old, "previous app back, byte for byte");
        assert_eq!(std::fs::read(sb.agent()).unwrap(), b"OLDPLIST");
        assert_eq!(sb.entries("Applications"), ["BrewShop.app"]);
        assert_eq!(sb.entries("Library/LaunchAgents"), [format!("{LABEL}.plist")]);
        assert!(sb.loaded(), "the previous agent is loaded again");
        assert_eq!(sb.calls(), ["print", "bootout", "bootstrap", "bootout", "bootstrap"]);
        assert_eq!(sb.backups().len(), 1, "the backup is kept");
    }

    #[test]
    fn failed_bootstrap_on_first_install_leaves_nothing_behind() {
        let sb = Sandbox::new("bootfirst");
        let out = sb.install("fail_bootstrap");
        assert!(!out.status.success());
        assert!(!sb.app().exists() && !sb.agent().exists() && !sb.loaded());
        assert!(sb.entries("Applications").is_empty() && sb.entries("Library/LaunchAgents").is_empty());
    }

    /// Kills and reaps the stand-in "running app" even if an assertion fails first.
    struct KillOnDrop(std::process::Child);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn install_refuses_while_the_app_is_running() {
        let sb = Sandbox::new("running");
        sb.seed_old(true);
        let bin = sb.app().join("Contents/MacOS/brewshop");
        // a bounded stand-in whose command line contains the bundle path (about 30 s at most)
        std::fs::write(&bin, "#!/bin/sh\nn=0; while [ $n -lt 30 ]; do sleep 1; n=$((n+1)); done\n").unwrap();
        std::fs::set_permissions(&bin, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let _running = KillOnDrop(std::process::Command::new(&bin).spawn().unwrap());
        std::thread::sleep(Duration::from_millis(300));
        let old = Sandbox::tree(&sb.app());
        let out = sb.install("ok");
        assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("in esecuzione"), "{}", String::from_utf8_lossy(&out.stderr));
        assert_untouched(&sb, &old);
    }

    /// The background check runs for a few seconds every 15 min: the install waits for it to end instead of failing.
    #[test]
    fn install_waits_for_a_background_check_to_finish() {
        let sb = Sandbox::new("notify");
        sb.seed_old(true);
        let bin = sb.app().join("Contents/MacOS/brewshop");
        std::fs::write(&bin, "#!/bin/sh\nsleep 2\n").unwrap();
        std::fs::set_permissions(&bin, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let _check = KillOnDrop(std::process::Command::new(&bin).arg("--notify").spawn().unwrap());
        std::thread::sleep(Duration::from_millis(300));
        let start = std::time::Instant::now();
        let out = sb.install("ok");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(start.elapsed() >= Duration::from_secs(1), "it waited for the check");
        assert_eq!(std::fs::read(sb.app().join("Contents/MacOS/brewshop")).unwrap(), b"NEWBINSIG");
    }

    /// Upgrading from an install in ~/Applications: one copy left, in the apps folder; a failed install keeps the old one.
    #[test]
    fn install_moves_a_legacy_copy_to_the_apps_folder() {
        for (mode, ok) in [("ok", true), ("fail_bootstrap", false)] {
            let sb = Sandbox::new(&format!("legacy-{mode}"));
            sb.seed_old(true);
            let apps = sb.root.join("apps");
            let out = sb.install_in(mode, &apps);
            assert_eq!(out.status.success(), ok, "{mode}: {}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(sb.app().exists(), !ok, "{mode}: legacy copy removed only on success");
            if ok {
                assert!(apps.join("BrewShop.app/Contents/MacOS/brewshop").exists());
                let plist = std::fs::read_to_string(sb.agent()).unwrap();
                assert!(plist.contains(&format!("{}/BrewShop.app/Contents/MacOS/brewshop", apps.display())), "{plist}");
                assert!(String::from_utf8_lossy(&out.stdout).contains("Rimossa la copia doppia"));
            }
        }
    }

    #[test]
    fn install_script_has_valid_syntax() {
        let sh = concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh");
        assert!(std::process::Command::new("sh").args(["-n", sh]).status().unwrap().success());
        let text = std::fs::read_to_string(sh).unwrap();
        assert!(!text.contains("| tail"), "errors must not be masked");
        assert!(text.contains("set -eu"));
    }
}
