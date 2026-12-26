//! Application state and logic (no drawing): what is selected, what is installed, which Homebrew call an intent triggers.
use crate::brew::BrewRunner;
use crate::brew::{
    Key, Msg, State, action_args, fda_probes, full_disk_access, services_args, spawn_brew, spawn_catalog, spawn_probe, spawn_refresh, spawn_state, spawn_uses,
    tap_args, upgrade_args,
};
use crate::catalog::{CatalogOutcome, CatalogStatus, Pkg, Risk};
use crate::category::Category;
use crate::i18n::t;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

type VisKey = (String, Tab, Kind, bool, bool, Option<Category>, bool);

/// A titled group of cards. `total` counts the packages in it, `items` the ones shown.
#[derive(Debug, PartialEq)]
pub(crate) struct Shelf {
    pub(crate) kind: ShelfKind,
    pub(crate) total: usize,
    pub(crate) items: Vec<usize>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum ShelfKind {
    /// Installed packages that are unsafe or whose app is gone.
    Review,
    Category(Category),
}

pub(crate) struct VisCache {
    key: VisKey,
    vis: Rc<Vec<usize>>,
    /// Empty when the page is a flat grid or list.
    pub(crate) shelves: Rc<Vec<Shelf>>,
    /// Installed packages worth a look, for the home page's warning.
    pub(crate) review: usize,
    /// How many shown packages are `is_mine`.
    pub(crate) mine: usize,
}

/// Sidebar entries. `Installed` also covers the "installed by you" chip (`Tab::Leaves`).
#[derive(PartialEq, Clone, Copy, Debug)]
pub(crate) enum Section {
    Browse,
    Installed,
    Updates,
    Services,
    Log,
    Settings,
    Help,
}

/// Formula/cask filter chip.
#[derive(PartialEq, Clone, Copy, Debug)]
pub(crate) enum Kind {
    All,
    Casks,
    Formulae,
}

#[derive(PartialEq, Clone, Copy, Debug)]
pub(crate) enum ThemePref {
    System,
    Light,
    Dark,
}

impl ThemePref {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
    pub(crate) fn parse(s: &str) -> Self {
        match s.trim() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

fn theme_path() -> std::path::PathBuf {
    flag_path("theme")
}

pub(crate) fn read_theme_pref() -> ThemePref {
    read_theme(&theme_path())
}

pub(crate) fn read_theme(path: &std::path::Path) -> ThemePref {
    std::fs::read_to_string(path).map(|s| ThemePref::parse(&s)).unwrap_or(ThemePref::System)
}

/// `System` = no file. Errors are ignored like the other settings: the preference just isn't remembered.
pub(crate) fn write_theme(path: &std::path::Path, pref: ThemePref) {
    if pref == ThemePref::System {
        let _ = std::fs::remove_file(path);
    } else {
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(path, pref.as_str());
    }
}

pub(crate) fn flag_path(name: &str) -> std::path::PathBuf {
    crate::brew::home().join("Library/Application Support/BrewShop").join(name)
}

/// A boolean setting stored as a marker file (present = on); errors are ignored.
fn write_flag(name: &str, on: bool) {
    let p = flag_path(name);
    if on {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&p, "");
    } else {
        let _ = std::fs::remove_file(&p);
    }
}

/// Write next to `path`, then rename over it: a full disk or a crash leaves the old file, never an empty one.
pub(crate) fn write_atomic(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path)
}

/// Favourites file: one `c:name` (cask) or `f:name` (formula) per line.
fn favorites_path() -> std::path::PathBuf {
    flag_path("favorites")
}

fn parse_favorites(s: &str) -> HashSet<Key> {
    s.lines().filter_map(|l| l.split_once(':').filter(|(t, n)| matches!(*t, "c" | "f") && !n.is_empty()).map(|(t, n)| (t == "c", n.to_string()))).collect()
}

fn write_favorites(f: &HashSet<Key>) {
    let mut lines: Vec<String> = f.iter().map(|(c, n)| format!("{}:{n}", if *c { "c" } else { "f" })).collect();
    lines.sort();
    let _ = write_atomic(&favorites_path(), &lines.join("\n"));
}

/// Ignored updates file: `c:name version` per line (the version that was available when the user ignored it).
fn parse_ignored(s: &str) -> std::collections::HashMap<Key, String> {
    s.lines()
        .filter_map(|l| {
            let (key, ver) = l.split_once(' ').unwrap_or((l, ""));
            Some((parse_favorites(key).into_iter().next()?, ver.to_string()))
        })
        .collect()
}

pub(crate) fn read_ignored() -> std::collections::HashMap<Key, String> {
    std::fs::read_to_string(flag_path("ignored")).map(|s| parse_ignored(&s)).unwrap_or_default()
}

fn write_ignored(m: &std::collections::HashMap<Key, String>) {
    let mut lines: Vec<String> = m.iter().map(|((c, n), v)| format!("{}:{n} {v}", if *c { "c" } else { "f" })).collect();
    lines.sort();
    let _ = write_atomic(&flag_path("ignored"), &lines.join("\n"));
}

/// What the central area shows when there is no list to show (or the list itself).
#[derive(PartialEq, Debug)]
pub(crate) enum Content {
    Loading,
    NoMatches,
    NothingInstalled,
    AllUpToDate,
    CheckingUpdates, // no updates known yet, but `brew update` is still running: "up to date" would be a guess
    NoServices,
    EmptyCatalog,
    List,
}

/// Everything the UI can ask for. Rendering only reads the `App` and returns these; `App::apply` is the single place that
/// mutates state or starts a Homebrew call, always through `action_args` / `services_args`.
#[derive(Debug, Clone)]
pub(crate) enum Intent {
    Section(Section),
    SetTab(Tab),
    SetKind(Kind),
    Search(String),
    /// Interface language: English or Italian.
    SetLang(bool),
    /// Background check: `Some(seconds between checks)` turns it on, `None` off.
    SetAgent(Option<u32>),
    /// Tick or untick one row of Aggiornamenti.
    ToggleUpdate(usize),
    UpgradeSelected,
    /// Hide this update until a newer version comes out.
    IgnoreUpdate(usize),
    Unignore(Key),
    TapInput(String),
    AddTap,
    ArmUntap(String),
    Untap(String),
    Select(usize),
    SelectDep(String),
    SelectService(String),
    Move(i32),
    Back,
    Action(&'static str),
    Arm(Key, bool),
    Disarm,
    ServiceAction(&'static str, String),
    UpgradeAll,
    Reload,
    RetryCatalog,
    RetryState,
    OpenFdaSettings,
    DismissNetwork,
    RetryLast,
    ConfirmUpgradeAll,
    CancelUpgradeAll,
    ToggleFormulae(bool),
    SetTheme(ThemePref),
    SetCompact(bool),
    SetSortDesc(bool),
    ToggleFavorite(usize),
    SetFavOnly(bool),
    /// Open one category of Scopri, or go back to all of them.
    SetCategory(Option<Category>),
    /// Upgrade one listed package without opening it.
    Upgrade(usize),
    /// Install one listed package without opening it.
    Install(usize),
    /// Launch an installed app.
    Open(usize),
    /// A visible package's icon is not loaded yet.
    WantIcon(String),
    SetShowDesc(bool),
    SetShowGreedy(bool),
    SetShowIcons(bool),
    Maintenance(Vec<String>),
    ToggleActivity,
    ClearLog,
    CopyLog,
    ExportLog,
    /// Stop the running Homebrew command.
    Cancel,
    QuitAnyway,
    StayOpen,
    RestartService(String),
    SkipRestart(String),
    IgnoreOffline,
}

/// Lines kept in the session history; the oldest are dropped first.
const HISTORY_MAX: usize = 5000;

/// How well a package answers a (lowercase) search: exact name, name starting with it, name containing it, description only.
fn search_rank(p: &Pkg, q: &str) -> u8 {
    let (name, title) = (p.name.as_str(), p.title.to_lowercase());
    if name == q || title == q {
        0
    } else if name.starts_with(q) || title.starts_with(q) {
        1
    } else if name.contains(q) || title.contains(q) {
        2
    } else {
        3
    }
}

pub(crate) fn is_shown(cask: bool, show_formulae: bool) -> bool {
    cask || show_formulae
}

#[derive(PartialEq, Clone, Copy, Debug)]
pub(crate) enum Tab {
    Browse,
    Installed,
    Updates,
    Leaves,
    Services,
}

pub(crate) struct App {
    pub(crate) runner: Arc<dyn BrewRunner>,
    pub(crate) tx: Sender<Msg>,
    pub(crate) rx: Receiver<Msg>,
    pub(crate) catalog: Vec<Pkg>,
    pub(crate) installed: HashSet<Key>,
    pub(crate) outdated: HashSet<Key>,
    pub(crate) outdated_ver: std::collections::HashMap<Key, (String, String)>,
    pub(crate) greedy: HashSet<Key>, // outdated apps that update themselves: upgraded by "Aggiorna tutto" only after a confirmation
    pub(crate) missing: HashSet<Key>, // casks whose app was deleted or moved by hand: listed, but they can't be upgraded
    pub(crate) apps: std::collections::HashMap<String, std::path::PathBuf>, // where each installed app is opened from
    pub(crate) confirm_upgrade: bool,
    summary_pending: bool, // after an upgrade, say what is still outdated once the fresh state arrives
    pub(crate) installed_ver: std::collections::HashMap<Key, String>,
    pub(crate) sort_desc: bool,
    /// "Tutti" was chosen in Le mie app, which otherwise opens on what you installed.
    all_installed: bool,
    pub(crate) ctx: Option<eframe::egui::Context>, // for creating icon textures; None in tests
    pub(crate) icons: std::collections::HashMap<String, Option<eframe::egui::TextureHandle>>,
    icons_pending: HashSet<String>,
    pub(crate) catalog_at: Option<Instant>, // when the catalog was last applied
    pub(crate) leaves: HashSet<String>,
    pub(crate) pinned: HashSet<String>,
    pub(crate) ignored: std::collections::HashMap<Key, String>, // update -> the version the user chose to skip
    pub(crate) hidden: Vec<Key>,                                // ignored updates that are still available (not in `outdated`)
    pub(crate) picked: HashSet<Key>,                            // rows ticked in Aggiornamenti
    pub(crate) agent_interval: Option<u32>,                     // seconds between background checks; None: the LaunchAgent is not installed
    pub(crate) taps: Vec<String>,
    local_info: std::collections::HashMap<Key, Pkg>, // brew's own details of installed packages, for those outside the catalog
    unlisted: HashSet<Key>,                          // entries of `catalog` that `add_unlisted` put there
    pub(crate) tap_input: String,
    pub(crate) confirm_untap: Option<String>, // tap whose removal awaits a second click
    pub(crate) services: Vec<(String, String, bool)>,
    pub(crate) svc: Option<String>, // selected service
    pub(crate) uses: Option<(String, Vec<String>)>,
    pub(crate) tab: Tab,
    pub(crate) query: String,
    pub(crate) selected: Option<usize>, // index into catalog
    pub(crate) log: Vec<String>,        // last operation (bottom Activity panel), cleared by every run
    pub(crate) history: Vec<String>,    // whole session, timestamped (Log page)
    pub(crate) busy: bool,
    pub(crate) loading: bool,
    pub(crate) catalog_status: Option<CatalogStatus>, // None until the first load finishes
    pub(crate) show_formulae: bool,
    pub(crate) page: Option<Section>,        // Settings, Log or Help, shown over the current tab
    pub(crate) confirm: Option<(Key, bool)>, // package (and whether with zap) whose uninstall awaits a second click
    pub(crate) last_state: Instant,
    pub(crate) spawn_cat: fn(Sender<Msg>, bool, bool), // the catalog download; tests swap in a scripted one
    pub(crate) spawn_probe: fn(Sender<Msg>),           // the connectivity probe; same
    pub(crate) last_probe: Instant,
    pub(crate) refreshing: bool,             // a silent refresh (read, brew update, read) is running
    pub(crate) focused: bool,                // the window had the focus last frame
    pub(crate) retrying: bool,               // a silent offline catalog retry is running: unlike `loading`, it greys out nothing
    pub(crate) last_args: Vec<String>,       // the last brew command, for "Riprova" after a network error
    pub(crate) ignore_offline: bool,         // "Lavora comunque": network actions stay enabled although the catalog is down
    pub(crate) fda: Option<bool>,            // Full Disk Access at launch (macOS applies a new grant only after a relaunch)
    pub(crate) confirm_quit: bool,           // the window was closed during an operation: ask in the Activity drawer
    pub(crate) quit: bool,                   // close the window at the end of this frame
    pub(crate) restart_pending: Vec<String>, // started services whose formula was just upgraded
    pub(crate) net_unstable: bool,           // the last download command hit network errors
    pub(crate) state_error: Option<String>,  // last failed Homebrew read; the previous state stays on screen
    pub(crate) vis_cache: Option<VisCache>,  // visible() result for (query, tab, kind, show_formulae)
    pub(crate) kind: Kind,
    pub(crate) favorites: HashSet<Key>,
    pub(crate) cat: Option<Category>, // Scopri: "Vedi tutte" of one category
    pub(crate) fav_only: bool,        // Sfoglia shows only favourites
    pub(crate) detail_open: bool,     // narrow windows: the detail replaces the list
    pub(crate) activity_open: bool,
    pub(crate) theme_pref: ThemePref,
    pub(crate) compact: bool,     // list density
    pub(crate) show_greedy: bool, // list apps that update themselves among the updates
    pub(crate) show_desc: bool,   // description line under names
    pub(crate) show_icons: bool,  // favicons from the web instead of letter avatars
}

/// Seconds between the automatic read-only state refreshes while the window is visible.
const POLL_SECS: u64 = 900;
/// Minimum age of the state before returning to the window refreshes it.
const FOCUS_SECS: u64 = 600;
// ponytail: fixed 10 s catalog retry while offline (a failed DNS lookup costs nothing); back off if it ever matters
const RETRY_SECS: u64 = 10;

/// A channel whose sends wake the UI: workers send into a forwarder thread that repaints after each message,
/// so the window needs no polling timer. The thread ends when the app (receiver) is dropped.
fn wake_channel(ctx: eframe::egui::Context) -> (Sender<Msg>, Receiver<Msg>) {
    let (tx, worker_rx) = channel::<Msg>();
    let (app_tx, rx) = channel::<Msg>();
    std::thread::spawn(move || {
        for m in worker_rx {
            if app_tx.send(m).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (tx, rx)
}

impl App {
    pub(crate) fn new(runner: Arc<dyn BrewRunner>, ctx: eframe::egui::Context) -> Self {
        let (tx, rx) = wake_channel(ctx.clone());
        spawn_catalog(tx.clone(), true, false); // every launch re-downloads; the cache only serves when offline
        spawn_refresh(runner.clone(), tx.clone());
        let mut a = Self::build(runner, tx, rx, flag_path("show_formulae").exists(), read_theme(&theme_path()));
        a.refreshing = true;
        a.fda = full_disk_access(&fda_probes());
        a.ctx = Some(ctx);
        a.favorites = std::fs::read_to_string(favorites_path()).map(|s| parse_favorites(&s)).unwrap_or_default();
        (a.compact, a.show_desc, a.show_icons) = (flag_path("compact").exists(), !flag_path("hide_desc").exists(), !flag_path("no_icons").exists());
        a.show_greedy = flag_path("show_greedy").exists();
        a.sort_desc = flag_path("sort_desc").exists();
        a.ignored = read_ignored();
        a.agent_interval = crate::agent::interval(&crate::agent::plist_path());
        a
    }

    /// Plain initial state, no threads and no I/O (tests build the app through this).
    pub(crate) fn build(runner: Arc<dyn BrewRunner>, tx: Sender<Msg>, rx: Receiver<Msg>, show_formulae: bool, theme_pref: ThemePref) -> Self {
        Self {
            runner,
            tx,
            rx,
            catalog: vec![],
            installed: HashSet::new(),
            outdated: HashSet::new(),
            outdated_ver: Default::default(),
            greedy: Default::default(),
            missing: Default::default(),
            apps: Default::default(),
            confirm_upgrade: false,
            summary_pending: false,
            installed_ver: Default::default(),
            sort_desc: false,
            all_installed: false,
            catalog_at: None,
            ctx: None,
            icons: Default::default(),
            icons_pending: HashSet::new(),
            leaves: HashSet::new(),
            pinned: HashSet::new(),
            ignored: Default::default(),
            hidden: vec![],
            picked: HashSet::new(),
            agent_interval: None,
            taps: vec![],
            local_info: Default::default(),
            unlisted: HashSet::new(),
            tap_input: String::new(),
            confirm_untap: None,
            services: vec![],
            svc: None,
            uses: None,
            tab: Tab::Browse,
            query: String::new(),
            selected: None,
            log: vec![],
            history: vec![],
            busy: false,
            loading: true,
            catalog_status: None,
            show_formulae,
            page: None,
            confirm: None,
            last_state: Instant::now(),
            spawn_cat: spawn_catalog,
            spawn_probe,
            last_probe: Instant::now(),
            retrying: false,
            refreshing: false,
            focused: true,
            state_error: None,
            last_args: vec![],
            ignore_offline: false,
            fda: None,
            confirm_quit: false,
            quit: false,
            restart_pending: vec![],
            net_unstable: false,
            vis_cache: None,
            kind: Kind::All,
            favorites: HashSet::new(),
            cat: None,
            fav_only: false,
            detail_open: false,
            activity_open: false,
            theme_pref,
            compact: false,
            show_greedy: false,
            show_desc: true,
            show_icons: true,
        }
    }

    /// One line for both logs: the per-operation one and the timestamped session history.
    pub(crate) fn log_line(&mut self, l: String) {
        self.history.push(format!("{} {l}", crate::agentlog::local_timestamp(std::time::SystemTime::now())));
        if self.history.len() > HISTORY_MAX {
            self.history.drain(..self.history.len() - HISTORY_MAX);
        }
        self.log.push(l);
        if self.log.len() > HISTORY_MAX {
            self.log.drain(..self.log.len() - HISTORY_MAX);
        }
    }

    /// Icon texture of a package, if its favicon has been loaded.
    pub(crate) fn icon(&self, p: &Pkg) -> Option<&eframe::egui::TextureHandle> {
        if !self.show_icons {
            return None;
        }
        self.icons.get(&crate::favicon::domain(&p.homepage)?)?.as_ref()
    }

    /// Hostname whose icon should be requested for this package (not loaded, not failed).
    pub(crate) fn icon_wanted(&self, p: &Pkg) -> Option<String> {
        crate::favicon::domain(&p.homepage).filter(|d| self.show_icons && !self.icons.contains_key(d))
    }

    /// Installed packages missing from the API catalog (third-party taps) get an entry from brew's own details, or a bare one.
    pub(crate) fn add_unlisted(&mut self) {
        // the ones already there follow brew's details (a new version); the catalog's own entries are left alone
        for p in &mut self.catalog {
            let k = Self::key(p);
            if self.unlisted.contains(&k)
                && let Some(new) = self.local_info.get(&k)
            {
                *p = new.clone();
            }
        }
        let known: HashSet<Key> = self.catalog.iter().map(Self::key).collect();
        let missing: Vec<Key> = self.installed.iter().filter(|k| !known.contains(*k)).cloned().collect();
        if missing.is_empty() {
            return;
        }
        let selected = self.selected_pkg().map(Self::key);
        for (cask, name) in missing {
            self.unlisted.insert((cask, name.clone()));
            let known = self.local_info.get(&(cask, name.clone())).cloned();
            self.catalog.push(known.unwrap_or_else(|| Pkg { cask, name, ..Default::default() }.with_hay()));
        }
        // same order as the catalog itself, so "sorted by name" holds for tap packages too
        self.catalog.sort_by(|a, b| a.name.cmp(&b.name));
        self.vis_cache = None;
        self.selected = selected.and_then(|k| self.catalog.iter().position(|p| Self::key(p) == k));
    }

    /// Swap in a fully validated catalog (or keep the current one), without losing the selected package.
    pub(crate) fn apply_catalog(&mut self, o: CatalogOutcome) {
        if let Some(pkgs) = o.pkgs {
            let selected = self.selected.and_then(|i| self.catalog.get(i)).map(Self::key);
            self.vis_cache = None;
            self.catalog = pkgs;
            self.unlisted.clear();
            self.selected = None; // it indexed the old catalog; restored by key below
            self.add_unlisted();
            self.selected = selected.and_then(|k| self.catalog.iter().position(|p| Self::key(p) == k));
        } else {
            self.add_unlisted(); // installed packages must show up even with no catalog at all
        }
        self.catalog_at = Some(Instant::now());
        if o.status == CatalogStatus::Fresh {
            self.net_unstable = false; // the network works again: the warning is out of date
            self.ignore_offline = false;
        }
        // offline the retry fails every few seconds: log an error only when it changes, and the way back once
        let prev = self.catalog_status.as_ref().and_then(CatalogStatus::error).map(str::to_owned);
        match o.status.error() {
            Some(e) if prev.as_deref() != Some(e) => self.log_line(crate::tf!("catalogo: {e}", "catalog: {e}")),
            None if o.status == CatalogStatus::Fresh && prev.is_some() => self.log_line(t("Catalogo di nuovo disponibile", "Catalog available again").into()),
            _ => {}
        }
        self.catalog_status = Some(o.status);
        self.loading = false;
        self.retrying = false;
    }

    /// A real catalog (fresh, cached or stale) is on screen, as opposed to only the bare installed entries.
    pub(crate) fn has_catalog(&self) -> bool {
        matches!(self.catalog_status, Some(CatalogStatus::Fresh | CatalogStatus::Cached { .. } | CatalogStatus::Stale { .. }))
    }

    /// The last catalog refresh failed. The plain fact: it drives the automatic retry and the probe.
    pub(crate) fn catalog_down(&self) -> bool {
        matches!(self.catalog_status, Some(CatalogStatus::Stale { .. } | CatalogStatus::Unavailable { .. }))
    }

    /// Network work (install, upgrade, brew update) is off: the catalog is down and the user did not choose to try anyway
    /// (formulae.brew.sh can be unreachable while the download servers are fine).
    /// Why the app uninstall is blocked: shared by the log line, the banner and the danger zone.
    pub(crate) fn fda_reason() -> &'static str {
        t(
            "Senza Accesso completo al disco la disinstallazione delle app si ferma a metà. Attivalo per BrewShop in Impostazioni di Sistema e riavvia l'app.",
            "Without Full Disk Access, uninstalling apps stops halfway. Enable it for BrewShop in System Settings and restart the app.",
        )
    }

    /// A cask whose app is gone from Applications (see `brew::missing_apps`).
    pub(crate) fn missing_reason() -> &'static str {
        t(
            "L'app non è più in Applicazioni, quindi Homebrew non può aggiornarla. Se l'hai cancellata, apri i dettagli e usa Disinstalla per togliere il record.",
            "The app is no longer in Applications, so Homebrew cannot update it. If you deleted it, open the details and use Uninstall to remove the record.",
        )
    }

    /// Uninstalling an app (cask) without Full Disk Access leaves it half removed. Unknown access never blocks.
    pub(crate) fn fda_blocks(&self, cask: bool) -> bool {
        cask && self.fda == Some(false)
    }

    pub(crate) fn offline(&self) -> bool {
        self.catalog_down() && !self.ignore_offline
    }

    pub(crate) fn key(p: &Pkg) -> Key {
        (p.cask, p.name.clone())
    }

    pub(crate) fn visible(&self) -> Vec<usize> {
        let q = self.query.to_lowercase();
        // the kind menu exists only in Sfoglia: elsewhere its choice would filter the list with no way to see or undo it
        let kind = if self.tab == Tab::Browse { self.kind } else { Kind::All };
        let mut v: Vec<usize> = self
            .catalog
            .iter()
            .enumerate()
            .filter(|(_, p)| is_shown(p.cask, self.show_formulae))
            .filter(|(_, p)| match kind {
                Kind::All => true,
                Kind::Casks => p.cask,
                Kind::Formulae => !p.cask,
            })
            .filter(|(_, p)| {
                let k = Self::key(p);
                match self.tab {
                    Tab::Browse => !self.fav_only || self.favorites.contains(&k),
                    Tab::Installed => self.installed.contains(&k),
                    Tab::Updates => self.outdated.contains(&k),
                    Tab::Leaves => self.is_mine(p),
                    Tab::Services => false,
                }
            })
            .filter(|(_, p)| self.tab != Tab::Browse || self.cat.is_none_or(|c| p.category == c))
            .filter(|(_, p)| q.is_empty() || p.hay.contains(&q))
            .map(|(i, _)| i)
            .collect();
        if self.tab == Tab::Browse {
            v.sort_by_key(|&i| std::cmp::Reverse(self.catalog[i].installs)); // stable: unknown ones stay alphabetical
        }
        if !q.is_empty() {
            // stable: equal ranks keep the order above
            v.sort_by_cached_key(|&i| search_rank(&self.catalog[i], &q));
        }
        if self.tab == Tab::Browse {
            v.sort_by_key(|&i| !self.favorites.contains(&Self::key(&self.catalog[i]))); // stable: favourites first
        }
        v
    }

    /// Same as `visible`, recomputed only when the query/tab/setting changes or new data arrived.
    pub(crate) fn visible_cached(&mut self) -> Rc<Vec<usize>> {
        let key = (self.query.clone(), self.tab, self.kind, self.show_formulae, self.fav_only, self.cat, self.sort_desc);
        if self.vis_cache.as_ref().map(|c| &c.key) != Some(&key) {
            let vis = self.visible();
            let shelves = Rc::new(self.shelves(&vis));
            let review = vis.iter().filter(|&&i| self.installed.contains(&Self::key(&self.catalog[i])) && self.needs_review(&self.catalog[i])).count();
            let mine = self.catalog.iter().filter(|p| is_shown(p.cask, self.show_formulae) && self.is_mine(p)).count();
            self.vis_cache = Some(VisCache { key, vis: Rc::new(vis), shelves, review, mine });
        }
        self.vis_cache.as_ref().unwrap().vis.clone()
    }

    /// Installed because you asked for it: apps, the tools nothing else depends on, and whatever needs a look.
    fn is_mine(&self, p: &Pkg) -> bool {
        let k = Self::key(p);
        self.installed.contains(&k) && (p.cask || self.leaves.contains(&p.name) || self.needs_review(p))
    }

    fn needs_review(&self, p: &Pkg) -> bool {
        self.missing.contains(&Self::key(p)) || !self.risks(p).is_empty()
    }

    /// Le mie app is grouped by category, what to check first. Scopri is one list, by popularity.
    fn shelves(&self, vis: &[usize]) -> Vec<Shelf> {
        if !matches!(self.tab, Tab::Installed | Tab::Leaves) {
            return vec![];
        }
        let mut order = vis.to_vec();
        if self.sort_desc {
            order.reverse();
        }
        let mut out = vec![];
        let mut add = |kind, items: Vec<usize>| {
            if !items.is_empty() {
                out.push(Shelf { kind, total: items.len(), items });
            }
        };
        let (review, rest): (Vec<usize>, Vec<usize>) = order.iter().partition(|&&i| self.needs_review(&self.catalog[i]));
        add(ShelfKind::Review, review);
        let mut by_category: std::collections::HashMap<Category, Vec<usize>> = Default::default();
        for i in rest {
            by_category.entry(self.catalog[i].category).or_default().push(i);
        }
        for c in Category::ALL {
            add(ShelfKind::Category(c), by_category.remove(&c).unwrap_or_default());
        }
        out
    }

    /// The package indices in the order the page shows them.
    fn shown_order(&mut self) -> Vec<usize> {
        let vis = self.visible_cached();
        match self.vis_cache.as_ref().map(|c| &c.shelves).filter(|s| !s.is_empty()) {
            Some(shelves) => shelves.iter().flat_map(|s| s.items.iter().copied()).collect(),
            None => vis.to_vec(),
        }
    }

    /// A failed read never replaces the last good state (an empty list would look like an empty installation).
    pub(crate) fn apply_state(&mut self, r: Result<State, String>) {
        self.apply_state_as(r, false);
    }

    /// The read made once a command sequence ended (`Msg::Finished`): the only one that may say what an upgrade left.
    /// Not while busy: a new command started in between owns `summary_pending` now.
    pub(crate) fn apply_final_state(&mut self, r: Result<State, String>) {
        let upgraded = !self.busy && std::mem::take(&mut self.summary_pending);
        self.apply_state_as(r, upgraded);
    }

    fn apply_state_as(&mut self, r: Result<State, String>, upgraded: bool) {
        self.last_state = Instant::now();
        match r {
            Ok(mut st) => {
                if !self.show_greedy {
                    st.drop_greedy();
                }
                self.hidden = st.drop_ignored(&self.ignored);
                self.picked.retain(|k| st.outdated.contains(k) && !st.missing.contains(k));
                // a running service keeps executing the old version after its formula was upgraded; a read made halfway
                // counts too, or the final one would no longer find the formula in the old `outdated`
                if upgraded || self.summary_pending {
                    for (name, status, _) in &st.services {
                        let k = (false, name.clone());
                        if status == "started" && self.outdated.contains(&k) && !st.outdated.contains(&k) && !self.restart_pending.contains(name) {
                            self.restart_pending.push(name.clone());
                        }
                    }
                }
                self.state_error = None;
                self.vis_cache = None;
                self.installed = st.installed;
                self.installed_ver = st.installed_ver;
                self.outdated = st.outdated;
                self.outdated_ver = st.outdated_ver;
                self.greedy = st.greedy;
                self.missing = st.missing;
                self.apps = st.apps;
                if self.greedy.is_empty() {
                    self.confirm_upgrade = false;
                }
                if upgraded {
                    let n = self.count(&self.outdated);
                    self.log_line(match (n, self.greedy.len()) {
                        (0, _) => t("Tutto aggiornato.", "Everything is up to date.").into(),
                        (1, 0) => t("Ancora 1 aggiornamento in attesa.", "1 update still pending.").into(),
                        (1, _) => {
                            t("Ancora 1 aggiornamento in attesa: è un'app che si aggiorna da sola.", "1 update still pending: an app that updates itself.")
                                .into()
                        }
                        (n, 0) => crate::tf!("Ancora {n} aggiornamenti in attesa.", "{n} updates still pending."),
                        (n, 1) => crate::tf!(
                            "Ancora {n} aggiornamenti in attesa, di cui 1 è un'app che si aggiorna da sola.",
                            "{n} updates still pending, 1 of them an app that updates itself."
                        ),
                        (n, g) => crate::tf!(
                            "Ancora {n} aggiornamenti in attesa, di cui {g} app che si aggiornano da sole.",
                            "{n} updates still pending, {g} of them apps that update themselves."
                        ),
                    });
                }
                self.leaves = st.leaves;
                self.pinned = st.pinned;
                self.taps = st.taps;
                self.local_info = st.info.into_iter().map(|p| (Self::key(&p), p)).collect();
                self.services = st.services;
                if !self.loading {
                    self.add_unlisted();
                }
            }
            Err(e) => {
                self.log_line(e.clone());
                self.state_error = Some(e);
            }
        }
    }

    /// "Aggiorna tutto": names exactly what the list shows. A plain `brew upgrade` would also upgrade what the user
    /// ignored and reinstall the same-version updates `parse_outdated` drops; named casks are upgraded even with
    /// `auto_updates` (brew's cask/upgrade.rb), so no `--greedy-auto-updates` is needed.
    fn upgrade_all(&mut self) {
        match upgrade_args(self.upgradable().map(|k| k.1.as_str())) {
            Ok(args) => self.run(args),
            Err(e) => self.log_line(e),
        }
    }

    /// What "Aggiorna tutto" upgrades: an app deleted by hand can't be, and naming it would make the whole command fail.
    pub(crate) fn upgradable(&self) -> impl Iterator<Item = &Key> {
        self.outdated.iter().filter(|k| !self.missing.contains(*k))
    }

    pub(crate) fn count(&self, set: &HashSet<Key>) -> usize {
        set.iter().filter(|k| is_shown(k.0, self.show_formulae)).count()
    }

    pub(crate) fn run(&mut self, args: Vec<String>) {
        self.run_all(vec![args]);
    }

    /// Why `pkg` is unsafe. For an installed one brew's own details count too: a tap package can share
    /// its name with an official one.
    pub(crate) fn risks(&self, pkg: &Pkg) -> Vec<Risk> {
        // Homebrew refuses to download a disabled package: there is nothing to confirm
        if pkg.disabled {
            return vec![];
        }
        let mut out = pkg.risks.clone();
        // only the dependencies brew would download: missing, or with an update (an ignored one too)
        for d in &pkg.risky_deps {
            let k = (false, d.clone());
            if !self.installed.contains(&k) || self.outdated.contains(&k) || self.hidden.contains(&k) {
                out.push(Risk::Dependency(d.clone()));
            }
        }
        for r in self.local_info.get(&Self::key(pkg)).into_iter().flat_map(|p| &p.risks) {
            if !out.contains(r) {
                out.push(r.clone());
            }
        }
        out
    }

    /// The unsafe packages these commands would download. A Brewfile counts whole: it is Ruby code that can
    /// install anything.
    fn unsafe_targets(&self, cmds: &[Vec<String>]) -> Vec<String> {
        let mut out = vec![];
        for args in cmds {
            let verb = args.first().map(String::as_str).unwrap_or("");
            if verb == "bundle" && args.get(1).is_some_and(|a| a == "install") {
                out.push("Brewfile".into());
            }
            if !matches!(verb, "install" | "reinstall" | "upgrade") {
                continue;
            }
            let cask = args.iter().any(|a| a == "--cask");
            for name in args[1..].iter().filter(|a| !a.starts_with('-')) {
                // `upgrade` names are not split by kind (see upgrade_args)
                let hit = self.catalog.iter().any(|p| &p.name == name && (p.cask == cask || verb == "upgrade" && !cask) && !self.risks(p).is_empty());
                // a full `user/repo/name` is only ever a third-party tap, and matches nothing in the catalog
                if hit || name.contains('/') {
                    out.push(name.clone());
                }
            }
        }
        out
    }

    /// `cmds` run one after the other; "Riprova" repeats only the last one.
    pub(crate) fn run_all(&mut self, cmds: Vec<Vec<String>>) {
        let Some(last) = cmds.last() else { return };
        self.busy = true;
        self.activity_open = true;
        self.summary_pending = last.first().is_some_and(|a| a == "upgrade");
        self.log.clear();
        self.last_args.clone_from(last);
        let risky = self.unsafe_targets(&cmds);
        spawn_brew(self.runner.clone(), self.tx.clone(), cmds, risky);
    }

    /// The loaded service of a formula about to be uninstalled: brew uninstall would leave it registered with launchd.
    pub(crate) fn loaded_service(&self, k: &Key) -> Option<&(String, String, bool)> {
        self.services.iter().find(|s| !k.0 && s.0 == k.1 && s.1 != "none")
    }

    /// How long until the periodic state refresh is due; `None` while a worker is running (its messages wake the UI).
    pub(crate) fn poll_delay(&self) -> Option<std::time::Duration> {
        use std::time::Duration;
        if self.loading || self.retrying {
            return None;
        }
        // a brew command may hang for minutes offline: the catalog retry must still wake the UI meanwhile
        let mut d = if self.busy { None } else { Some(Duration::from_secs(POLL_SECS).saturating_sub(self.last_state.elapsed())) };
        if self.catalog_down()
            && let Some(at) = self.catalog_at
        {
            let r = Duration::from_secs(RETRY_SECS).saturating_sub(at.elapsed());
            d = Some(d.map_or(r, |d| d.min(r)));
        } else if self.has_catalog() && self.focused {
            let r = Duration::from_secs(RETRY_SECS).saturating_sub(self.last_probe.elapsed());
            d = Some(d.map_or(r, |d| d.min(r)));
        }
        d.map(|d| d.clamp(Duration::from_secs(1), Duration::from_secs(POLL_SECS)))
    }

    /// The periodic read-only state refresh; only called from a painted frame, so it never runs while the window is hidden.
    pub(crate) fn poll_if_due(&mut self) {
        // ponytail: fixed 15 min poll so an open window notices new releases; make it a setting if needed
        if !self.busy && !self.loading && !self.refreshing && self.last_state.elapsed() > std::time::Duration::from_secs(POLL_SECS) {
            self.refresh();
        }
        // offline: keep retrying the catalog, so the app notices by itself when the network is back
        if !self.loading && !self.retrying && self.catalog_down() && self.catalog_at.is_some_and(|at| at.elapsed() > std::time::Duration::from_secs(RETRY_SECS))
        {
            self.retrying = true;
            (self.spawn_cat)(self.tx.clone(), true, self.has_catalog());
        }
        // online: probe the network, so a dropped Wi-Fi turns the dot yellow without waiting for a failed download;
        // only in front: a window left behind other apps would wake every 10 s for a dot nobody looks at
        if self.focused
            && !self.loading
            && !self.retrying
            && !self.catalog_down()
            && self.has_catalog()
            && self.last_probe.elapsed() > std::time::Duration::from_secs(RETRY_SECS)
        {
            self.last_probe = Instant::now();
            (self.spawn_probe)(self.tx.clone());
        }
    }

    fn refresh(&mut self) {
        self.last_state = Instant::now();
        // offline `brew update` would only fail or hang; a background check at least as frequent already runs it
        if self.offline() || self.agent_interval.is_some_and(|s| u64::from(s) <= POLL_SECS) {
            return spawn_state(self.runner.clone(), self.tx.clone());
        }
        self.refreshing = true;
        spawn_refresh(self.runner.clone(), self.tx.clone());
    }

    /// Back to the window after a while: refresh the state (and a catalog older than an hour) silently.
    pub(crate) fn focus_changed(&mut self, focused: bool) {
        let back = focused && !self.focused;
        self.focused = focused;
        if !back || self.busy || self.loading || self.refreshing || self.last_state.elapsed() <= std::time::Duration::from_secs(FOCUS_SECS) {
            return;
        }
        self.refresh();
        if !self.retrying && self.catalog_at.is_some_and(|at| at.elapsed() > std::time::Duration::from_secs(3600)) {
            self.retrying = true;
            (self.spawn_cat)(self.tx.clone(), true, self.has_catalog());
        }
    }

    /// Applies finished background work (no UI involved, so it also runs while the window is minimized).
    pub(crate) fn pump(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Catalog(o) => self.apply_catalog(o),
                Msg::State(r) => self.apply_state(r),
                Msg::Finished(r) => self.apply_final_state(r),
                Msg::Uses(n, u) => self.uses = Some((n, u)),
                Msg::Log(l) => self.log_line(l),
                Msg::Network(b) => self.net_unstable = b,
                // only a probe can flip online -> offline; the catalog retry above handles the way back
                Msg::Reachable(false) if self.has_catalog() && !self.catalog_down() && !self.loading && !self.retrying => {
                    let age = self.catalog_at.map_or_else(Default::default, |at| at.elapsed());
                    self.catalog_status =
                        Some(CatalogStatus::Stale { age, error: t("nessuna connessione a formulae.brew.sh", "no connection to formulae.brew.sh").into() });
                }
                Msg::Reachable(_) => {}
                Msg::Icon(d, img) => {
                    self.icons_pending.remove(&d);
                    let tex = self.ctx.as_ref().zip(img).map(|(c, i)| c.load_texture(format!("icon:{d}"), i, Default::default()));
                    // a failure while offline says nothing about the site: ask again when the network is back
                    if tex.is_some() || !self.catalog_down() {
                        self.icons.insert(d, tex);
                    }
                }
                Msg::Refreshed => self.refreshing = false,
                Msg::Done => {
                    self.busy = false;
                    self.confirm_quit = false;
                }
            }
        }
        self.normalize();
    }

    pub(crate) fn section(&self) -> Section {
        if let Some(p) = self.page {
            return p;
        }
        match self.tab {
            Tab::Browse => Section::Browse,
            Tab::Installed | Tab::Leaves => Section::Installed,
            Tab::Updates => Section::Updates,
            Tab::Services => Section::Services,
        }
    }

    /// Tabs that need "show formulae" fall back to Browse when it is off.
    pub(crate) fn normalize(&mut self) {
        // services stay reachable whenever brew has some, even with formulae hidden
        if !self.show_formulae && (self.tab == Tab::Leaves || (self.tab == Tab::Services && self.services.is_empty())) {
            self.tab = Tab::Browse;
        }
    }

    pub(crate) fn selected_pkg(&self) -> Option<&Pkg> {
        self.selected.and_then(|i| self.catalog.get(i))
    }

    /// What the central area should show, given how many rows the current filter leaves.
    pub(crate) fn content(&self, rows: usize) -> Content {
        if self.tab == Tab::Services {
            return if self.services.is_empty() { Content::NoServices } else { Content::List };
        }
        if rows > 0 {
            return Content::List;
        }
        if self.loading && !self.has_catalog() {
            return Content::Loading;
        }
        if !self.query.trim().is_empty() {
            return Content::NoMatches;
        }
        match self.tab {
            Tab::Installed | Tab::Leaves => Content::NothingInstalled,
            Tab::Updates if self.refreshing => Content::CheckingUpdates,
            Tab::Updates => Content::AllUpToDate,
            _ if self.catalog.is_empty() => Content::EmptyCatalog,
            _ => Content::NoMatches,
        }
    }

    /// The only place where UI requests change state or start Homebrew work. Mutating intents are ignored while busy.
    pub(crate) fn apply(&mut self, intent: Intent) {
        let mutating = matches!(
            intent,
            Intent::Action(_)
                | Intent::Upgrade(_)
                | Intent::Install(_)
                | Intent::ServiceAction(..)
                | Intent::UpgradeAll
                | Intent::UpgradeSelected
                | Intent::ConfirmUpgradeAll
                | Intent::RetryLast
                | Intent::Reload
                | Intent::Maintenance(_)
                | Intent::RestartService(_)
                | Intent::AddTap
                | Intent::Untap(_)
        );
        if mutating && self.busy {
            return;
        }
        let needs_net = matches!(
            intent,
            Intent::Action("install" | "upgrade" | "reinstall")
                | Intent::Upgrade(_)
                | Intent::Install(_)
                | Intent::UpgradeAll
                | Intent::UpgradeSelected
                | Intent::ConfirmUpgradeAll
                | Intent::RetryLast
                | Intent::Reload
                | Intent::AddTap
        ) || matches!(&intent, Intent::Maintenance(a) if a.get(1).is_some_and(|x| x == "install"));
        if needs_net && self.offline() {
            return;
        }
        match intent {
            Intent::Section(sec) => {
                if sec == Section::Services && !self.show_formulae && self.services.is_empty() {
                    return;
                }
                self.cat = None;
                self.page = matches!(sec, Section::Settings | Section::Log | Section::Help).then_some(sec);
                self.confirm = None;
                self.detail_open = false;
                self.tab = match sec {
                    Section::Browse => Tab::Browse,
                    Section::Installed if self.show_formulae && !self.all_installed => Tab::Leaves,
                    Section::Installed => Tab::Installed,
                    Section::Updates => Tab::Updates,
                    Section::Services => Tab::Services,
                    Section::Settings | Section::Log | Section::Help => self.tab,
                };
                self.normalize();
            }
            Intent::SetTab(t) => {
                self.all_installed = t == Tab::Installed;
                self.tab = t;
                self.normalize();
            }
            Intent::SetKind(k) => self.kind = k,
            Intent::Search(q) => self.query = q,
            Intent::SetLang(en) => {
                crate::i18n::set_en(en);
                if let Some(d) = flag_path("lang").parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                let _ = std::fs::write(flag_path("lang"), if en { "en" } else { "it" });
            }
            Intent::SetAgent(secs) => match crate::agent::set(secs) {
                Ok(()) => self.agent_interval = secs,
                Err(e) => {
                    // the agent may be stopped by now: show what the plist says, not the old choice
                    self.agent_interval = crate::agent::interval(&crate::agent::plist_path());
                    self.log_line(crate::tf!("Controllo in background non modificato: {e}", "Background check not changed: {e}"))
                }
            },
            Intent::ToggleUpdate(i) => {
                let Some(k) = self.catalog.get(i).map(Self::key) else { return };
                if !self.picked.remove(&k) {
                    self.picked.insert(k);
                }
            }
            Intent::UpgradeSelected => match upgrade_args(self.picked.iter().map(|k| k.1.as_str())) {
                Ok(args) => self.run(args),
                Err(e) => self.log_line(e),
            },
            Intent::IgnoreUpdate(i) => {
                let Some(k) = self.catalog.get(i).map(Self::key) else { return };
                let version = self.outdated_ver.get(&k).map(|v| v.1.clone()).unwrap_or_default();
                self.ignored.insert(k.clone(), version);
                write_ignored(&self.ignored);
                self.outdated.remove(&k);
                self.greedy.remove(&k);
                self.picked.remove(&k);
                self.hidden.push(k);
                self.vis_cache = None;
            }
            Intent::Unignore(k) => {
                self.ignored.remove(&k);
                write_ignored(&self.ignored);
                self.hidden.retain(|h| h != &k);
                spawn_state(self.runner.clone(), self.tx.clone()); // it was dropped from the state: read it again
            }
            Intent::TapInput(t) => self.tap_input = t,
            Intent::AddTap => match tap_args("tap", self.tap_input.trim()) {
                Ok(args) => {
                    self.tap_input.clear();
                    self.run(args);
                }
                Err(e) => self.log_line(e),
            },
            Intent::ArmUntap(n) => self.confirm_untap = Some(n),
            Intent::Untap(n) => {
                self.confirm_untap = None;
                match tap_args("untap", &n) {
                    Ok(args) => self.run(args),
                    Err(e) => self.log_line(e),
                }
            }
            Intent::Select(i) => {
                let Some(p) = self.catalog.get(i) else { return };
                let (k, cask, name) = (Self::key(p), p.cask, p.name.clone());
                self.selected = Some(i);
                self.confirm = None;
                self.uses = None;
                self.detail_open = true;
                if !cask && self.installed.contains(&k) {
                    spawn_uses(self.runner.clone(), self.tx.clone(), name);
                }
            }
            Intent::SelectDep(name) => {
                if let Some(i) = self.catalog.iter().position(|p| !p.cask && p.name == name) {
                    self.apply(Intent::Select(i));
                }
            }
            Intent::SelectService(n) => {
                self.svc = Some(n);
                self.detail_open = true;
            }
            Intent::Move(d) => {
                if self.tab == Tab::Services {
                    let pos = self.svc.as_ref().and_then(|n| self.services.iter().position(|s| &s.0 == n));
                    let next = match pos {
                        None if !self.services.is_empty() => 0,
                        Some(p) => (p as i32 + d).clamp(0, self.services.len() as i32 - 1) as usize,
                        None => return,
                    };
                    self.svc = Some(self.services[next].0.clone());
                    return;
                }
                let vis = self.shown_order();
                if vis.is_empty() {
                    return;
                }
                let pos = self.selected.and_then(|s| vis.iter().position(|&i| i == s));
                let next = match pos {
                    None if d > 0 => 0,
                    None => vis.len() - 1,
                    Some(p) => (p as i32 + d).clamp(0, vis.len() as i32 - 1) as usize,
                };
                // arrow keys move the highlight; they never open the detail page
                let open = self.detail_open;
                self.apply(Intent::Select(vis[next]));
                self.detail_open = open;
            }
            Intent::Back => self.detail_open = false,
            Intent::Action(verb) => {
                let Some(p) = self.selected_pkg().cloned() else { return };
                let armed = self.confirm.take() == Some((Self::key(&p), verb == "zap"));
                // the UI shows the confirming button only once armed; this keeps the second click even if another path sends it
                if matches!(verb, "uninstall" | "zap") && !armed {
                    return;
                }
                // without it brew moves the app out of Applications, then stops halfway
                if matches!(verb, "uninstall" | "zap") && self.fda_blocks(p.cask) {
                    self.log_line(Self::fda_reason().into());
                    return;
                }
                if verb == "upgrade" && self.missing.contains(&Self::key(&p)) {
                    self.log_line(Self::missing_reason().into());
                    return;
                }
                let stop = self.loaded_service(&Self::key(&p)).filter(|_| verb == "uninstall").map(|s| services_args("stop", &s.0, s.2));
                match (stop.transpose(), action_args(verb, p.cask, p.name)) {
                    (Ok(stop), Ok(args)) => self.run_all(stop.into_iter().chain([args]).collect()),
                    (Err(e), _) | (_, Err(e)) => self.log_line(e),
                }
            }
            Intent::Arm(k, zap) => self.confirm = Some((k, zap)),
            Intent::Disarm => (self.confirm, self.confirm_untap) = (None, None),
            Intent::ServiceAction(verb, name) => match services_args(verb, &name, self.services.iter().any(|s| s.0 == name && s.2)) {
                Ok(args) => self.run(args),
                Err(e) => self.log_line(e),
            },
            Intent::UpgradeAll if self.greedy.is_empty() => self.upgrade_all(),
            // apps that update themselves may quit while upgrading: ask first
            Intent::UpgradeAll => self.confirm_upgrade = true,
            Intent::ConfirmUpgradeAll => {
                self.confirm_upgrade = false;
                self.upgrade_all();
            }
            Intent::CancelUpgradeAll => self.confirm_upgrade = false,
            Intent::Reload => {
                if self.loading || self.retrying {
                    return;
                }
                // re-download the catalog (the cache stays until the new one is validated) and refresh brew's own index
                self.loading = true;
                (self.spawn_cat)(self.tx.clone(), true, self.has_catalog());
                self.run(vec!["update".into()]);
            }
            Intent::RetryCatalog => {
                if self.retrying {
                    self.loading = true; // the silent retry already running becomes the visible one
                } else if !self.loading {
                    self.loading = true;
                    (self.spawn_cat)(self.tx.clone(), true, self.has_catalog());
                }
            }
            Intent::RetryState => spawn_state(self.runner.clone(), self.tx.clone()),
            Intent::DismissNetwork => self.net_unstable = false,
            Intent::Cancel => self.runner.cancel(),
            Intent::QuitAnyway => {
                self.runner.cancel();
                self.quit = true;
            }
            Intent::StayOpen => self.confirm_quit = false,
            Intent::RestartService(n) => {
                self.restart_pending.retain(|s| s != &n);
                self.apply(Intent::ServiceAction("restart", n));
            }
            Intent::SkipRestart(n) => self.restart_pending.retain(|s| s != &n),
            Intent::IgnoreOffline => self.ignore_offline = true,
            #[cfg(not(test))]
            Intent::OpenFdaSettings => crate::brew::open_fda_settings(),
            #[cfg(test)]
            Intent::OpenFdaSettings => {}
            Intent::RetryLast => {
                self.net_unstable = false;
                if !self.last_args.is_empty() {
                    self.run(self.last_args.clone());
                }
            }
            Intent::ToggleFormulae(on) => {
                self.show_formulae = on;
                self.vis_cache = None;
                write_flag("show_formulae", on);
                self.normalize();
            }
            Intent::SetTheme(p) => {
                self.theme_pref = p;
                write_theme(&theme_path(), p);
            }
            Intent::Upgrade(i) => {
                let Some(p) = self.catalog.get(i).cloned() else { return };
                match action_args("upgrade", p.cask, p.name) {
                    Ok(args) => self.run(args),
                    Err(e) => self.log_line(e),
                }
            }
            Intent::Install(i) => {
                // Homebrew refuses a disabled package: no card offers it, and this keeps it so
                let Some(p) = self.catalog.get(i).filter(|p| !p.disabled).cloned() else { return };
                match action_args("install", p.cask, p.name) {
                    Ok(args) => self.run(args),
                    Err(e) => self.log_line(e),
                }
            }
            Intent::Open(i) => {
                let Some(path) = self.catalog.get(i).filter(|p| p.cask).and_then(|p| self.apps.get(&p.name)) else { return };
                if let Err(e) = std::process::Command::new("/usr/bin/open").arg(path).spawn() {
                    self.log_line(crate::tf!("Impossibile aprire l'app: {e}", "Could not open the app: {e}"));
                }
            }
            Intent::WantIcon(d) => {
                // a handful at a time: scrolling fast must not open hundreds of connections
                // offline every request would fail at once and be asked again on the next frame
                if self.catalog_down() || self.icons.contains_key(&d) || self.icons_pending.len() >= 6 || !self.icons_pending.insert(d.clone()) {
                    return;
                }
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let img = crate::favicon::fetch(&d);
                    let _ = tx.send(Msg::Icon(d, img));
                });
            }
            Intent::SetSortDesc(d) => {
                self.sort_desc = d;
                write_flag("sort_desc", d);
            }
            Intent::ToggleFavorite(i) => {
                let k = Self::key(&self.catalog[i]);
                if !self.favorites.remove(&k) {
                    self.favorites.insert(k);
                }
                write_favorites(&self.favorites);
                self.vis_cache = None;
            }
            Intent::SetFavOnly(on) => self.fav_only = on,
            Intent::SetCategory(c) => self.cat = c,
            Intent::SetCompact(on) => {
                self.compact = on;
                write_flag("compact", on);
            }
            Intent::SetShowIcons(on) => {
                self.show_icons = on;
                write_flag("no_icons", !on);
            }
            Intent::SetShowDesc(on) => {
                self.show_desc = on;
                write_flag("hide_desc", !on);
            }
            Intent::SetShowGreedy(on) => {
                self.show_greedy = on;
                write_flag("show_greedy", on);
                spawn_state(self.runner.clone(), self.tx.clone()); // hidden entries were dropped: read them again
            }
            Intent::Maintenance(args) => self.run(args),
            Intent::ToggleActivity => self.activity_open = !self.activity_open,
            Intent::ClearLog => self.history.clear(),
            Intent::CopyLog => {
                if let Some(c) = &self.ctx {
                    c.copy_text(self.history.join("\n"));
                }
            }
            Intent::ExportLog => match crate::agentlog::export(&self.history) {
                Ok(path) => {
                    self.log_line(crate::tf!("Log esportato in {}", "Log exported to {}", path.display()));
                    // reveal it in Finder; argv only, no shell
                    let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(&path).spawn();
                }
                Err(e) => self.log_line(crate::tf!("Esportazione del log non riuscita: {e}", "Log export failed: {e}")),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brew::FakeRunner;
    use std::time::Duration;

    fn app_with(fake: &Arc<FakeRunner>) -> App {
        let (tx, rx) = channel();
        let mut a = App::build(fake.clone(), tx, rx, true, ThemePref::System);
        a.loading = false;
        a.catalog =
            ["wget", "openssl@3", "firefox"].iter().map(|n| Pkg { name: n.to_string(), cask: *n == "firefox", ..Default::default() }.with_hay()).collect();
        a.installed = [(false, "wget".to_string()), (true, "firefox".to_string())].into();
        a
    }

    fn settle(a: &mut App) {
        let t = Instant::now();
        loop {
            a.pump();
            if !a.busy {
                return;
            }
            assert!(t.elapsed() < Duration::from_secs(5), "worker never finished");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn brew_calls(f: &FakeRunner) -> Vec<Vec<String>> {
        f.calls()
            .into_iter()
            .filter(|c| {
                !matches!(c[0].as_str(), "uses" | "list" | "leaves" | "outdated" | "info") && c[..] != ["services", "list", "--json"] && c[..] != ["tap"]
            })
            .collect()
    }

    #[test]
    fn unsafe_packages_need_the_password_before_any_download() {
        let pkg = |name: &str, risks| Pkg { name: name.into(), risks, ..Default::default() };
        let cmd = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let cases: [(&[&str], bool); 7] = [
            (&["upgrade", "me/tap/tool"], true), // brew names tap formulae in full
            (&["install", "old"], true),
            (&["install", "wget"], false),
            (&["upgrade", "old", "wget"], true),
            (&["install", "--cask", "old"], false), // the unsafe one is the formula
            (&["uninstall", "old"], false),
            (&["bundle", "install", "--file=/x/Brewfile"], true),
        ];
        for (args, asks) in cases {
            for password_ok in [true, false] {
                let fake = Arc::new(FakeRunner::new(if asks && !password_ok { vec![(false, vec![])] } else { vec![] }, vec![]));
                let mut a = app_with(&fake);
                a.busy = false;
                a.catalog = vec![pkg("old", vec![Risk::Deprecated(String::new())]), pkg("wget", vec![])];
                a.run(cmd(args));
                std::thread::sleep(Duration::from_millis(150));
                let mut want = if asks { vec![cmd(&["auth"])] } else { vec![] };
                if !asks || password_ok {
                    want.push(cmd(args));
                }
                assert_eq!(brew_calls(&fake), want, "{args:?} password_ok={password_ok}");
            }
        }
    }

    #[test]
    fn an_unsafe_dependency_counts_only_when_it_would_be_downloaded() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        a.installed.clear();
        a.outdated.clear();
        let pkg = Pkg { name: "tool".into(), risky_deps: vec!["old".into()], ..Default::default() };
        let old = (false, "old".to_string());
        assert_eq!(a.risks(&pkg), [Risk::Dependency("old".into())], "not installed yet");
        a.installed.insert(old.clone());
        assert!(a.risks(&pkg).is_empty(), "already there and current");
        a.outdated.insert(old);
        assert_eq!(a.risks(&pkg), [Risk::Dependency("old".into())], "brew would upgrade it");
    }

    #[test]
    fn an_installed_tap_package_is_unsafe_even_if_an_official_one_has_its_name() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        let official = Pkg { name: "wget".into(), ..Default::default() };
        assert!(a.risks(&official).is_empty());
        a.local_info.insert((false, "wget".into()), Pkg { risks: vec![Risk::Tap("me/tap".into())], ..official.clone() });
        assert_eq!(a.risks(&official), [Risk::Tap("me/tap".into())]);
        let disabled = Pkg { disabled: true, risks: vec![Risk::Http], ..official.clone() };
        assert!(a.risks(&disabled).is_empty(), "it can't be downloaded at all");
    }

    #[test]
    fn upgrade_all_asks_first_when_apps_that_update_themselves_are_outdated() {
        let (mut a, fake, _tx) = idle_app();
        a.apply(Intent::UpgradeAll);
        assert!(!a.busy, "nothing outdated: brew isn't started");
        a.outdated = [(false, "wget".to_string())].into();
        a.apply(Intent::UpgradeAll);
        assert!(a.busy && !a.confirm_upgrade, "nothing self-updating: runs at once");
        a.busy = false;
        a.greedy = [(true, "brave-browser".to_string())].into();
        a.outdated.insert((true, "brave-browser".to_string()));
        a.missing = [(true, "gone-app".to_string())].into();
        a.outdated.insert((true, "gone-app".to_string()));
        a.apply(Intent::UpgradeAll);
        assert!(!a.busy && a.confirm_upgrade);
        a.apply(Intent::CancelUpgradeAll);
        assert!(!a.confirm_upgrade && !a.busy);
        a.apply(Intent::UpgradeAll);
        a.apply(Intent::ConfirmUpgradeAll);
        assert!(a.busy && !a.confirm_upgrade);
        std::thread::sleep(Duration::from_millis(150));
        // named, so the same-version updates brew still lists aren't reinstalled; an app deleted by hand is left out
        assert!(brew_calls(&fake).iter().any(|c| c[..] == ["upgrade", "brave-browser", "wget"]));
    }

    #[test]
    fn sections_map_to_tabs_and_services_need_formulae() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        for (sec, tab) in
            [(Section::Installed, Tab::Leaves), (Section::Updates, Tab::Updates), (Section::Services, Tab::Services), (Section::Browse, Tab::Browse)]
        {
            a.apply(Intent::Section(sec));
            assert_eq!((a.tab, a.section()), (tab, sec));
        }
        a.apply(Intent::Section(Section::Settings));
        assert_eq!(a.section(), Section::Settings);
        a.apply(Intent::Section(Section::Installed));
        a.apply(Intent::SetTab(Tab::Leaves));
        assert_eq!(a.section(), Section::Installed, "the leaves chip stays inside Installati");
        a.apply(Intent::ToggleFormulae(false));
        assert_eq!(a.tab, Tab::Browse, "leaves need formulae");
        a.apply(Intent::Section(Section::Services));
        assert_eq!(a.section(), Section::Browse, "Servizi is hidden without formulae");
        a.services = vec![("tailscale".into(), "none".into(), true)];
        a.apply(Intent::Section(Section::Services));
        assert_eq!(a.section(), Section::Services, "Servizi shows whenever brew has services");
        assert!(brew_calls(&fake).is_empty());
    }

    #[test]
    fn history_survives_runs_is_capped_and_clearable() {
        let fake = Arc::new(FakeRunner::new(vec![(true, vec!["uno"]), (true, vec!["due"])], vec![]));
        let mut a = app_with(&fake);
        a.outdated = [(false, "wget".to_string())].into();
        a.apply(Intent::UpgradeAll);
        settle(&mut a);
        a.outdated = [(false, "wget".to_string())].into();
        a.apply(Intent::UpgradeAll);
        settle(&mut a);
        assert!(!a.log.iter().any(|l| l == "uno"), "the operation log restarts on every run");
        assert!(a.history.iter().any(|l| l.ends_with(" uno")) && a.history.iter().any(|l| l.ends_with(" due")), "{:?}", a.history);
        a.apply(Intent::Section(Section::Log));
        assert_eq!(a.section(), Section::Log);
        for i in 0..HISTORY_MAX + 10 {
            a.log_line(format!("riga {i}"));
        }
        assert_eq!(a.history.len(), HISTORY_MAX);
        assert!(a.history.last().unwrap().ends_with(&format!("riga {}", HISTORY_MAX + 9)));
        a.apply(Intent::ClearLog);
        assert!(a.history.is_empty());
    }

    #[test]
    fn uninstall_needs_two_steps_and_zap_its_own_two_steps() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        a.apply(Intent::Select(2)); // firefox (cask, installed)
        a.apply(Intent::Arm((true, "firefox".into()), false));
        assert!(brew_calls(&fake).is_empty(), "arming runs nothing");
        a.apply(Intent::Arm((true, "firefox".into()), true));
        a.apply(Intent::Disarm);
        assert!(a.confirm.is_none() && brew_calls(&fake).is_empty());
        a.apply(Intent::Arm((true, "firefox".into()), false));
        a.apply(Intent::Action("uninstall"));
        settle(&mut a);
        assert_eq!(brew_calls(&fake), [["uninstall", "--cask", "firefox"]]);
        assert!(a.confirm.is_none());
    }

    #[test]
    fn without_full_disk_access_app_uninstall_and_zap_never_start() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        a.fda = Some(false);
        a.apply(Intent::Select(2)); // firefox (cask)
        for verb in ["uninstall", "zap", "zap"] {
            a.apply(Intent::Arm((true, "firefox".into()), verb == "zap"));
            a.apply(Intent::Action(verb));
            settle(&mut a);
        }
        assert!(brew_calls(&fake).is_empty());
        assert!(a.history.last().unwrap().contains("Accesso completo al disco"), "{:?}", a.history);
        assert!(a.confirm.is_none());
        // formulae don't need it
        a.apply(Intent::Select(0));
        a.apply(Intent::Arm((false, "wget".into()), false));
        a.apply(Intent::Action("uninstall"));
        settle(&mut a);
        assert_eq!(brew_calls(&fake), [["uninstall", "--force", "wget"]]);
    }

    /// The detail page's "Aggiorna" on an app deleted by hand: brew would only fail with "App source ... is not there".
    #[test]
    fn a_missing_app_is_not_upgraded_from_its_detail_page() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        let k = (true, "firefox".to_string());
        (a.outdated, a.missing) = ([k.clone()].into(), [k].into());
        a.apply(Intent::Select(2));
        a.apply(Intent::Action("upgrade"));
        settle(&mut a);
        assert!(brew_calls(&fake).is_empty(), "no upgrade for a missing app: {:?}", brew_calls(&fake));
        assert_eq!(a.history.last().map(|l| l.ends_with(App::missing_reason())), Some(true), "{:?}", a.history);
        // a present app still upgrades
        a.missing.clear();
        a.apply(Intent::Action("upgrade"));
        settle(&mut a);
        assert_eq!(brew_calls(&fake), [["upgrade", "--cask", "firefox"]]);
    }

    #[test]
    fn app_uninstall_runs_when_full_disk_access_is_on_or_unknown() {
        for fda in [Some(true), None] {
            let fake = Arc::new(FakeRunner::new(vec![], vec![]));
            let mut a = app_with(&fake);
            a.fda = fda;
            a.apply(Intent::Select(2));
            a.apply(Intent::Arm((true, "firefox".into()), true));
            a.apply(Intent::Action("zap"));
            settle(&mut a);
            assert_eq!(brew_calls(&fake), [["uninstall", "--cask", "--zap", "firefox"]], "{fda:?}");
        }
    }

    #[test]
    fn a_formula_with_a_loaded_service_is_stopped_before_it_is_uninstalled() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let uninstall = s(&["uninstall", "--force", "wget"]);
        for (status, root, expected) in [
            ("started", false, vec![s(&["services", "stop", "wget"]), uninstall.clone()]),
            ("error", true, vec![s(&["sudo", "services", "stop", "wget"]), uninstall.clone()]),
            ("none", false, vec![uninstall.clone()]),
        ] {
            let fake = Arc::new(FakeRunner::new(vec![], vec![]));
            let mut a = app_with(&fake);
            a.services = vec![("wget".into(), status.into(), root), ("openssl@3".into(), "started".into(), false)];
            a.apply(Intent::Select(0)); // wget
            a.apply(Intent::Arm((false, "wget".into()), false));
            a.apply(Intent::Action("uninstall"));
            settle(&mut a);
            assert_eq!(brew_calls(&fake), expected, "{status}");
            assert_eq!(a.last_args, uninstall, "Riprova repeats the uninstall, not the stop");
        }
    }

    #[test]
    fn uninstall_and_zap_run_only_after_their_own_arming() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        a.apply(Intent::Select(2)); // firefox
        a.apply(Intent::Action("uninstall")); // never armed
        a.apply(Intent::Arm((true, "firefox".into()), false));
        a.apply(Intent::Action("zap")); // armed for the plain uninstall only
        a.apply(Intent::Arm((false, "wget".into()), false));
        a.apply(Intent::Action("uninstall")); // armed for another package
        settle(&mut a);
        assert!(brew_calls(&fake).is_empty(), "{:?}", brew_calls(&fake));
        assert!(a.confirm.is_none(), "a refused action still disarms");
        a.apply(Intent::Arm((true, "firefox".into()), true));
        a.apply(Intent::Action("zap"));
        settle(&mut a);
        assert_eq!(brew_calls(&fake), [["uninstall", "--cask", "--zap", "firefox"]]);
    }

    #[test]
    fn a_failed_service_stop_leaves_the_formula_installed() {
        let fake = Arc::new(FakeRunner::new(vec![(false, vec!["Error: Failed to stop wget"])], vec![]));
        let mut a = app_with(&fake);
        a.services = vec![("wget".into(), "started".into(), false)];
        a.apply(Intent::Select(0));
        a.apply(Intent::Arm((false, "wget".into()), false));
        a.apply(Intent::Action("uninstall"));
        settle(&mut a);
        assert_eq!(brew_calls(&fake), [["services", "stop", "wget"]]);
    }

    #[test]
    fn a_card_installs_its_package_but_never_a_disabled_or_unknown_one() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        a.catalog[1].disabled = true;
        a.apply(Intent::Install(1));
        a.apply(Intent::Install(99));
        a.busy = true;
        a.apply(Intent::Install(2));
        a.busy = false;
        settle(&mut a);
        assert!(brew_calls(&fake).is_empty(), "{:?}", brew_calls(&fake));
        a.apply(Intent::Install(2));
        settle(&mut a);
        assert_eq!(brew_calls(&fake), [["install", "--cask", "firefox"]]);
    }

    #[test]
    fn brew_calls_hides_only_read_only_calls() {
        let fake = FakeRunner::new(vec![], vec![]);
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let reads =
            [s(&["uses", "--installed", "wget"]), s(&["list", "--versions"]), s(&["leaves"]), s(&["outdated", "--json"]), s(&["services", "list", "--json"])];
        let writes =
            [s(&["install", "wget"]), s(&["upgrade"]), s(&["uninstall", "wget"]), s(&["cleanup"]), s(&["services", "start", "redis"]), s(&["pin", "wget"])];
        fake.calls.lock().unwrap().extend(reads.iter().chain(writes.iter()).cloned());
        assert_eq!(brew_calls(&fake), writes.to_vec());
    }

    #[test]
    fn mutating_intents_are_ignored_while_busy_and_unknown_verbs_never_run() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        a.apply(Intent::Select(0));
        a.busy = true;
        for i in [
            Intent::Action("install"),
            Intent::UpgradeAll,
            Intent::Reload,
            Intent::Maintenance(vec!["cleanup".into()]),
            Intent::ServiceAction("start", "redis".into()),
        ] {
            a.apply(i);
        }
        // Select(0) starts a read-only `brew uses` worker that may land at any moment; only mutations count here
        assert!(brew_calls(&fake).is_empty(), "{:?}", fake.calls());
        a.busy = false;
        a.apply(Intent::Action("rm -rf"));
        a.apply(Intent::ServiceAction("destroy", "redis".into()));
        a.apply(Intent::ServiceAction("start", "--all; evil".into()));
        assert!(brew_calls(&fake).is_empty(), "{:?}", fake.calls());
        assert_eq!(a.log.len(), 3, "each refusal is reported: {:?}", a.log);
    }

    #[test]
    fn actions_use_the_same_brew_arguments_as_before() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        a.apply(Intent::Select(0));
        a.apply(Intent::Action("install"));
        settle(&mut a);
        a.apply(Intent::Action("pin"));
        settle(&mut a);
        a.outdated = [(false, "wget".to_string())].into();
        a.apply(Intent::UpgradeAll);
        settle(&mut a);
        a.apply(Intent::ServiceAction("restart", "redis".into()));
        settle(&mut a);
        assert_eq!(brew_calls(&fake), [vec!["install", "wget"], vec!["pin", "wget"], vec!["upgrade", "wget"], vec!["services", "restart", "redis"]]);
    }

    #[test]
    fn keyboard_movement_selects_visible_rows_and_clamps() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        a.apply(Intent::Move(1));
        assert_eq!(a.selected, Some(0));
        a.apply(Intent::Move(1));
        a.apply(Intent::Move(1));
        a.apply(Intent::Move(1));
        assert_eq!(a.selected, Some(2), "stops at the last row");
        a.apply(Intent::Move(-9));
        assert_eq!(a.selected, Some(0));
        a.apply(Intent::SelectDep("openssl@3".into()));
        assert_eq!(a.selected, Some(1));
        a.apply(Intent::SelectDep("not-in-catalog".into()));
        assert_eq!(a.selected, Some(1));
    }

    /// Installati with "Nome (Z-A)" is drawn reversed: the arrows must follow the rows on screen.
    #[test]
    fn keyboard_movement_follows_the_reversed_installed_list() {
        let mut a = app_with(&Arc::new(FakeRunner::new(vec![], vec![])));
        (a.tab, a.sort_desc) = (Tab::Installed, true);
        assert_eq!(a.visible(), [0, 2], "wget, firefox in list order; the screen shows firefox, wget");
        a.apply(Intent::Move(1));
        assert_eq!(a.selected, Some(2), "first row on screen");
        a.apply(Intent::Move(1));
        assert_eq!(a.selected, Some(0), "second row on screen");
        a.apply(Intent::Move(1));
        assert_eq!(a.selected, Some(0), "stops at the last row on screen");
        a.apply(Intent::Move(-1));
        assert_eq!(a.selected, Some(2));
    }

    #[test]
    fn discover_is_one_list_favourites_first_then_the_most_installed() {
        let mut a = app_with(&Arc::new(FakeRunner::new(vec![], vec![])));
        let game = |n: &str, installs| Pkg { cask: true, name: n.into(), desc: "A game".into(), installs, ..Default::default() }.with_hay();
        a.catalog = vec![game("aaa", 0), game("bbb", 5), game("ccc", 900), game("ddd", 0), game("eee", 1)];
        a.favorites = [(true, "ddd".to_string())].into();
        a.vis_cache = None;
        assert_eq!(*a.visible_cached(), [3, 2, 1, 4, 0], "unknown counts keep the alphabetical order");
        assert!(a.vis_cache.as_ref().unwrap().shelves.is_empty());
        a.apply(Intent::Move(1));
        assert_eq!(a.selected, Some(3), "the arrows follow the cards on screen");
        a.apply(Intent::SetCategory(Some(Category::Games)));
        assert_eq!(*a.visible_cached(), [3, 2, 1, 4, 0], "a category keeps the same order");
        a.apply(Intent::SetCategory(Some(Category::Music)));
        assert!(a.visible_cached().is_empty());
        // a search ranks by the match first, popularity second
        a.apply(Intent::SetCategory(None));
        a.apply(Intent::Search("game".into()));
        assert_eq!(*a.visible_cached(), [3, 2, 1, 4, 0]);
        a.apply(Intent::Search("eee".into()));
        assert_eq!(*a.visible_cached(), [4]);
    }

    #[test]
    fn my_apps_puts_what_needs_a_look_first_and_keeps_every_package() {
        let mut a = app_with(&Arc::new(FakeRunner::new(vec![], vec![])));
        let pkg = |name: &str, desc: &str, risks| Pkg { cask: true, name: name.into(), desc: desc.into(), risks, ..Default::default() }.with_hay();
        a.catalog = vec![pkg("a", "A game", vec![]), pkg("b", "A game", vec![Risk::Http]), pkg("c", "Web browser", vec![])];
        a.installed = a.catalog.iter().map(App::key).collect();
        a.tab = Tab::Installed;
        a.vis_cache = None;
        a.visible_cached();
        let cache = a.vis_cache.as_ref().unwrap();
        let got: Vec<_> = cache.shelves.iter().map(|s| (s.kind, s.items.clone())).collect();
        let cat = ShelfKind::Category;
        assert_eq!(got, [(ShelfKind::Review, vec![1]), (cat(Category::Internet), vec![2]), (cat(Category::Games), vec![0])]);
        assert_eq!(cache.review, 1);
    }

    #[test]
    fn favorites_toggle_filter_browse_and_round_trip_the_file() {
        let mut a = app_with(&Arc::new(FakeRunner::new(vec![], vec![])));
        let k = App::key(&a.catalog[0]);
        a.favorites.insert(k.clone()); // not through the intent: it would write the real file
        a.fav_only = true;
        assert_eq!(a.visible(), vec![0]);
        a.fav_only = false;
        a.favorites.insert(App::key(&a.catalog[2]));
        assert_eq!(a.visible(), vec![0, 2, 1], "favourites first, the rest in catalog order");
        let mut f = HashSet::new();
        f.insert((true, "firefox".to_string()));
        f.insert((false, "wget".to_string()));
        let text: Vec<String> = f.iter().map(|(c, n)| format!("{}:{n}", if *c { "c" } else { "f" })).collect();
        assert_eq!(parse_favorites(&text.join("\n")), f);
        assert!(parse_favorites("junk\nx:y\nc:").is_empty());
    }

    #[test]
    fn content_state_covers_loading_empty_and_list() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        assert_eq!(a.content(3), Content::List);
        a.query = "zzz".into();
        assert_eq!(a.content(0), Content::NoMatches);
        a.query.clear();
        a.tab = Tab::Updates;
        assert_eq!(a.content(0), Content::AllUpToDate);
        a.refreshing = true;
        assert_eq!(a.content(0), Content::CheckingUpdates, "while brew update runs, nothing outdated is not yet up to date");
        a.refreshing = false;
        a.tab = Tab::Installed;
        assert_eq!(a.content(0), Content::NothingInstalled);
        a.tab = Tab::Services;
        assert_eq!(a.content(0), Content::NoServices);
        a.tab = Tab::Browse;
        a.catalog.clear();
        a.loading = true;
        assert_eq!(a.content(0), Content::Loading);
        a.loading = false;
        assert_eq!(a.content(0), Content::EmptyCatalog);
        a.loading = true;
        a.catalog_status = Some(CatalogStatus::Fresh);
        a.catalog.push(Pkg { name: "wget".into(), ..Default::default() });
        assert_eq!(a.content(0), Content::NoMatches, "a refresh with a catalog on screen is not a loading screen");
    }

    #[test]
    fn retry_and_reload_intents_are_distinct() {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let mut a = app_with(&fake);
        a.apply(Intent::RetryState);
        let t = Instant::now();
        while fake.calls().is_empty() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(brew_calls(&fake).is_empty(), "retrying the state only reads: {:?}", fake.calls());
        assert!(!a.busy);
    }

    #[test]
    fn theme_preference_round_trips_through_its_file() {
        let d = std::env::temp_dir().join(format!("brewshop-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = d.join("sub/theme");
        assert_eq!(read_theme(&f), ThemePref::System);
        for p in [ThemePref::Dark, ThemePref::Light] {
            write_theme(&f, p);
            assert_eq!(read_theme(&f), p);
        }
        write_theme(&f, ThemePref::System);
        assert!(!f.exists());
        std::fs::write(d.join("junk"), "weird").unwrap();
        assert_eq!(read_theme(&d.join("junk")), ThemePref::System);
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn counting_ctx() -> (eframe::egui::Context, Arc<std::sync::atomic::AtomicUsize>) {
        let ctx = eframe::egui::Context::default();
        let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n2 = n.clone();
        ctx.set_request_repaint_callback(move |_| {
            n2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        (ctx, n)
    }

    #[test]
    fn a_worker_send_wakes_the_ui_promptly() {
        use std::sync::atomic::Ordering::SeqCst;
        let (ctx, n) = counting_ctx();
        let (tx, rx) = wake_channel(ctx);
        let t = Instant::now();
        tx.send(Msg::Done).unwrap();
        while n.load(SeqCst) == 0 {
            assert!(t.elapsed() < Duration::from_secs(2), "no wake-up");
            std::thread::sleep(Duration::from_micros(100));
        }
        println!("latenza risveglio: {:?}", t.elapsed());
        assert!(t.elapsed() < Duration::from_millis(200));
        assert!(matches!(rx.recv_timeout(Duration::from_secs(1)), Ok(Msg::Done)));
    }

    #[test]
    fn concurrent_senders_lose_nothing_and_keep_per_sender_order() {
        let (ctx, n) = counting_ctx();
        let (tx, rx) = wake_channel(ctx);
        let hs: Vec<_> = (0..4)
            .map(|t| {
                let tx = tx.clone();
                std::thread::spawn(move || (0..500).for_each(|i| tx.send(Msg::Log(format!("{t}:{i}"))).unwrap()))
            })
            .collect();
        hs.into_iter().for_each(|h| h.join().unwrap());
        let mut next = [0usize; 4];
        for _ in 0..2000 {
            let Ok(Msg::Log(l)) = rx.recv_timeout(Duration::from_secs(2)) else { panic!("message lost") };
            let (t, i) = l.split_once(':').unwrap();
            let (t, i): (usize, usize) = (t.parse().unwrap(), i.parse().unwrap());
            assert_eq!(i, next[t]);
            next[t] += 1;
        }
        assert!(rx.try_recv().is_err());
        assert!(n.load(std::sync::atomic::Ordering::SeqCst) >= 1);
    }

    #[test]
    fn the_forwarder_thread_ends_when_either_side_is_dropped() {
        let (ctx, _) = counting_ctx();
        // senders gone → the receiver sees a disconnect (the forwarder dropped its sender, so it exited)
        let (tx, rx) = wake_channel(ctx.clone());
        drop(tx);
        assert!(matches!(rx.recv_timeout(Duration::from_secs(2)), Err(std::sync::mpsc::RecvTimeoutError::Disconnected)));
        // receiver gone → the forwarder exits on its next message and further worker sends fail
        let (tx, rx) = wake_channel(ctx);
        drop(rx);
        let t = Instant::now();
        while tx.send(Msg::Done).is_ok() {
            assert!(t.elapsed() < Duration::from_secs(2), "forwarder still alive");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn idle_app() -> (App, Arc<FakeRunner>, Sender<Msg>) {
        let fake = Arc::new(FakeRunner::new(vec![], vec![]));
        let (tx, rx) = channel();
        let mut a = App::build(fake.clone(), tx.clone(), rx, true, ThemePref::System);
        a.loading = false;
        (a, fake, tx)
    }

    fn overdue(a: &mut App) {
        a.last_state = Instant::now() - Duration::from_secs(901);
    }

    /// Waits for the worker threads of a poll to settle and returns how many brew calls they made.
    fn calls_after_settling(fake: &FakeRunner) -> usize {
        std::thread::sleep(Duration::from_millis(150));
        fake.calls().len()
    }

    #[test]
    fn a_frequent_background_check_spares_the_window_its_brew_update() {
        let updates = |agent: Option<u32>| {
            let (mut a, fake, _tx) = idle_app();
            a.agent_interval = agent;
            overdue(&mut a);
            a.poll_if_due();
            calls_after_settling(&fake);
            let calls = fake.calls();
            assert!(calls.iter().any(|c| c[0] == "outdated"), "the state is read anyway: {calls:?}");
            calls.iter().filter(|c| c[0] == "update").count()
        };
        assert_eq!(updates(Some(900)), 0, "the agent updates every 15 min");
        assert_eq!(updates(None), 1, "no agent");
        assert_eq!(updates(Some(3600)), 1, "the agent is slower than the window");
    }

    #[test]
    fn offline_retries_by_itself_and_reenables_everything() {
        let (mut a, _fake, _tx) = idle_app();
        // the network is back: the next download succeeds
        a.spawn_cat = |tx, _, _| {
            let _ = tx.send(Msg::Catalog(CatalogOutcome { pkgs: None, status: CatalogStatus::Fresh }));
        };
        a.catalog_status = Some(CatalogStatus::Stale { age: Duration::from_secs(60), error: "offline".into() });
        a.net_unstable = true;
        a.busy = true; // a hung brew command must not stop the retry
        a.catalog_at = Some(Instant::now());
        assert!(a.poll_delay().is_some());
        a.poll_if_due();
        assert!(!a.retrying, "no retry before {RETRY_SECS} s");
        a.catalog_at = Some(Instant::now() - Duration::from_secs(RETRY_SECS + 1));
        a.poll_if_due();
        assert!(a.retrying && !a.loading, "the automatic retry greys out nothing");
        a.pump();
        assert_eq!(a.catalog_status, Some(CatalogStatus::Fresh));
        assert!(!a.offline() && !a.retrying && !a.net_unstable);
    }

    #[test]
    fn offline_retries_log_each_error_once_and_the_recovery_once() {
        let (mut a, _fake, tx) = idle_app();
        let send = |a: &mut App, status: CatalogStatus| {
            tx.send(Msg::Catalog(CatalogOutcome { pkgs: None, status })).unwrap();
            a.pump();
        };
        let stale = |e: &str| CatalogStatus::Stale { age: Duration::from_secs(60), error: e.into() };
        let lines = |a: &App, s: &str| a.history.iter().filter(|l| l.contains(s)).count();
        let back = t("Catalogo di nuovo disponibile", "Catalog available again");
        // a normal start says nothing
        send(&mut a, CatalogStatus::Cached { age: Duration::from_secs(60) });
        send(&mut a, CatalogStatus::Fresh);
        assert_eq!(lines(&a, "atalog") + lines(&a, back), 0, "{:?}", a.history);
        // a DNS outage retried every few seconds, then a different error
        for e in ["io: dns", "io: dns", "io: dns", "io: reset", "io: reset"] {
            send(&mut a, stale(e));
        }
        assert_eq!((lines(&a, "io: dns"), lines(&a, "io: reset")), (1, 1), "one line per distinct error: {:?}", a.history);
        send(&mut a, CatalogStatus::Fresh);
        send(&mut a, CatalogStatus::Fresh);
        assert_eq!(lines(&a, back), 1, "{:?}", a.history);
    }

    #[test]
    fn settings_files_are_replaced_whole_or_not_at_all() {
        let d = std::env::temp_dir().join(format!("brewshop-atomic-{}", std::process::id()));
        let f = d.join("sub/favorites");
        write_atomic(&f, "c:firefox").unwrap();
        write_atomic(&f, "c:chrome\nf:wget").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "c:chrome\nf:wget");
        assert_eq!(std::fs::read_dir(d.join("sub")).unwrap().count(), 1, "no temporary file left");
        // the write fails (its temporary name is taken by a folder): the old content stays
        std::fs::create_dir(d.join("sub/favorites.tmp")).unwrap();
        assert!(write_atomic(&f, "").is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "c:chrome\nf:wget");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_unfocused_window_does_not_probe_the_network() {
        let (mut a, _fake, _tx) = idle_app();
        a.spawn_probe = |tx| {
            let _ = tx.send(Msg::Reachable(false));
        };
        a.catalog_status = Some(CatalogStatus::Fresh);
        a.catalog_at = Some(Instant::now());
        a.focused = false;
        a.last_probe = Instant::now() - Duration::from_secs(RETRY_SECS + 1);
        a.poll_if_due();
        a.pump();
        assert!(!a.offline(), "no probe behind other apps");
        assert!(a.poll_delay().unwrap() > Duration::from_secs(RETRY_SECS), "no 10 s wake-up behind other apps");
        a.focused = true;
        a.poll_if_due();
        a.pump();
        assert!(a.offline(), "back in front, the probe runs again");
    }

    #[test]
    fn a_failed_probe_turns_the_dot_yellow() {
        let (mut a, _fake, _tx) = idle_app();
        a.spawn_probe = |tx| {
            let _ = tx.send(Msg::Reachable(false));
        };
        a.catalog_status = Some(CatalogStatus::Fresh);
        a.catalog_at = Some(Instant::now());
        a.poll_if_due();
        a.pump();
        assert!(!a.offline(), "no probe before {RETRY_SECS} s");
        a.last_probe = Instant::now() - Duration::from_secs(RETRY_SECS + 1);
        a.poll_if_due();
        a.pump();
        assert!(matches!(a.catalog_status, Some(CatalogStatus::Stale { .. })) && a.offline());
    }

    #[test]
    fn a_state_read_before_the_upgrade_ended_does_not_count_as_its_result() {
        let (mut a, _fake, _tx) = idle_app();
        let redis = (false, "redis".to_string());
        let services = || vec![("redis".to_string(), "started".to_string(), false)];
        a.outdated = [redis.clone()].into();
        // "Aggiorna tutto" is running; a refresh started just before it lands now, still with the old versions
        (a.busy, a.summary_pending) = (true, true);
        a.apply_state(Ok(State { outdated: [redis].into(), services: services(), ..Default::default() }));
        assert!(a.history.is_empty() && a.restart_pending.is_empty(), "mid-run state is not the result: {:?}", a.history);
        // Done, then the state read after the upgrade
        a.busy = false;
        a.apply_final_state(Ok(State { services: services(), ..Default::default() }));
        assert_eq!(a.history.len(), 1);
        assert!(a.history[0].ends_with(t("Tutto aggiornato.", "Everything is up to date.")), "{:?}", a.history);
        assert_eq!(a.restart_pending, ["redis"]);
    }

    /// A refresh that read the state during the upgrade can land after Done: only the read made once the upgrade
    /// ended (`Msg::Finished`) may say what is left and which service to restart.
    #[test]
    fn a_stale_state_arriving_after_done_is_not_the_upgrade_result() {
        let (mut a, _fake, tx) = idle_app();
        let redis = (false, "redis".to_string());
        let services = || vec![("redis".to_string(), "started".to_string(), false)];
        a.outdated = [redis.clone()].into();
        (a.busy, a.summary_pending) = (true, true);
        tx.send(Msg::Done).unwrap();
        tx.send(Msg::State(Ok(State { outdated: [redis].into(), services: services(), ..Default::default() }))).unwrap();
        tx.send(Msg::Finished(Ok(State { services: services(), ..Default::default() }))).unwrap();
        a.pump();
        let summary: Vec<_> = a.history.iter().filter(|l| l.contains("aggiorn")).collect();
        assert!(summary.len() == 1 && summary[0].ends_with("Tutto aggiornato."), "summary from the final read: {summary:?}");
        assert_eq!(a.restart_pending, ["redis"]);
        assert!(a.outdated.is_empty(), "the final state is what stays on screen");
        // a new upgrade started between Done and the old Finished keeps its own summary for later
        (a.busy, a.summary_pending) = (true, true);
        a.apply_final_state(Ok(State::default()));
        assert!(a.summary_pending && a.history.len() == 1, "{:?}", a.history);
    }

    /// A settings change reads the state again while an upgrade runs: redis is already upgraded there, wget is not yet.
    #[test]
    fn a_state_read_halfway_through_an_upgrade_does_not_lose_the_restart() {
        let (mut a, _fake, _tx) = idle_app();
        let services = || vec![("redis".to_string(), "started".to_string(), false)];
        let (redis, wget) = ((false, "redis".to_string()), (false, "wget".to_string()));
        a.outdated = [redis, wget.clone()].into();
        (a.busy, a.summary_pending) = (true, true);
        a.apply_state(Ok(State { outdated: [wget].into(), services: services(), ..Default::default() }));
        a.busy = false;
        a.apply_final_state(Ok(State { services: services(), ..Default::default() }));
        assert_eq!(a.restart_pending, ["redis"], "restart lost");
    }

    #[test]
    fn a_tap_package_follows_what_brew_says_and_an_official_one_stays() {
        let (mut a, _fake, _tx) = idle_app();
        let pkg = |name: &str, version: &str| Pkg { cask: true, name: name.into(), version: version.into(), ..Default::default() }.with_hay();
        let version = |a: &App, name: &str| a.catalog.iter().find(|p| p.name == name).unwrap().version.clone();
        let state = |v: &str| {
            let names = ["tapapp", "firefox"];
            State { installed: names.map(|n| (true, n.to_string())).into(), info: names.map(|n| pkg(n, v)).into(), ..Default::default() }
        };
        a.catalog = vec![pkg("firefox", "9")];
        a.apply_state(Ok(state("1.0")));
        a.apply_state(Ok(state("2.0")));
        assert_eq!(version(&a, "firefox"), "9", "the catalog's own entry is kept");
        assert_eq!(version(&a, "tapapp"), "2.0", "tap version");
        // the package enters the official catalog: from then on that entry counts
        a.apply_catalog(CatalogOutcome { pkgs: Some(vec![pkg("firefox", "9"), pkg("tapapp", "9")]), status: CatalogStatus::Fresh });
        a.apply_state(Ok(state("3.0")));
        assert_eq!(version(&a, "tapapp"), "9");
    }

    /// "Ancora 1 aggiornamenti" / "1 updates": the summary speaks of one update in the singular.
    #[test]
    fn the_upgrade_summary_uses_the_singular_for_one() {
        let k = |n: &str| (true, n.to_string());
        let mut lines = vec![];
        for (outdated, greedy, en) in
            [(vec!["a"], vec![], false), (vec!["a"], vec![], true), (vec!["a", "b"], vec!["b"], false), (vec!["a", "b"], vec!["b"], true)]
        {
            crate::i18n::set_en(en);
            let (mut a, _fake, _tx) = idle_app();
            a.show_greedy = true;
            a.summary_pending = true;
            let st = State { outdated: outdated.iter().map(|n| k(n)).collect(), greedy: greedy.iter().map(|n| k(n)).collect(), ..Default::default() };
            a.apply_final_state(Ok(st));
            lines.push(a.history[0].split_once(' ').unwrap().1.to_string());
        }
        crate::i18n::set_en(false);
        assert_eq!(
            lines,
            [
                "Ancora 1 aggiornamento in attesa.",
                "1 update still pending.",
                "Ancora 2 aggiornamenti in attesa, di cui 1 è un'app che si aggiorna da sola.",
                "2 updates still pending, 1 of them an app that updates itself."
            ],
            "singular"
        );
    }

    /// Ticked, then deleted by hand: "Aggiorna selezionati" must not name it (the whole command would fail).
    #[test]
    fn a_ticked_app_found_missing_is_unticked() {
        let (mut a, _fake, _tx) = idle_app();
        let (ff, zoom) = ((true, "firefox".to_string()), (true, "zoom".to_string()));
        a.picked = [ff.clone(), zoom.clone()].into();
        a.apply_state(Ok(State { outdated: [ff.clone(), zoom.clone()].into(), missing: [ff].into(), ..Default::default() }));
        assert_eq!(a.picked, [zoom].into(), "untick");
    }

    #[test]
    fn an_upgraded_running_service_asks_for_a_restart() {
        let (mut a, fake, _tx) = idle_app();
        a.outdated = [(false, "redis".to_string()), (false, "pg".to_string())].into();
        a.summary_pending = true;
        let services = vec![("redis".to_string(), "started".to_string(), false), ("pg".to_string(), "none".to_string(), false)];
        a.apply_final_state(Ok(State { services, ..Default::default() }));
        assert_eq!(a.restart_pending, ["redis"], "pg was upgraded too, but it is not running");
        a.apply(Intent::SkipRestart("redis".into()));
        assert!(a.restart_pending.is_empty());
        a.restart_pending = vec!["redis".into()];
        a.busy = true;
        a.apply(Intent::RestartService("redis".into()));
        assert_eq!(a.restart_pending, ["redis"], "ignored while busy, not lost");
        a.busy = false;
        a.apply(Intent::RestartService("redis".into()));
        settle(&mut a);
        assert!(a.restart_pending.is_empty());
        assert_eq!(brew_calls(&fake), [["services", "restart", "redis"]]);
    }

    #[test]
    fn ignored_updates_leave_the_list_and_upgrade_all_names_the_rest() {
        let (mut a, fake, _tx) = idle_app();
        let k = |n: &str| (true, n.to_string());
        a.catalog = ["firefox", "slack", "zoom"].iter().map(|n| Pkg { cask: true, name: n.to_string(), ..Default::default() }.with_hay()).collect();
        a.ignored.insert(k("slack"), "2".into()); // not through the intent: it would write the real file
        let st = State {
            outdated: [k("firefox"), k("slack"), k("zoom")].into(),
            outdated_ver: [(k("slack"), ("1".to_string(), "2".to_string()))].into(),
            ..Default::default()
        };
        a.apply_state(Ok(st));
        assert_eq!((a.hidden.clone(), a.count(&a.outdated)), (vec![k("slack")], 2));
        a.apply(Intent::UpgradeAll);
        settle(&mut a);
        a.outdated = [k("firefox"), k("zoom")].into(); // the fake state read may have emptied it
        a.apply(Intent::ToggleUpdate(2));
        a.apply(Intent::ToggleUpdate(0));
        a.apply(Intent::ToggleUpdate(0));
        assert_eq!(a.picked, [k("zoom")].into());
        a.apply(Intent::UpgradeSelected);
        settle(&mut a);
        assert_eq!(brew_calls(&fake), [vec!["upgrade", "firefox", "zoom"], vec!["upgrade", "zoom"]]);
        assert_eq!(parse_ignored("c:slack 2\nf:wget\njunk"), [(k("slack"), "2".to_string()), ((false, "wget".to_string()), String::new())].into());
    }

    #[test]
    fn taps_are_added_from_the_field_and_removed_in_two_steps() {
        let (mut a, fake, _tx) = idle_app();
        a.apply(Intent::TapInput("not a tap".into()));
        a.apply(Intent::AddTap);
        assert!(!a.busy && a.log.len() == 1, "refused and reported: {:?}", a.log);
        a.apply(Intent::TapInput(" user/repo ".into()));
        a.apply(Intent::AddTap);
        settle(&mut a);
        assert!(a.tap_input.is_empty());
        a.apply(Intent::ArmUntap("user/repo".into()));
        assert_eq!(brew_calls(&fake), [["tap", "user/repo"]], "arming runs nothing");
        a.apply(Intent::Disarm);
        assert!(a.confirm_untap.is_none());
        a.apply(Intent::Untap("user/repo".into()));
        settle(&mut a);
        assert_eq!(brew_calls(&fake), [["tap", "user/repo"], ["untap", "user/repo"]]);
    }

    #[test]
    fn working_anyway_reenables_network_actions_until_the_catalog_is_fresh() {
        let (mut a, _fake, _tx) = idle_app();
        a.catalog_status = Some(CatalogStatus::Unavailable { error: "x".into() });
        assert!(a.offline());
        a.apply(Intent::IgnoreOffline);
        assert!(!a.offline() && a.catalog_down(), "actions are back, the automatic retry still sees the catalog down");
        a.outdated = [(false, "wget".to_string())].into();
        a.apply(Intent::UpgradeAll);
        assert!(a.busy);
        a.apply_catalog(CatalogOutcome { pkgs: None, status: CatalogStatus::Fresh });
        assert!(!a.ignore_offline);
    }

    #[test]
    fn closing_during_an_operation_is_confirmed_and_cancel_reaches_the_runner() {
        let (mut a, fake, tx) = idle_app();
        a.busy = true;
        a.confirm_quit = true;
        a.apply(Intent::StayOpen);
        assert!(!a.confirm_quit && !a.quit);
        a.apply(Intent::Cancel);
        assert!(!fake.take_cancelled(), "the fake has nothing running; the call must simply not panic");
        a.confirm_quit = true;
        tx.send(Msg::Done).unwrap();
        a.pump();
        assert!(!a.confirm_quit, "the question disappears when the operation ends by itself");
        a.apply(Intent::QuitAnyway);
        assert!(a.quit);
    }

    #[test]
    fn offline_blocks_network_work_and_wakes_up_to_retry() {
        let (mut a, fake, _tx) = idle_app();
        a.catalog_status = Some(CatalogStatus::Unavailable { error: "offline".into() });
        a.catalog_at = Some(Instant::now());
        assert!(a.offline());
        a.apply(Intent::UpgradeAll);
        a.apply(Intent::Reload);
        assert!(!a.busy && !a.loading && calls_after_settling(&fake) == 0);
        // the next wake-up is the catalog retry, not the 15 min state poll
        assert!(a.poll_delay().unwrap() <= Duration::from_secs(RETRY_SECS));
        a.catalog_status = Some(CatalogStatus::Fresh);
        assert!(!a.offline());
    }

    #[test]
    fn network_flag_follows_the_last_download_and_can_be_dismissed() {
        let (mut a, _fake, tx) = idle_app();
        tx.send(Msg::Network(true)).unwrap();
        a.pump();
        assert!(a.net_unstable);
        a.apply(Intent::DismissNetwork);
        assert!(!a.net_unstable);
        tx.send(Msg::Network(true)).unwrap();
        tx.send(Msg::Network(false)).unwrap();
        a.pump();
        assert!(!a.net_unstable);
    }

    #[test]
    fn pump_applies_done_and_state_without_any_rendering() {
        let (mut a, _fake, tx) = idle_app();
        a.busy = true;
        tx.send(Msg::Log("x".into())).unwrap();
        tx.send(Msg::State(Ok(crate::brew::State { installed: [(false, "wget".to_string())].into(), ..Default::default() }))).unwrap();
        tx.send(Msg::Done).unwrap();
        a.pump();
        assert!(!a.busy);
        assert_eq!(a.installed.len(), 1);
        assert_eq!(a.log, vec!["x".to_string()]);
    }

    #[test]
    fn pump_alone_never_polls_so_a_hidden_window_does_not() {
        let (mut a, fake, _tx) = idle_app();
        overdue(&mut a);
        a.pump();
        assert_eq!(calls_after_settling(&fake), 0, "the hidden-window path (pump only) must not start a poll");
    }

    #[test]
    fn no_poll_before_the_interval() {
        let (mut a, fake, _tx) = idle_app();
        a.poll_if_due();
        assert_eq!(calls_after_settling(&fake), 0);
    }

    #[test]
    fn an_overdue_poll_runs_exactly_once() {
        let (mut a, fake, _tx) = idle_app();
        overdue(&mut a);
        a.poll_if_due();
        let once = calls_after_settling(&fake);
        assert!(once > 0, "poll did not run");
        a.poll_if_due();
        a.poll_if_due();
        assert_eq!(calls_after_settling(&fake), once, "a second poll was started");
        assert!(a.last_state.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn no_poll_while_busy_or_loading() {
        for (busy, loading) in [(true, false), (false, true), (true, true)] {
            let (mut a, fake, _tx) = idle_app();
            (a.busy, a.loading) = (busy, loading);
            overdue(&mut a);
            a.poll_if_due();
            assert_eq!(calls_after_settling(&fake), 0, "busy={busy} loading={loading}");
            assert_eq!(a.poll_delay(), None);
        }
    }

    #[test]
    fn returning_to_visible_after_a_long_hide_polls_once_and_applies_pending_work() {
        let (mut a, fake, tx) = idle_app();
        a.busy = true;
        overdue(&mut a);
        tx.send(Msg::Done).unwrap();
        a.pump(); // hidden: the worker result is recorded, nothing else happens
        assert!(!a.busy);
        assert_eq!(calls_after_settling(&fake), 0);
        a.pump(); // first frame back: pump (idempotent) then the poll check
        a.poll_if_due();
        let once = calls_after_settling(&fake);
        assert!(once > 0);
        a.poll_if_due();
        assert_eq!(calls_after_settling(&fake), once);
    }

    #[test]
    fn a_silent_refresh_with_a_failing_update_shows_no_banner_and_updates_the_state() {
        let fake = Arc::new(FakeRunner::new(vec![], crate::brew::tests::GOOD.to_vec()));
        let (tx, rx) = channel();
        let mut a = App::build(fake.clone(), tx, rx, true, ThemePref::System);
        a.loading = false;
        overdue(&mut a);
        a.poll_if_due();
        assert!(a.refreshing);
        let t = Instant::now();
        while a.refreshing {
            assert!(t.elapsed() < Duration::from_secs(5));
            a.pump();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(a.state_error.is_none() && !a.activity_open && !a.busy && a.installed.contains(&(false, "wget".to_string())));
        assert_eq!(brew_calls(&fake), [["update", "-q"]]);
    }

    #[test]
    fn returning_to_the_window_refreshes_only_when_stale_and_idle() {
        let (mut a, fake, _tx) = idle_app();
        a.focus_changed(false);
        a.focus_changed(true);
        assert!(!a.refreshing && calls_after_settling(&fake) == 0, "fresh state: nothing");
        for (busy, refreshing) in [(true, false), (false, true)] {
            let (mut a, fake, _tx) = idle_app();
            (a.busy, a.refreshing) = (busy, refreshing);
            a.last_state = Instant::now() - Duration::from_secs(FOCUS_SECS + 1);
            a.focus_changed(false);
            a.focus_changed(true);
            assert_eq!(calls_after_settling(&fake), 0, "busy={busy} refreshing={refreshing}");
        }
        a.last_state = Instant::now() - Duration::from_secs(FOCUS_SECS + 1);
        a.focus_changed(true);
        assert!(!a.refreshing, "no transition: still focused");
        a.focus_changed(false);
        a.spawn_cat = |_, _, _| {};
        a.catalog_at = Some(Instant::now() - Duration::from_secs(3601));
        a.focus_changed(true);
        assert!(a.refreshing && a.retrying && !a.loading);
        assert!(calls_after_settling(&fake) > 0);
        a.focus_changed(false);
        a.focus_changed(true);
        assert!(a.last_state.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn offline_the_automatic_refresh_reads_the_state_without_brew_update() {
        let (mut a, fake, _tx) = idle_app();
        a.spawn_cat = |_, _, _| {};
        a.catalog_status = Some(CatalogStatus::Unavailable { error: "offline".into() });
        a.catalog_at = Some(Instant::now());
        overdue(&mut a);
        a.poll_if_due();
        assert!(!a.refreshing && calls_after_settling(&fake) > 0);
        assert!(brew_calls(&fake).is_empty(), "no update offline");
        a.ignore_offline = true;
        overdue(&mut a);
        a.poll_if_due();
        assert!(a.refreshing);
        calls_after_settling(&fake);
        assert_eq!(brew_calls(&fake), [["update", "-q"]]);
    }

    #[test]
    fn the_next_wake_up_is_the_time_actually_left_clamped_to_one_second_and_the_interval() {
        let (mut a, _fake, _tx) = idle_app();
        let d = a.poll_delay().unwrap();
        assert!(d > Duration::from_secs(890) && d <= Duration::from_secs(POLL_SECS), "{d:?}");
        a.last_state = Instant::now() - Duration::from_millis(899_500);
        assert_eq!(a.poll_delay(), Some(Duration::from_secs(1)));
        overdue(&mut a);
        assert_eq!(a.poll_delay(), Some(Duration::from_secs(1)));
    }
}
