use crate::catalog::{CatalogOutcome, UreqSource, add_popularity, cache_dir, load_catalog};
use crate::i18n::t;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::Sender;

pub type Key = (bool, String); // (is_cask, name)

/// The user's home; never a relative path (with HOME unset every file below it would land in the current directory).
pub fn home() -> PathBuf {
    #[cfg(test)]
    return test_home();
    #[cfg(not(test))]
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map_or_else(|| "/nonexistent".into(), PathBuf::from)
}

/// Tests never touch the real home: settings, lock, caches and the LaunchAgent go to a folder of this test process.
#[cfg(test)]
pub fn test_home() -> PathBuf {
    std::env::temp_dir().join(format!("brewshop-test-home-{}", std::process::id()))
}

// few, short-lived messages: boxing the state would only add noise
#[allow(clippy::large_enum_variant)]
pub enum Msg {
    Catalog(CatalogOutcome),
    State(Result<State, String>), // Err: Homebrew could not be read; the GUI keeps the last good state
    Uses(String, Vec<String>),    // formula, installed packages that depend on it
    Log(String),
    Network(bool),                                  // a download command finished: true if it hit network errors, even recovered ones
    Reachable(bool),                                // the periodic connectivity probe: can the catalog server be reached?
    Icon(String, Option<eframe::egui::ColorImage>), // hostname, decoded favicon
    Refreshed,                                      // a silent refresh sent its last state
    Done,
    Finished(Result<State, String>), // the state read once a command sequence ended (after `Done`, same thread)
}

/// Everything that talks to Homebrew goes through this trait, so tests never touch the real installation.
pub trait BrewRunner: Send + Sync {
    /// Run `brew <args>`, feeding merged stdout+stderr lines to `line`; true if it exited successfully.
    fn run(&self, args: &[String], line: &mut dyn FnMut(String)) -> bool;
    /// Run `brew <args>` and capture stdout (None if brew could not be started).
    fn output(&self, args: &[&str]) -> Option<Vec<u8>>;
    /// Like `run`, but the child also holds `lock` (an open file with a flock): the lock then lasts as long as the
    /// child tree keeps it open, even if this process dies first. Runners that spawn nothing just ignore it.
    fn run_holding(&self, args: &[String], line: &mut dyn FnMut(String), _lock: &File) -> bool {
        self.run(args, line)
    }
    fn output_holding(&self, args: &[&str], _lock: &File) -> Option<Vec<u8>> {
        self.output(args)
    }
    /// Stop the `run` in progress (or the wait for its lock). Runners that spawn nothing have nothing to stop.
    fn cancel(&self) {}
    /// Whether `cancel` was called since the last time this was asked; asking clears it.
    fn take_cancelled(&self) -> bool {
        false
    }
}

impl<T: BrewRunner + ?Sized> BrewRunner for Arc<T> {
    fn cancel(&self) {
        (**self).cancel()
    }
    fn take_cancelled(&self) -> bool {
        (**self).take_cancelled()
    }
    fn run(&self, args: &[String], line: &mut dyn FnMut(String)) -> bool {
        (**self).run(args, line)
    }
    fn output(&self, args: &[&str]) -> Option<Vec<u8>> {
        (**self).output(args)
    }
    fn run_holding(&self, args: &[String], line: &mut dyn FnMut(String), lock: &File) -> bool {
        (**self).run_holding(args, line, lock)
    }
    fn output_holding(&self, args: &[&str], lock: &File) -> Option<Vec<u8>> {
        (**self).output_holding(args, lock)
    }
}

/// `override_path` (BREWSHOP_BREW) wins, then the first candidate that exists.
pub fn find_brew(override_path: Option<String>, candidates: &[&str]) -> Option<String> {
    override_path.or_else(|| candidates.iter().find(|p| Path::new(p).exists()).map(|p| p.to_string()))
}

/// Whether brew may refresh its metadata on its own before running a command.
/// Not the same as the local state refresh (`load_state`, read-only) nor as an explicit `brew update`.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum AutoUpdate {
    /// `HOMEBREW_NO_AUTO_UPDATE=1` on the child: reads, uninstall, pin, services, cleanup, doctor, bundle dump, unknown verbs.
    Suppress,
    /// Leave brew's default: install/upgrade need a fresh index; `update` is the explicit refresh itself.
    Default,
}

/// The single place that decides the policy, by operation. Add a verb here only if it needs a fresh index.
pub fn auto_update_policy<S: AsRef<str>>(args: &[S]) -> AutoUpdate {
    match args.first().map(AsRef::as_ref) {
        Some("install" | "upgrade" | "reinstall" | "update") => AutoUpdate::Default,
        Some("bundle") if !matches!(args.get(1).map(AsRef::as_ref), Some("dump" | "check" | "list")) => AutoUpdate::Default,
        _ => AutoUpdate::Suppress,
    }
}

pub struct RealRunner {
    brew: String,
    askpass: Option<PathBuf>,
    running: std::sync::Mutex<Option<u32>>, // process group of the `run` in progress
    cancelled: std::sync::atomic::AtomicBool,
}

impl RealRunner {
    pub fn new() -> Self {
        // BREWSHOP_BREW lets a developer swap in a fake brew
        let brew =
            find_brew(std::env::var("BREWSHOP_BREW").ok(), &["/opt/homebrew/bin/brew", "/usr/local/bin/brew"]).unwrap_or_else(|| "/usr/local/bin/brew".into());
        // no terminal in a GUI: let sudo ask for the password through a macOS dialog (see install.sh)
        let askpass = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.parent()?.join("Resources/askpass.sh"))).filter(|p| p.exists());
        Self { brew, askpass, running: Default::default(), cancelled: Default::default() }
    }
}

#[cfg(test)]
impl RealRunner {
    /// A runner pointed at a throwaway script instead of Homebrew.
    pub fn for_test(brew: &str) -> Self {
        Self { brew: brew.into(), askpass: None, running: Default::default(), cancelled: Default::default() }
    }
}

impl RealRunner {
    /// Every brew process starts here, so the auto-update policy applies to `run` and `output` alike.
    /// Env is set on the child only; the user's environment is untouched.
    fn command<S: AsRef<str>>(&self, args: &[S]) -> Command {
        if let [only] = args
            && only.as_ref() == AUTH
        {
            // -k: a cached sudo ticket must not let it pass, the password is asked every time
            let mut c = Command::new("/usr/bin/sudo");
            c.args(["-A", "-k", "/usr/bin/true"]);
            return c;
        }
        if let [first, name] = args
            && first.as_ref() == RECLAIM
        {
            let cellar = Path::new(&self.brew).parent().and_then(Path::parent).unwrap_or(Path::new("/opt/homebrew")).join("Cellar");
            let mut c = Command::new("/usr/bin/sudo");
            c.arg("-A").arg("/usr/sbin/chown").arg("-R").arg(current_uid()).arg(cellar.join(name.as_ref()));
            return c;
        }
        let (sudo, args) = match args.split_first() {
            Some((first, rest)) if first.as_ref() == SUDO => (true, rest),
            _ => (false, args),
        };
        let mut cmd = if sudo {
            let mut c = Command::new("/usr/bin/sudo");
            c.arg("-A").arg(&self.brew);
            c
        } else {
            Command::new(&self.brew)
        };
        cmd.args(args.iter().map(AsRef::as_ref));
        if auto_update_policy(args) == AutoUpdate::Suppress {
            cmd.env("HOMEBREW_NO_AUTO_UPDATE", "1");
        }
        cmd
    }
}

impl RealRunner {
    /// stdin for the child: a dup of the lock file (same open file description, so same flock; the dup has no
    /// CLOEXEC, the original keeps it). BrewShop leaves the position at the end, so reads from it give EOF.
    fn stdin_for(lock: Option<&File>) -> std::io::Result<Option<Stdio>> {
        lock.map(|f| f.try_clone().map(Stdio::from)).transpose()
    }

    fn run_with(&self, args: &[String], line: &mut dyn FnMut(String), lock: Option<&File>) -> bool {
        let stdin = match Self::stdin_for(lock) {
            Ok(s) => s,
            Err(e) => {
                line(format!("error: {e}"));
                return false;
            }
        };
        // one pipe for stdout and stderr, no shell involved: args reach brew as plain argv
        let (reader, out, err) = match std::io::pipe().and_then(|(r, w)| Ok((r, w.try_clone()?, w))) {
            Ok(p) => p,
            Err(e) => {
                line(format!("error: {e}"));
                return false;
            }
        };
        let mut cmd = self.command(args);
        cmd.stdout(out).stderr(err);
        if let Some(s) = stdin {
            cmd.stdin(s);
        }
        // cleanup/uninstall must not silently uninstall unused dependencies (openssl, python...)
        cmd.env("HOMEBREW_NO_AUTOREMOVE", "1");
        // brew's own defaults keep the API data fresh (every 450s) and run a full update once a day
        cmd.env("HOMEBREW_NO_ENV_HINTS", "1");
        if let Some(a) = &self.askpass {
            cmd.env("SUDO_ASKPASS", a);
        }
        // its own process group: `cancel` must also reach what brew started (curl, ruby, installers)
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let child = cmd.spawn();
        drop(cmd); // closes our copies of the write ends, otherwise the reader never sees EOF
        match child {
            Ok(mut c) => {
                *self.running.lock().unwrap() = Some(c.id());
                // bytes, not `lines()`: one non-UTF-8 byte would end the loop and close the pipe, killing brew with SIGPIPE
                let (mut reader, mut buf) = (BufReader::new(reader), vec![]);
                while reader.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
                    line(String::from_utf8_lossy(&buf).trim_end_matches(['\n', '\r']).to_string());
                    buf.clear();
                }
                let ok = c.wait().is_ok_and(|s| s.success());
                *self.running.lock().unwrap() = None;
                ok
            }
            Err(e) => {
                line(format!("error: {e}"));
                false
            }
        }
    }

    fn output_with(&self, args: &[&str], lock: Option<&File>) -> Option<Vec<u8>> {
        let mut cmd = self.command(args);
        if let Some(s) = Self::stdin_for(lock).ok()? {
            cmd.stdin(s);
        }
        // a failing brew is an error, not an empty answer
        cmd.output().ok().filter(|o| o.status.success()).map(|o| o.stdout)
    }
}

impl BrewRunner for RealRunner {
    fn run(&self, args: &[String], line: &mut dyn FnMut(String)) -> bool {
        self.run_with(args, line, None)
    }
    fn output(&self, args: &[&str]) -> Option<Vec<u8>> {
        self.output_with(args, None)
    }
    fn run_holding(&self, args: &[String], line: &mut dyn FnMut(String), lock: &File) -> bool {
        self.run_with(args, line, Some(lock))
    }
    fn output_holding(&self, args: &[&str], lock: &File) -> Option<Vec<u8>> {
        self.output_with(args, Some(lock))
    }
    /// SIGTERM to the whole group. A command running as root (sudo) can't be signalled by the user: it just finishes.
    fn cancel(&self) {
        if let Some(pgid) = *self.running.lock().unwrap() {
            self.cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = Command::new("/bin/kill").arg("-TERM").arg(format!("-{pgid}")).output();
        }
    }
    fn take_cancelled(&self) -> bool {
        self.cancelled.swap(false, std::sync::atomic::Ordering::SeqCst)
    }
}

/// Package identifiers: formula/cask tokens (`openssl@3`, `gcc@12`, `c++`) and tap paths (`user/repo/name`).
/// Rejects anything that could be read as an option or a path escape.
pub fn validate_pkg(name: &str) -> Result<&str, String> {
    let ok = !name.is_empty()
        && name.len() <= 128
        && !name.starts_with(['-', '/'])
        && !name.contains("..")
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "@+._-/".contains(c));
    if ok { Ok(name) } else { Err(crate::tf!("Nome pacchetto non valido: {name:?}", "Invalid package name: {name:?}")) }
}

pub fn action_args(verb: &str, cask: bool, name: String) -> Result<Vec<String>, String> {
    if !matches!(verb, "install" | "upgrade" | "reinstall" | "uninstall" | "zap" | "pin" | "unpin") {
        return Err(crate::tf!("Operazione non valida: {verb:?}", "Invalid operation: {verb:?}"));
    }
    validate_pkg(&name)?;
    let mut args = vec![if verb == "zap" { "uninstall" } else { verb }.to_string()];
    if cask {
        args.push("--cask".into());
    }
    if verb == "zap" {
        args.push("--zap".into());
    }
    // without it brew removes only the linked version and skips a pinned formula, yet exits 0
    if verb == "uninstall" && !cask {
        args.push("--force".into());
    }
    args.push(name);
    Ok(args)
}

/// `brew upgrade <names>`: only what was chosen (a selection, or everything but the ignored updates).
/// ponytail: names are not split by kind; if a formula and a cask share a name brew picks the formula.
pub fn upgrade_args<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<Vec<String>, String> {
    let mut names = names.into_iter().map(|n| validate_pkg(n).map(String::from)).collect::<Result<Vec<_>, _>>()?;
    if names.is_empty() {
        return Err(t("Nessun pacchetto da aggiornare.", "No package to upgrade.").into());
    }
    names.sort();
    Ok([vec!["upgrade".to_string()], names].concat())
}

/// `brew tap user/repo` / `brew untap user/repo`.
pub fn tap_args(verb: &str, name: &str) -> Result<Vec<String>, String> {
    if !matches!(verb, "tap" | "untap") {
        return Err(crate::tf!("Operazione non valida: {verb:?}", "Invalid operation: {verb:?}"));
    }
    if name.split('/').count() != 2 || name.split('/').any(str::is_empty) {
        return Err(crate::tf!("Nome del tap non valido (atteso utente/repo): {name:?}", "Invalid tap name (expected user/repo): {name:?}"));
    }
    Ok(vec![verb.into(), validate_pkg(name)?.into()])
}

/// `root`: the service is a system daemon, so the command goes through `sudo -A` (the askpass dialog), like `sudo brew services`.
pub fn services_args(verb: &str, name: &str, root: bool) -> Result<Vec<String>, String> {
    if !matches!(verb, "start" | "stop" | "restart") {
        return Err(crate::tf!("Operazione non valida: {verb:?}", "Invalid operation: {verb:?}"));
    }
    let args = vec!["services".into(), verb.into(), validate_pkg(name)?.into()];
    Ok(if root { [vec![SUDO.to_string()], args].concat() } else { args })
}

/// First arg marking a command that runs as `sudo -A brew ...`; never passed to brew itself.
pub const SUDO: &str = "sudo";

/// `[AUTH]` only checks the administrator password, before downloading an unsafe package.
pub const AUTH: &str = "auth";

/// `[RECLAIM, name]` runs `sudo -A chown -R <user> <prefix>/Cellar/<name>`: `sudo brew services start` hands the keg
/// to root (services/cli.rb `take_root_ownership?`), and brew, which refuses to run as root, can't delete it after.
pub const RECLAIM: &str = "reclaim";

/// A user LaunchAgent left by a non-sudo `brew services start` blocks the root daemon with the same label
/// ("Bootstrap failed: 5"): unload and delete it before managing the service as root. Returns what was removed.
fn clear_user_agents(agents: &Path, name: &str) -> Vec<PathBuf> {
    service_plists(agents, name)
        .into_iter()
        .filter(|p| {
            #[cfg(not(test))]
            let _ = Command::new("/bin/launchctl").arg("bootout").arg(format!("gui/{}", current_uid())).arg(p).output();
            std::fs::remove_file(p).is_ok()
        })
        .collect()
}

/// Homebrew's launchd plists for `name` in `dir`. Only brew's own label prefixes: `clear_user_agents` deletes what
/// this returns, and `com.vendor.<name>.plist` is somebody else's file.
fn service_plists(dir: &Path, name: &str) -> Vec<PathBuf> {
    ["homebrew.mxcl.", "sh.brew."].iter().map(|p| dir.join(format!("{p}{name}.plist"))).filter(|p| p.exists()).collect()
}

/// brew's `user` field says who runs it *now*: after a non-sudo start it's the user even though a root daemon
/// exists. A plist in /Library/LaunchDaemons is the reliable sign of a system service.
/// brew without sudo can't see system daemons and reports them as "none": ask launchd (readable without root).
/// `opts`: Homebrew `opt` dirs; the installed formula (`opt/<name>/.brew/<name>.rb`) declares `require_root true`
/// even while the service is stopped and its daemon plist is gone.
fn mark_system_daemons(services: &mut [(String, String, bool)], daemons: &Path, opts: &[&Path], running: &dyn Fn(&str) -> bool) {
    for s in services.iter_mut() {
        let plists = service_plists(daemons, &s.0);
        s.2 |= !plists.is_empty() || opts.iter().any(|o| requires_root(&o.join(&s.0).join(".brew").join(format!("{}.rb", s.0))));
        if s.1 == "none" && plists.iter().filter_map(|p| p.file_stem()).any(|l| running(&l.to_string_lossy())) {
            s.1 = "started".into();
        }
    }
}

fn requires_root(formula: &Path) -> bool {
    std::fs::read_to_string(formula).is_ok_and(|f| f.lines().any(|l| l.trim() == "require_root true"))
}

fn system_job_running(label: &str) -> bool {
    Command::new("/bin/launchctl")
        .arg("print")
        .arg(format!("system/{label}"))
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim() == "state = running"))
}

pub fn current_uid() -> String {
    Command::new("/usr/bin/id").arg("-u").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

fn brew_lines(runner: &dyn BrewRunner, args: &[&str]) -> Option<Vec<String>> {
    runner.output(args).map(|o| String::from_utf8_lossy(&o).lines().map(String::from).collect())
}

#[derive(Default, Debug)]
pub struct State {
    pub installed: HashSet<Key>,
    pub installed_ver: HashMap<Key, String>, // newest installed version, from `brew list --versions`
    pub outdated: HashSet<Key>,
    pub outdated_ver: HashMap<Key, (String, String)>, // installed -> available version, when brew reports them
    pub greedy: HashSet<Key>,                         // outdated only with --greedy (apps that update themselves); also in `outdated`
    pub info: Vec<crate::catalog::Pkg>,               // details of what is installed, from brew itself (covers third-party taps)
    pub taps: Vec<String>,
    pub missing: HashSet<Key>,                 // casks whose app is no longer where brew put it (see `missing_apps`)
    pub apps: HashMap<String, PathBuf>,        // where each installed app can be opened from (see `app_paths`)
    pub leaves: HashSet<String>,               // formulae installed on request, not as dependencies
    pub pinned: HashSet<String>,               // formulae excluded from upgrades
    pub services: Vec<(String, String, bool)>, // (name, status, runs as root)
}

impl State {
    /// Updates the user chose to skip stay hidden while the available version is still the one they ignored.
    /// Returns what was hidden.
    pub fn drop_ignored(&mut self, ignored: &HashMap<Key, String>) -> Vec<Key> {
        let available = |k: &Key| self.outdated_ver.get(k).map_or("", |v| v.1.as_str());
        let mut hit: Vec<Key> = self.outdated.iter().filter(|k| ignored.get(*k).is_some_and(|v| v == available(k))).cloned().collect();
        hit.sort();
        for k in &hit {
            self.outdated.remove(k);
            self.greedy.remove(k);
        }
        hit
    }

    /// Forget the apps that update themselves: they stop counting as outdated (the default, see `show_greedy`).
    pub fn drop_greedy(&mut self) {
        for k in self.greedy.drain() {
            self.outdated.remove(&k);
            self.outdated_ver.remove(&k);
        }
    }
}

pub fn parse_services(json: &[u8]) -> Vec<(String, String, bool)> {
    serde_json::from_slice::<Vec<serde_json::Value>>(json)
        .unwrap_or_default()
        .iter()
        .filter_map(|s| Some((s["name"].as_str()?.to_string(), s["status"].as_str().unwrap_or("?").to_string(), s["user"] == "root")))
        .collect()
}

/// installed -> available version
type Versions = HashMap<Key, (String, String)>;

fn parse_outdated(json: &[u8]) -> Result<(HashSet<Key>, Versions), serde_json::Error> {
    let v: serde_json::Value = serde_json::from_slice(json)?;
    let (mut out, mut ver) = (HashSet::new(), HashMap::new());
    for (cask, field) in [(false, "formulae"), (true, "casks")] {
        for p in v[field].as_array().into_iter().flatten() {
            // a pinned formula is skipped by `brew upgrade`: listing it would nag forever about an update that can't happen
            if let Some(n) = p["name"].as_str().filter(|_| p["pinned"] != true) {
                // formulae list installed versions as an array, casks as a string
                let old = p["installed_versions"].as_array().and_then(|a| a.last()).or(Some(&p["installed_versions"])).and_then(|x| x.as_str());
                // brew 7 flags an auto_updates cask whose Info.plist version looks older than the cask's (e.g. DataGrip
                // "DB-263…"): upgrading reinstalls the same version, so it would stay "outdated" forever
                if old.is_some() && old == p["current_version"].as_str() {
                    continue;
                }
                out.insert((cask, n.to_string()));
                if let (Some(old), Some(new)) = (old, p["current_version"].as_str()) {
                    ver.insert((cask, n.to_string()), (old.to_string(), new.to_string()));
                }
            }
        }
    }
    Ok((out, ver))
}

/// The app names in a list of cask artifacts: "app": ["Src.app"] or ["Src.app", {"target": "Dst.app"}].
fn app_names(artifacts: &serde_json::Value) -> Vec<String> {
    artifacts
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["app"].as_array())
        .filter_map(|a| a.get(1).and_then(|t| t["target"].as_str()).or(a.first()?.as_str()))
        .map(str::to_string)
        .collect()
}

/// Casks whose `app` artifacts are all gone (deleted by hand, e.g. App Cleaner): brew still lists them as installed
/// and outdated, but upgrading fails with "App source ... is not there".
/// `caskrooms`: where to find each cask's saved config, which says the app folder it was installed to (`--appdir`),
/// and its install receipt, which names the apps of the installed version.
fn missing_apps(json: &[u8], dirs: &[PathBuf], caskrooms: &[&Path]) -> HashSet<Key> {
    let v: serde_json::Value = serde_json::from_slice(json).unwrap_or_default();
    let mut out = HashSet::new();
    for c in v["casks"].as_array().into_iter().flatten() {
        let token = c["token"].as_str();
        let (apps, own) = cask_apps(c, caskrooms);
        let gone = !apps.is_empty() && apps.iter().all(|a| dirs.iter().chain(&own).all(|d| !d.join(a).exists()));
        if let (true, Some(t)) = (gone, token) {
            out.insert((true, t.to_string()));
        }
    }
    out
}

/// The app names of an installed cask and the app folder of its own, if it has one.
fn cask_apps(c: &serde_json::Value, caskrooms: &[&Path]) -> (Vec<String>, Option<PathBuf>) {
    // the token becomes a path: only a plain name
    let room = c["token"].as_str().filter(|t| validate_pkg(t).is_ok() && !t.contains('/'));
    // `brew info` describes the newest cask, whose app may have been renamed since install (etcher:
    // balenaEtcher.app -> Etcher.app); brew uninstalls with the receipt's list, so trust that first
    let receipt = room.and_then(|t| caskrooms.iter().find_map(|r| cask_receipt_apps(&r.join(t))));
    let apps = receipt.unwrap_or_else(|| app_names(&c["artifacts"]));
    let own = room.and_then(|t| caskrooms.iter().find_map(|r| cask_appdir(&r.join(t))));
    (apps, own)
}

/// Where to open each installed app from: the first of its apps that is really on disk.
fn app_paths(json: &[u8], dirs: &[PathBuf], caskrooms: &[&Path]) -> HashMap<String, PathBuf> {
    let v: serde_json::Value = serde_json::from_slice(json).unwrap_or_default();
    let found = v["casks"].as_array().into_iter().flatten().filter_map(|c| {
        let (apps, own) = cask_apps(c, caskrooms);
        let path = apps.iter().flat_map(|a| own.iter().chain(dirs).map(move |d| d.join(a))).find(|p| p.exists())?;
        Some((c["token"].as_str()?.to_string(), path))
    });
    found.collect()
}

/// The apps of the installed version, from `.metadata/INSTALL_RECEIPT.json`. `None` when the file is missing,
/// unreadable or names no app (then the current cask definition is used).
fn cask_receipt_apps(cask: &Path) -> Option<Vec<String>> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(cask.join(".metadata/INSTALL_RECEIPT.json")).ok()?).ok()?;
    Some(app_names(&v["uninstall_artifacts"])).filter(|a| !a.is_empty())
}

/// The app folder brew used for an installed cask, from its `.metadata/config.json` (cask/config.rb: explicit, then
/// env, then default). `None` when the file is missing or unreadable.
fn cask_appdir(cask: &Path) -> Option<PathBuf> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(cask.join(".metadata/config.json")).ok()?).ok()?;
    let dir = ["explicit", "env", "default"].iter().find_map(|l| v[l]["appdir"].as_str())?;
    Some(dir.strip_prefix("~/").map_or_else(|| PathBuf::from(dir), |rest| home().join(rest)))
}

/// Reads the whole local state. `Err` means Homebrew could not be read (missing, failing, unparsable output): an
/// installation that is really empty is `Ok` with empty sets. Services are best-effort (the tap may be absent).
pub fn load_state(runner: &dyn BrewRunner) -> Result<State, String> {
    // each brew call boots Ruby (~1s): run them side by side
    std::thread::scope(|s| {
        let lines = |args: &'static [&'static str]| s.spawn(move || brew_lines(runner, args));
        let formulae = lines(&["list", "--formula", "--versions"]);
        let casks = lines(&["list", "--cask", "--versions"]);
        let leaves = lines(&["leaves"]);
        let pinned = lines(&["list", "--pinned"]);
        let taps = lines(&["tap"]);
        let outdated = s.spawn(|| runner.output(&["outdated", "--json=v2"]));
        // not plain --greedy: that also lists `version :latest` casks, which are "outdated" forever
        let greedy = s.spawn(|| runner.output(&["outdated", "--json=v2", "--greedy-auto-updates"]));
        let services = s.spawn(|| runner.output(&["services", "list", "--json"]));
        let info = s.spawn(|| runner.output(&["info", "--installed", "--json=v2"]));
        let mut failed = vec![];
        let mut st = State::default();
        for (cask, name, names) in [(false, "list --formula", formulae), (true, "list --cask", casks)] {
            match names.join().ok().flatten() {
                Some(v) => {
                    // each line: "name 1.2 1.1" (several versions can be installed); the last one is the newest
                    for line in v {
                        let mut w = line.split_whitespace();
                        if let Some(n) = w.next() {
                            st.installed.insert((cask, n.to_string()));
                            if let Some(ver) = w.last() {
                                st.installed_ver.insert((cask, n.to_string()), ver.to_string());
                            }
                        }
                    }
                }
                None => failed.push(name),
            }
        }
        match outdated.join().ok().flatten().map(|o| parse_outdated(&o)) {
            Some(Ok((o, v))) => (st.outdated, st.outdated_ver) = (o, v),
            _ => failed.push("outdated"),
        }
        // best-effort like services: without it the plain list is still right
        if let Some(Ok((all, ver))) = greedy.join().ok().flatten().map(|o| parse_outdated(&o)) {
            st.greedy = all.difference(&st.outdated).cloned().collect();
            st.outdated.extend(all);
            for (k, v) in ver {
                st.outdated_ver.entry(k).or_insert(v);
            }
        }
        // best-effort: apps deleted (or moved) by hand can't be upgraded; they stay listed, flagged, so nothing hides
        let dirs = [PathBuf::from("/Applications"), home().join("Applications")];
        let info = info.join().ok().flatten().unwrap_or_default();
        let caskrooms = [Path::new("/opt/homebrew/Caskroom"), Path::new("/usr/local/Caskroom")];
        st.missing = missing_apps(&info, &dirs, &caskrooms);
        st.apps = app_paths(&info, &dirs, &caskrooms);
        st.info = crate::catalog::parse_info(&info);
        st.taps = taps.join().ok().flatten().unwrap_or_default();
        match leaves.join().ok().flatten() {
            Some(v) => st.leaves = v.into_iter().collect(),
            None => failed.push("leaves"),
        }
        match pinned.join().ok().flatten() {
            Some(v) => st.pinned = v.into_iter().collect(),
            None => failed.push("list --pinned"),
        }
        st.services = parse_services(&services.join().ok().flatten().unwrap_or_default());
        mark_system_daemons(
            &mut st.services,
            Path::new("/Library/LaunchDaemons"),
            &[Path::new("/opt/homebrew/opt"), Path::new("/usr/local/opt")],
            &system_job_running,
        );
        if failed.is_empty() {
            Ok(st)
        } else {
            Err(crate::tf!(
                "Impossibile leggere lo stato di Homebrew (brew {} non riuscito). Verifica che Homebrew sia installato e funzionante.",
                "Could not read Homebrew's state (brew {} failed). Check that Homebrew is installed and working.",
                failed.join(", ")
            ))
        }
    })
}

/// `load_state`, retried once after 2 s: a read racing a brew run from Terminal can fail for a moment.
fn load_state_retry(runner: &dyn BrewRunner) -> Result<State, String> {
    load_state(runner).or_else(|_| {
        #[cfg(not(test))]
        std::thread::sleep(std::time::Duration::from_secs(2));
        load_state(runner)
    })
}

pub fn spawn_state(runner: Arc<dyn BrewRunner>, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let _ = tx.send(Msg::State(load_state_retry(&*runner)));
    });
}

/// Silent refresh: local state first (shows at once), then `brew update` and a second read. Strictly sequential, so no
/// read runs alongside the update; ends with `Msg::Refreshed`.
pub fn spawn_refresh(runner: Arc<dyn BrewRunner>, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let _ = tx.send(Msg::State(load_state_retry(&*runner)));
        if runner.output(&["update", "-q"]).is_none() {
            let _ =
                tx.send(Msg::Log(t("brew update automatico non riuscito: mostro i dati locali", "Automatic brew update failed: showing local data").into()));
        }
        let _ = tx.send(Msg::State(load_state_retry(&*runner)));
        let _ = tx.send(Msg::Refreshed);
    });
}

pub fn spawn_uses(runner: Arc<dyn BrewRunner>, tx: Sender<Msg>, name: String) {
    std::thread::spawn(move || {
        let users = if validate_pkg(&name).is_ok() { brew_lines(&*runner, &["uses", "--installed", name.as_str()]).unwrap_or_default() } else { vec![] };
        let _ = tx.send(Msg::Uses(name, users));
    });
}

/// Refresh in a worker thread: the GUI never waits for the network or the 50 MB of JSON.
pub fn spawn_catalog(tx: Sender<Msg>, force: bool, have_data: bool) {
    std::thread::spawn(move || {
        // first load: put the cache on screen at once, whatever its age, then refresh behind it
        let source = UreqSource::new();
        let shown = !have_data
            && crate::catalog::cached_catalog(&cache_dir(), std::time::SystemTime::now()).is_some_and(|mut o| {
                add_popularity(o.pkgs.as_deref_mut().unwrap_or_default(), &cache_dir(), None);
                tx.send(Msg::Catalog(o)).is_ok()
            });
        let mut out = load_catalog(&cache_dir(), &source, force, have_data || shown, std::time::SystemTime::now());
        if let Some(pkgs) = out.pkgs.as_deref_mut() {
            // only just after a download: an old or offline catalog keeps the counts it already has
            let fresh = out.status == crate::catalog::CatalogStatus::Fresh;
            add_popularity(pkgs, &cache_dir(), fresh.then_some(&source as &dyn crate::catalog::CatalogSource));
        }
        let _ = tx.send(Msg::Catalog(out));
    });
}

/// Cheap connectivity check (DNS + TCP to the catalog host), so a dropped Wi-Fi shows up without a failed download.
pub fn spawn_probe(tx: Sender<Msg>) {
    use std::net::{TcpStream, ToSocketAddrs};
    std::thread::spawn(move || {
        let ok =
            ("formulae.brew.sh", 443).to_socket_addrs().is_ok_and(|mut a| a.any(|a| TcpStream::connect_timeout(&a, std::time::Duration::from_secs(3)).is_ok()));
        let _ = tx.send(Msg::Reachable(ok));
    });
}

fn is_fda_error(line: &str) -> bool {
    line.contains("Full Disk Access")
}

/// Files only a process with Full Disk Access can read. Not `~/Library/Application Support/com.apple.TCC/TCC.db`:
/// it no longer exists on macOS 27.
pub fn fda_probes() -> Vec<PathBuf> {
    vec![
        "/Library/Preferences/com.apple.TimeMachine.plist".into(),
        "/Library/Application Support/com.apple.TCC/TCC.db".into(),
        home().join("Library/Safari"),
        home().join("Library/Mail"),
    ]
}

/// Whether this process has Full Disk Access. macOS has no API for it, so try to read protected files: the first
/// probe that exists decides. `None` (none exists) means unknown, and callers must not block anything on it.
pub fn full_disk_access(probes: &[PathBuf]) -> Option<bool> {
    for p in probes {
        let read = if p.is_dir() { std::fs::read_dir(p).map(drop) } else { File::open(p).map(drop) };
        match read {
            Ok(()) => return Some(true),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return Some(false),
            Err(_) => {}
        }
    }
    None
}

/// macOS has no API to request Full Disk Access: the best an app can do is open the right pane.
#[cfg(not(test))]
pub fn open_fda_settings() {
    let _ = Command::new("/usr/bin/open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles").spawn();
}

fn is_resume_error(line: &str) -> bool {
    line.contains("Cannot resume")
}

/// A download that died on the network: curl timeouts/resets/DNS failures as brew prints them.
fn is_network_error(line: &str) -> bool {
    const CURL_CODES: [&str; 7] = ["(6)", "(7)", "(28)", "(35)", "(52)", "(55)", "(56)"];
    (line.contains("curl: ") && CURL_CODES.iter().any(|c| line.contains(c)))
        || ["Operation timed out", "Connection reset", "Could not resolve host", "Failed to connect"].iter().any(|s| line.contains(s))
}

pub fn downloads_dir() -> PathBuf {
    home().join("Library/Caches/Homebrew/downloads")
}

/// Delete Homebrew's interrupted downloads; returns how many were removed.
fn clear_incomplete(dir: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "incomplete") && std::fs::remove_file(e.path()).is_ok()).count()
}

/// Run one `brew <args>`, streaming its output into the log. Exactly one command: cleanup is never chained.
pub fn run_brew(runner: &dyn BrewRunner, tx: &Sender<Msg>, args: &[String], downloads: &Path) -> bool {
    let log = |s: String| {
        let _ = tx.send(Msg::Log(s));
    };
    log(match args.split_first() {
        Some((first, rest)) if first == SUDO => format!("$ sudo brew {}", rest.join(" ")),
        _ => format!("$ brew {}", args.join(" ")),
    });
    if args.first().map(String::as_str) == Some(SUDO) && args.get(2).map(String::as_str) != Some("stop") {
        let agents = home().join("Library/LaunchAgents");
        for p in clear_user_agents(&agents, args.last().map(String::as_str).unwrap_or("")) {
            log(crate::tf!("Rimosso l'agente utente in conflitto: {}", "Removed the conflicting user agent: {}", p.display()));
        }
    }
    let mut net_seen = false;
    runner.take_cancelled(); // a cancel that arrived after the previous command ended must not stop this one
    let ok = run_attempts(runner, &log, args, downloads, &mut net_seen);
    log(if ok { t("Completato", "Done") } else { t("Non riuscito", "Failed") }.into());
    // only commands that download say anything about the connection
    if auto_update_policy(args) == AutoUpdate::Default {
        let _ = tx.send(Msg::Network(net_seen));
    }
    ok
}

fn run_attempts(runner: &dyn BrewRunner, log: &dyn Fn(String), args: &[String], downloads: &Path, net_seen: &mut bool) -> bool {
    let mut args = args.to_vec(); // a retry may add --force
    // a corrupt partial download makes every retry fail: clear it and run once more
    for attempt in 0..2 {
        let (mut fda, mut resume, mut net, mut root, mut perm, mut leftover, mut clash) = (false, false, false, false, false, None, false);
        let (mut gone, mut locked, mut trashed, mut stuck) = (false, false, false, false);
        let ok = runner.run(&args, &mut |l| {
            fda |= is_fda_error(&l);
            root |= l.contains("must be run as root");
            perm |= l.contains("Permission denied") && l.contains("/Cellar/");
            clash |= l.contains("Bootstrap failed: 5");
            if leftover.is_none() && l.contains("already an App at '") && l.contains("/Caskroom/") {
                leftover = l.split('\'').nth(1).map(str::to_string);
            }
            resume |= is_resume_error(&l);
            gone |= l.contains("App source") && l.contains("is not there");
            net |= is_network_error(&l);
            locked |= l.contains("Another active Homebrew");
            trashed |= l.contains("==> Trashing files");
            stuck |= l.contains("Could not remove") && l.contains(" keg!");
            log(l);
        });
        *net_seen |= net;
        // stopped on request: no retry, no hints, and it is not an error
        if runner.take_cancelled() {
            log(t("Operazione annullata.", "Operation cancelled.").into());
            return false;
        }
        // brew still "succeeds" here, but it created a user agent that clashes with the root daemon
        // with sudo it already runs as root: the warning is only a problem without it
        if root && args.first().map(String::as_str) == Some("services") {
            let name = args.last().map(String::as_str).unwrap_or("");
            log(crate::tf!(
                "Attenzione: {name} va gestito come root. Usa il Terminale: sudo brew services {} {name}",
                "Warning: {name} must be managed as root. Use Terminal: sudo brew services {} {name}",
                args.get(1).map(String::as_str).unwrap_or("restart")
            ));
        }
        if ok {
            // zap's `trash` stanza moves the data, so the disk space comes back only when the Trash is emptied
            if trashed {
                log(t("I dati dell'app sono nel Cestino: svuotalo per liberare spazio.", "The app's data is in the Trash: empty it to free the space.").into());
            }
            return true;
        }
        // a half-done app uninstall left the app in Caskroom/<name>/ or nowhere: only --force lets brew finish
        // (it overwrites the leftover and skips the missing app). Never on upgrade: there it may be the only copy.
        let name = args.last().map(String::as_str).unwrap_or("");
        // a tap cask (`user/repo/app`) lives in Caskroom/app
        let token = name.rsplit('/').next().unwrap_or(name);
        let own_leftover = leftover.as_deref().is_some_and(|l| l.contains(&format!("/Caskroom/{token}/")));
        if attempt == 0 && (own_leftover || gone) && args.get(..2).is_some_and(|a| a == ["uninstall", "--cask"]) && !args.iter().any(|a| a == "--force") {
            log(t(
                "L'app era già stata spostata da un tentativo interrotto: riprovo con --force per completare la disinstallazione…",
                "A stopped attempt had already moved the app: retrying with --force to finish the uninstall…",
            )
            .into());
            args.insert(args.len() - 1, "--force".into());
            continue;
        }
        // the token becomes a path chown'ed as root: `.` would mean the whole Cellar
        if attempt == 0 && stuck && args.first().is_some_and(|a| a == "uninstall") && validate_pkg(token).is_ok() && !token.starts_with('.') {
            log(crate::tf!(
                "{token} apparteneva a root (servizio avviato con sudo): ne restituisco la proprietà al tuo utente (serve la password) e riprovo…",
                "{token} belonged to root (service started with sudo): giving it back to your user (password needed) and retrying…"
            ));
            if runner.run(&[RECLAIM.into(), token.into()], &mut |l| log(l)) {
                continue;
            }
        }
        if resume && attempt == 0 && clear_incomplete(downloads) > 0 {
            log(t("Download parziale corrotto rimosso, riprovo…", "Corrupt partial download removed, retrying…").into());
            continue;
        }
        // brew often recovers from a flaky download yet still exits non-zero: one rerun settles it (finished downloads are kept)
        if net && attempt == 0 {
            log(t(
                "Errore di rete, riprovo una volta (i download completati non si ripetono)…",
                "Network error, retrying once (finished downloads are not repeated)…",
            )
            .into());
            continue;
        }
        // another brew (Terminal, the agent) holds Homebrew's own lock: give it a moment
        if locked && attempt == 0 {
            log(t("Homebrew è occupato da un altro processo, riprovo tra 5 secondi…", "Homebrew is busy with another process, retrying in 5 seconds…").into());
            #[cfg(not(test))]
            std::thread::sleep(std::time::Duration::from_secs(5));
            continue;
        }
        // doctor exits non-zero whenever it has warnings: that's a result, not a failure
        if args.first().map(String::as_str) == Some("doctor") {
            log(t("brew doctor ha segnalato degli avvisi (vedi sopra)", "brew doctor reported warnings (see above)").into());
        } else {
            log(crate::tf!("ERRORE: brew {} non è terminato correttamente", "ERROR: brew {} did not finish successfully", args.join(" ")));
        }
        if fda {
            // brew blames "your terminal", but here the process is BrewShop.app
            log(t(
                "Suggerimento: apri Impostazioni di Sistema > Privacy e sicurezza > Accesso completo al disco, attiva BrewShop e riavvia l'app.",
                "Hint: open System Settings > Privacy & Security > Full Disk Access, enable BrewShop and restart the app.",
            )
            .into());
            #[cfg(not(test))]
            open_fda_settings();
        }
        if net {
            log(t(
                "Suggerimento: errore di rete durante il download. Controlla la connessione (Wi-Fi) e riprova: i download già completati non si ripetono.",
                "Hint: network error during the download. Check the connection (Wi-Fi) and try again: finished downloads are not repeated.",
            )
            .into());
        }
        if perm {
            log(t("Suggerimento: alcuni file in Cellar appartengono a root (servizio avviato con sudo). Dal Terminale: sudo brew services restart <nome>, poi sudo rm -rf della versione vecchia in /opt/homebrew/Cellar/<nome>/ e rilancia l'aggiornamento.", "Hint: some files in Cellar belong to root (service started with sudo). In Terminal: sudo brew services restart <name>, then sudo rm -rf the old version in /opt/homebrew/Cellar/<name>/ and run the upgrade again.").into());
        }
        if clash {
            let name = args.last().map(String::as_str).unwrap_or("");
            log(crate::tf!(
                "Suggerimento: {name} gira già come servizio di sistema (root). Dal Terminale: for f in ~/Library/LaunchAgents/*.{name}.plist; do launchctl bootout gui/$(id -u) \"$f\"; rm \"$f\"; done — poi gestiscilo con sudo brew services.",
                "Hint: {name} already runs as a system service (root). In Terminal: for f in ~/Library/LaunchAgents/*.{name}.plist; do launchctl bootout gui/$(id -u) \"$f\"; rm \"$f\"; done — then manage it with sudo brew services."
            ));
        }
        if let Some(path) = leftover {
            log(crate::tf!(
                "Suggerimento: è rimasta una copia di backup da un tentativo precedente. Elimina {path} e riprova.",
                "Hint: a backup copy was left by a previous attempt. Delete {path} and try again."
            ));
        }
        if gone {
            let name = args.last().map(String::as_str).unwrap_or("");
            log(crate::tf!(
                "Suggerimento: l'app è stata cancellata a mano (es. App Cleaner). Rimuovi il record con Disinstalla in BrewShop o dal Terminale: brew uninstall --cask --force {name}",
                "Hint: the app was deleted by hand (e.g. App Cleaner). Remove the record with Uninstall in BrewShop or in Terminal: brew uninstall --cask --force {name}"
            ));
        }
        if resume {
            log(t(
                "Suggerimento: download parziale corrotto. Cancella i file *.incomplete in ~/Library/Caches/Homebrew/downloads e riprova.",
                "Hint: corrupt partial download. Delete the *.incomplete files in ~/Library/Caches/Homebrew/downloads and try again.",
            )
            .into());
        }
        return false;
    }
    false
}

/// Runs the commands in order and stops at the first failure: a later one needs the earlier (stop, then uninstall).
/// `risky`: unsafe packages among them; if any, nothing runs without the password.
pub fn spawn_brew(runner: Arc<dyn BrewRunner>, tx: Sender<Msg>, cmds: Vec<Vec<String>>, risky: Vec<String>) {
    std::thread::spawn(move || {
        if risky.is_empty() || authorize(&*runner, &tx, &risky) {
            cmds.iter().all(|args| run_brew(&*runner, &tx, args, &downloads_dir()));
        }
        let _ = tx.send(Msg::Done);
        let _ = tx.send(Msg::Finished(load_state_retry(&*runner)));
    });
}

fn authorize(runner: &dyn BrewRunner, tx: &Sender<Msg>, risky: &[String]) -> bool {
    let log = |s: String| {
        let _ = tx.send(Msg::Log(s));
    };
    let names = risky.join(", ");
    log(crate::tf!(
        "Attenzione: non sicuro ({names}). Serve la password di amministratore…",
        "Warning: unsafe ({names}). The administrator password is needed…"
    ));
    runner.take_cancelled(); // as in run_brew: an old cancel must not stop this one
    let ok = runner.run(&[AUTH.into()], &mut |l| log(l)) && !runner.take_cancelled();
    if !ok {
        log(t("Password non confermata: non ho scaricato nulla.", "Password not confirmed: nothing was downloaded.").into());
    }
    ok
}

/// Test double: records every call and replays scripted results. Never starts a process.
#[cfg(test)]
pub struct FakeRunner {
    pub cancelled: std::sync::atomic::AtomicBool, // tests set it from inside a scripted run to simulate a cancel
    pub calls: std::sync::Mutex<Vec<Vec<String>>>,
    runs: std::sync::Mutex<std::collections::VecDeque<(bool, Vec<&'static str>)>>,
    outputs: Vec<(&'static str, &'static str)>,
}

#[cfg(test)]
impl FakeRunner {
    /// `runs`: (success, output lines) for successive `run` calls; missing ones succeed silently.
    /// `outputs`: (args joined by space, stdout) for `output` calls.
    pub fn new(runs: Vec<(bool, Vec<&'static str>)>, outputs: Vec<(&'static str, &'static str)>) -> Self {
        Self { cancelled: Default::default(), calls: Default::default(), runs: std::sync::Mutex::new(runs.into()), outputs }
    }
    pub fn calls(&self) -> Vec<Vec<String>> {
        self.calls.lock().unwrap().clone()
    }
}

#[cfg(test)]
impl BrewRunner for FakeRunner {
    fn run(&self, args: &[String], line: &mut dyn FnMut(String)) -> bool {
        self.calls.lock().unwrap().push(args.to_vec());
        let (ok, lines) = self.runs.lock().unwrap().pop_front().unwrap_or((true, vec![]));
        for l in lines {
            // a scripted "user pressed Annulla while this ran"
            if l == "<cancel>" {
                self.cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
            } else {
                line(l.to_string());
            }
        }
        ok
    }
    fn take_cancelled(&self) -> bool {
        self.cancelled.swap(false, std::sync::atomic::Ordering::SeqCst)
    }
    fn output(&self, args: &[&str]) -> Option<Vec<u8>> {
        self.calls.lock().unwrap().push(args.iter().map(|a| a.to_string()).collect());
        let key = args.join(" ");
        self.outputs.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_bytes().to_vec())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn list_versions_gives_the_newest_installed_version() {
        let r = FakeRunner::new(
            vec![],
            vec![
                ("list --formula --versions", "wget 1.1 1.2\nbare\n"),
                ("list --cask --versions", ""),
                ("leaves", ""),
                ("list --pinned", ""),
                ("outdated --json=v2", r#"{"formulae":[],"casks":[]}"#),
                ("services list --json", "[]"),
            ],
        );
        let st = load_state(&r).unwrap();
        assert_eq!(st.installed_ver.get(&(false, "wget".into())).map(String::as_str), Some("1.2"));
        assert!(st.installed.contains(&(false, "bare".into())) && !st.installed_ver.contains_key(&(false, "bare".into())));
    }

    use super::*;
    use std::sync::mpsc::channel;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("brewshop-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn run(fake: &FakeRunner, args: &[&str], downloads: &Path) -> (bool, Vec<String>) {
        let (tx, rx) = channel();
        let ok = run_brew(fake, &tx, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), downloads);
        drop(tx);
        (ok, rx.iter().filter_map(|m| if let Msg::Log(l) = m { Some(l) } else { None }).collect())
    }

    /// A non-UTF-8 byte (compiler logs, installer output) must not stop the reading: closing the pipe would
    /// kill brew with SIGPIPE halfway through an install.
    #[test]
    fn non_utf8_output_is_read_to_the_end() {
        let d = tmp("utf8");
        let script = d.join("fakebrew");
        // enough output after the bad line to fill the pipe if nobody reads it
        std::fs::write(
            &script,
            "#!/bin/sh\nprintf 'a\\377b\\r\\n'\ni=0; while [ $i -lt 2000 ]; do echo \"line $i of padding padding padding\"; i=$((i+1)); done\necho after\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let mut lines = vec![];
        let ok = RealRunner::for_test(script.to_str().unwrap()).run(&["list".to_string()], &mut |l| lines.push(l));
        std::fs::remove_dir_all(&d).unwrap();
        assert!(ok && lines.last().map(String::as_str) == Some("after"), "output after a non-UTF-8 line: {ok} {:?}", lines.last());
        assert_eq!(lines[0], "a\u{fffd}b", "the bad byte is replaced, the line ending dropped");
    }

    #[test]
    fn validates_package_names() {
        for ok in ["wget", "openssl@3", "gcc@12", "c++", "homebrew/cask/foo", "python@3.12", "a_b-c.d"] {
            assert_eq!(validate_pkg(ok), Ok(ok), "{ok}");
        }
        let long = "a".repeat(129);
        for bad in ["", "-rf", "--force", "a b", "a;b", "$(x)", "a`b`", "../x", "a/../b", "/abs", "a\nb", "a&b", "a|b", "é", long.as_str()] {
            assert!(validate_pkg(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn action_args_build_and_reject() {
        assert_eq!(action_args("zap", true, "adguard".into()).unwrap(), ["uninstall", "--cask", "--zap", "adguard"]);
        assert_eq!(action_args("uninstall", true, "adguard".into()).unwrap(), ["uninstall", "--cask", "adguard"]);
        assert_eq!(action_args("uninstall", false, "tailscale".into()).unwrap(), ["uninstall", "--force", "tailscale"]);
        assert_eq!(action_args("install", false, "wget".into()).unwrap(), ["install", "wget"]);
        assert_eq!(action_args("reinstall", true, "firefox".into()).unwrap(), ["reinstall", "--cask", "firefox"]);
        assert!(action_args("install", false, "-rf".into()).is_err());
        assert_eq!(upgrade_args(["wget", "firefox"]).unwrap(), ["upgrade", "firefox", "wget"]);
        assert!(upgrade_args([]).is_err() && upgrade_args(["wget", "--force"]).is_err());
        let k = |n: &str| (true, n.to_string());
        let mut st = State { outdated: [k("a"), k("b"), k("c")].into(), greedy: [k("a")].into(), ..Default::default() };
        st.outdated_ver = [(k("a"), ("1".to_string(), "2".to_string())), (k("b"), ("1".to_string(), "3".to_string()))].into();
        let ignored = [(k("a"), "2".to_string()), (k("b"), "2".to_string()), (k("c"), String::new())].into();
        assert_eq!(st.drop_ignored(&ignored), [k("a"), k("c")], "b has a newer version than the ignored one; c had no version when ignored");
        assert_eq!(st.outdated, [k("b")].into());
        assert!(st.greedy.is_empty());
        assert_eq!(tap_args("untap", "user/repo").unwrap(), ["untap", "user/repo"]);
        for bad in ["repo", "a/b/c", "/repo", "user/", "-x/y", "a b/c"] {
            assert!(tap_args("tap", bad).is_err(), "{bad}");
        }
        assert!(tap_args("update", "user/repo").is_err());
        assert!(action_args("cleanup", false, "wget".into()).is_err());
        assert_eq!(services_args("restart", "postgresql@16", false).unwrap(), ["services", "restart", "postgresql@16"]);
        assert_eq!(services_args("start", "tailscale", true).unwrap(), ["sudo", "services", "start", "tailscale"]);
        assert!(services_args("restart", "a b", true).is_err());
        assert!(services_args("run", "wget", false).is_err());
        let json = br#"[{"name":"tailscale","status":"none","user":"root"},{"name":"redis","status":"started","user":"jaki"}]"#;
        assert_eq!(parse_services(json), [("tailscale".into(), "none".into(), true), ("redis".into(), "started".into(), false)]);
        let d = tmp("agents");
        std::fs::write(d.join("sh.brew.tailscale.plist"), "").unwrap();
        std::fs::write(d.join("homebrew.mxcl.redis.plist"), "").unwrap();
        std::fs::write(d.join("com.vendor.tailscale.plist"), "").unwrap();
        assert_eq!(clear_user_agents(&d, "tailscale"), [d.join("sh.brew.tailscale.plist")]);
        assert!(d.join("homebrew.mxcl.redis.plist").exists() && d.join("com.vendor.tailscale.plist").exists(), "only brew's own agents go");
        let mut svcs = vec![("redis".to_string(), "error".to_string(), false), ("pg".to_string(), "none".to_string(), false)];
        std::fs::write(d.join("sh.brew.pg.plist"), "").unwrap();
        svcs[0].1 = "none".into();
        mark_system_daemons(&mut svcs, &d, &[], &|l| l == "homebrew.mxcl.redis");
        assert_eq!(svcs, [("redis".into(), "started".into(), true), ("pg".into(), "none".into(), true)]);
        // stopped root service: no daemon plist, but the installed formula says require_root
        let opt = d.join("opt");
        std::fs::create_dir_all(opt.join("ts/.brew")).unwrap();
        std::fs::write(opt.join("ts/.brew/ts.rb"), "  service do\n    require_root true\n  end\n").unwrap();
        let mut svcs = vec![("ts".to_string(), "none".to_string(), false), ("x".to_string(), "none".to_string(), false)];
        mark_system_daemons(&mut svcs, &opt, &[&opt], &|_| false);
        assert!(svcs[0].2 && !svcs[1].2);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn find_brew_prefers_override_then_existing_candidate() {
        let d = tmp("find");
        let there = d.join("brew");
        std::fs::write(&there, "").unwrap();
        let (there, gone) = (there.to_str().unwrap(), d.join("nope"));
        assert_eq!(find_brew(Some("/x/brew".into()), &[there]).as_deref(), Some("/x/brew"));
        assert_eq!(find_brew(None, &[gone.to_str().unwrap(), there]).as_deref(), Some(there));
        assert_eq!(find_brew(None, &[gone.to_str().unwrap()]), None);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn upgrade_and_uninstall_run_exactly_one_command() {
        let fake = FakeRunner::new(vec![], vec![]);
        let d = tmp("one");
        for args in [&["upgrade"][..], &["uninstall", "--cask", "x"]] {
            assert!(run(&fake, args, &d).0);
        }
        let calls = fake.calls();
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().all(|c| c[0] != "cleanup"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn failing_install_logs_error() {
        let fake = FakeRunner::new(vec![(false, vec!["Error: No available cask"])], vec![]);
        let d = tmp("fail");
        let (ok, log) = run(&fake, &["install", "--cask", "nope"], &d);
        assert!(!ok && log.iter().any(|l| l.starts_with("ERRORE")), "{log:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn doctor_warnings_are_not_reported_as_errors() {
        let fake = FakeRunner::new(vec![(false, vec!["Warning: x"])], vec![]);
        let d = tmp("doctor");
        let (_, log) = run(&fake, &["doctor"], &d);
        assert!(!log.iter().any(|l| l.starts_with("ERRORE")) && log.iter().any(|l| l.contains("avvisi")), "{log:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn partial_download_is_cleared_and_retried() {
        let d = tmp("resume");
        std::fs::write(d.join("x--postman.incomplete"), "").unwrap();
        std::fs::write(d.join("keep.zip"), "").unwrap();
        let fake = FakeRunner::new(vec![(false, vec!["curl: (56) Cannot resume."]), (true, vec!["ok"])], vec![]);
        let (ok, log) = run(&fake, &["upgrade", "--cask", "postman"], &d);
        assert!(ok && fake.calls().len() == 2, "{log:?}");
        assert!(log.iter().any(|l| l.contains("riprovo")) && !log.iter().any(|l| l.starts_with("ERRORE")), "{log:?}");
        assert!(!d.join("x--postman.incomplete").exists() && d.join("keep.zip").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn resume_error_without_partial_file_is_not_retried() {
        let d = tmp("noretry");
        let fake = FakeRunner::new(vec![(false, vec!["Cannot resume"]), (true, vec![])], vec![]);
        let (ok, log) = run(&fake, &["upgrade"], &d);
        assert!(!ok && fake.calls().len() == 1 && log.iter().any(|l| l.starts_with("ERRORE")), "{log:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn network_errors_get_a_hint_other_failures_do_not() {
        let d = tmp("net");
        let hint = |out: &'static str| {
            let fake = FakeRunner::new(vec![(false, vec![out]), (false, vec![out])], vec![]);
            run(&fake, &["upgrade"], &d).1.iter().any(|l| l.contains("errore di rete"))
        };
        assert!(hint("curl: (56) Recv failure: Operation timed out"));
        assert!(hint("curl: (56) Recv failure: Connection reset by peer"));
        assert!(hint("curl: (6) Could not resolve host: ghcr.io"));
        assert!(!hint("Error: No available formula"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn network_error_is_retried_once() {
        let d = tmp("netretry");
        let fake = FakeRunner::new(vec![(false, vec!["curl: (56) Recv failure: Operation timed out"]), (true, vec![])], vec![]);
        let (ok, log) = run(&fake, &["upgrade"], &d);
        assert!(ok && fake.calls().len() == 2 && !log.iter().any(|l| l.starts_with("ERRORE")), "{log:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn another_active_homebrew_is_retried_exactly_once() {
        let d = tmp("lockretry");
        let busy = "Error: Another active Homebrew update process is already in progress.";
        let fake = FakeRunner::new(vec![(false, vec![busy]), (true, vec![])], vec![]);
        let (ok, _) = run(&fake, &["upgrade"], &d);
        assert!(ok && fake.calls().len() == 2);
        let fake = FakeRunner::new(vec![(false, vec![busy]), (false, vec![busy])], vec![]);
        let (ok, _) = run(&fake, &["upgrade"], &d);
        assert!(!ok && fake.calls().len() == 2, "only one retry");
        std::fs::remove_dir_all(&d).unwrap();
    }

    pub(crate) const GOOD: [(&str, &str); 6] = [
        ("list --formula --versions", "wget 1.2\n"),
        ("list --cask --versions", ""),
        ("leaves", ""),
        ("list --pinned", ""),
        ("outdated --json=v2", r#"{"formulae":[],"casks":[]}"#),
        ("services list --json", "[]"),
    ];

    fn refresh_msgs(r: Arc<dyn BrewRunner>) -> Vec<Msg> {
        let (tx, rx) = channel();
        spawn_refresh(r, tx);
        rx.iter().collect()
    }

    #[test]
    fn refresh_reads_then_updates_then_reads() {
        let mut outs = GOOD.to_vec();
        outs.push(("update -q", ""));
        let fake = Arc::new(FakeRunner::new(vec![], outs));
        let m = refresh_msgs(fake.clone());
        assert!(matches!(&m[..], [Msg::State(Ok(_)), Msg::State(Ok(_)), Msg::Refreshed]));
        let calls = fake.calls();
        let u = calls.iter().position(|c| c[..] == ["update", "-q"]).unwrap();
        assert_eq!(calls.iter().filter(|c| c[0] == "update").count(), 1);
        assert!(u > 0 && u < calls.len() - 1 && calls.iter().all(|c| c[0] == "update" || auto_update_policy(c) == AutoUpdate::Suppress), "{calls:?}");
    }

    #[test]
    fn a_failed_update_logs_one_line_and_still_reads() {
        let m = refresh_msgs(Arc::new(FakeRunner::new(vec![], GOOD.to_vec())));
        assert!(matches!(&m[..], [Msg::State(Ok(_)), Msg::Log(_), Msg::State(Ok(_)), Msg::Refreshed]));
    }

    /// Fails the first `leaves` read, like a read racing a Terminal brew.
    struct Flaky(FakeRunner, std::sync::atomic::AtomicBool);
    impl BrewRunner for Flaky {
        fn run(&self, a: &[String], l: &mut dyn FnMut(String)) -> bool {
            self.0.run(a, l)
        }
        fn output(&self, a: &[&str]) -> Option<Vec<u8>> {
            if a == ["leaves"] && !self.1.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return None;
            }
            self.0.output(a)
        }
    }

    #[test]
    fn a_state_read_failing_once_is_retried() {
        let (tx, rx) = channel();
        spawn_state(Arc::new(Flaky(FakeRunner::new(vec![], GOOD.to_vec()), Default::default())), tx);
        assert!(matches!(rx.recv().unwrap(), Msg::State(Ok(_))));
    }

    #[test]
    fn download_commands_report_the_connection_others_do_not() {
        let d = tmp("netmsg");
        let net = |runs: Vec<(bool, Vec<&'static str>)>, args: &[&str]| {
            let (tx, rx) = channel();
            run_brew(&FakeRunner::new(runs, vec![]), &tx, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), &d);
            drop(tx);
            rx.iter().filter_map(|m| if let Msg::Network(b) = m { Some(b) } else { None }).collect::<Vec<_>>()
        };
        assert_eq!(net(vec![(false, vec!["curl: (56) Recv failure: Operation timed out"]), (true, vec![])], &["upgrade"]), [true]);
        assert_eq!(net(vec![], &["upgrade"]), [false]);
        assert!(net(vec![], &["uninstall", "x"]).is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_cancelled_command_is_not_retried_and_is_not_an_error() {
        let d = tmp("cancel");
        let fake = FakeRunner::new(vec![(false, vec!["curl: (56) Recv failure: Operation timed out", "<cancel>"]), (true, vec![])], vec![]);
        let (ok, log) = run(&fake, &["upgrade"], &d);
        assert!(!ok && fake.calls().len() == 1, "{log:?}");
        assert!(log.iter().any(|l| l == "Operazione annullata.") && !log.iter().any(|l| l.starts_with("ERRORE") || l.contains("riprovo")), "{log:?}");
        // a stale cancel (pressed after the previous command ended) does not stop the next one
        fake.cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(run(&fake, &["upgrade"], &d).0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// The real thing: a script that starts a child and waits; cancel must end both, quickly.
    #[test]
    fn cancel_terminates_the_running_command_and_its_children() {
        let d = tmp("kill");
        let script = d.join("fakebrew");
        std::fs::write(&script, "#!/bin/sh\necho started\nsleep 30 &\necho $! > \"$(dirname \"$0\")/child\"\nwait\n").unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let r = Arc::new(RealRunner::for_test(script.to_str().unwrap()));
        let (r2, (tx, rx)) = (r.clone(), channel());
        let t = std::thread::spawn(move || r2.run(&["upgrade".into()], &mut |l| drop(tx.send(l))));
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), "started");
        std::thread::sleep(std::time::Duration::from_millis(200)); // the child pid is written
        let start = std::time::Instant::now();
        r.cancel();
        assert!(!t.join().unwrap() && start.elapsed() < std::time::Duration::from_secs(5));
        assert!(r.take_cancelled() && !r.take_cancelled());
        let child = std::fs::read_to_string(d.join("child")).unwrap();
        let alive = Command::new("/bin/kill").args(["-0", child.trim()]).output().unwrap().status.success();
        assert!(!alive, "the sleep started by the script is gone too");
        r.cancel(); // nothing running: no flag left behind
        assert!(!r.take_cancelled());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn persistent_network_error_fails_after_retry() {
        let d = tmp("netfail");
        let e = "curl: (56) Recv failure: Connection reset by peer";
        let fake = FakeRunner::new(vec![(false, vec![e]), (false, vec![e])], vec![]);
        let (ok, log) = run(&fake, &["upgrade"], &d);
        assert!(!ok && fake.calls().len() == 2, "{log:?}");
        assert!(log.iter().any(|l| l.starts_with("ERRORE")) && log.iter().any(|l| l.contains("errore di rete")), "{log:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn full_disk_access_error_gets_a_hint() {
        let fake = FakeRunner::new(vec![(false, vec!["Please enable Full Disk Access for your terminal"])], vec![]);
        let d = tmp("fda");
        let (_, log) = run(&fake, &["uninstall", "--cask", "x"], &d);
        assert!(log.iter().any(|l| l.contains("Accesso completo al disco")), "{log:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn root_service_perm_and_leftover_errors_get_hints() {
        let d = tmp("hints");
        let fake = FakeRunner::new(vec![(true, vec!["Warning: `tailscale` must be run as root to start at system startup!"])], vec![]);
        let (_, log) = run(&fake, &["services", "start", "tailscale"], &d);
        assert!(log.iter().any(|l| l.contains("sudo brew services start tailscale")), "{log:?}");
        let fake = FakeRunner::new(vec![(false, vec!["Permission denied @ apply2files - /opt/homebrew/Cellar/tailscale/1.102.4/bin/tailscale"])], vec![]);
        let (_, log) = run(&fake, &["upgrade"], &d);
        assert!(log.iter().any(|l| l.contains("appartengono a root")), "{log:?}");
        let fake = FakeRunner::new(vec![(false, vec!["Bootstrap failed: 5: Input/output error"])], vec![]);
        let (_, log) = run(&fake, &["services", "start", "tailscale"], &d);
        assert!(log.iter().any(|l| l.contains("servizio di sistema")), "{log:?}");
        // the hint is for when even the forced retry fails
        let e = "Error: It seems there is already an App at '/opt/homebrew/Caskroom/claude/4/Claude.app'.";
        let fake = FakeRunner::new(vec![(false, vec![e]), (false, vec![e])], vec![]);
        let (_, log) = run(&fake, &["uninstall", "--cask", "--zap", "claude"], &d);
        assert!(log.iter().any(|l| l.contains("Elimina /opt/homebrew/Caskroom/claude/4/Claude.app")), "{log:?}");
        let fake = FakeRunner::new(vec![(false, vec!["Error: thunderbird: It seems the App source '/Applications/Thunderbird.app' is not there."])], vec![]);
        let (_, log) = run(&fake, &["upgrade", "--cask", "thunderbird"], &d);
        assert!(log.iter().any(|l| l.contains("brew uninstall --cask --force thunderbird")), "{log:?}");
        std::fs::create_dir(d.join("Kept.app")).unwrap();
        let json = br#"{"casks":[{"token":"thunderbird","artifacts":[{"app":["Thunderbird.app"]}]},
            {"token":"kept","artifacts":[{"app":["Src.app",{"target":"Kept.app"}]}]},{"token":"font","artifacts":[{"font":["a.ttf"]}]}]}"#;
        assert_eq!(missing_apps(json, std::slice::from_ref(&d), &[]), [(true, "thunderbird".to_string())].into());
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// `brew install --cask --appdir=…` (or HOMEBREW_CASK_OPTS) puts the app elsewhere; brew saves where in the cask's
    /// `.metadata/config.json` (cask/config.rb: explicit, then env, then default). That app is not missing.
    #[test]
    fn an_app_in_a_custom_appdir_is_not_missing() {
        let d = tmp("appdir");
        let room = d.join("Caskroom");
        let config = |token: &str, body: &str| {
            std::fs::create_dir_all(room.join(token).join(".metadata")).unwrap();
            std::fs::write(room.join(token).join(".metadata/config.json"), body).unwrap();
        };
        std::fs::create_dir_all(d.join("MyApps/Mine.app")).unwrap();
        config("mine", &format!(r#"{{"default":{{"appdir":"/Applications"}},"env":{{}},"explicit":{{"appdir":"{}"}}}}"#, d.join("MyApps").display()));
        std::fs::create_dir_all(home().join("EnvApps/Env.app")).unwrap();
        config("envy", r#"{"default":{"appdir":"/Applications"},"env":{"appdir":"~/EnvApps"},"explicit":{}}"#);
        config("gone", r#"{"default":{"appdir":"/Applications"},"env":{},"explicit":{}}"#);
        config("broken", "not json");
        let json = br#"{"casks":[{"token":"mine","artifacts":[{"app":["Mine.app"]}]},{"token":"envy","artifacts":[{"app":["Env.app"]}]},
            {"token":"gone","artifacts":[{"app":["Gone.app"]}]},{"token":"broken","artifacts":[{"app":["Broken.app"]}]},
            {"token":"../x","artifacts":[{"app":["X.app"]}]}]}"#;
        let got = missing_apps(json, &[d.join("Applications")], &[&room]);
        std::fs::remove_dir_all(&d).unwrap();
        std::fs::remove_dir_all(home().join("EnvApps")).unwrap();
        let want: HashSet<Key> = ["gone", "broken", "../x"].map(|t| (true, t.to_string())).into();
        assert_eq!(got, want, "custom appdir");
    }

    /// `brew info` gives the newest cask; the installed version's app names are in its install receipt.
    #[test]
    fn an_app_is_opened_from_where_it_really_is() {
        let d = tmp("paths");
        std::fs::create_dir_all(d.join("Applications/Here.app")).unwrap();
        let json = br#"{"casks":[{"token":"here","artifacts":[{"app":["Gone.app"]},{"app":["Here.app"]}]},
            {"token":"gone","artifacts":[{"app":["Gone.app"]}]},{"token":"cli","artifacts":[{"binary":["x"]}]},{"token":"../x","artifacts":[]}]}"#;
        let got = app_paths(json, &[d.join("Applications")], &[]);
        assert_eq!(got, [("here".to_string(), d.join("Applications/Here.app"))].into());
        assert!(app_paths(b"garbage", &[], &[]).is_empty());
    }

    #[test]
    fn an_app_renamed_by_a_newer_cask_is_not_missing() {
        let d = tmp("receipt");
        let room = d.join("Caskroom");
        let receipt = |token: &str, body: &str| {
            std::fs::create_dir_all(room.join(token).join(".metadata")).unwrap();
            std::fs::write(room.join(token).join(".metadata/INSTALL_RECEIPT.json"), body).unwrap();
        };
        std::fs::create_dir_all(d.join("Applications/balenaEtcher.app")).unwrap();
        receipt("etcher", r#"{"uninstall_artifacts":[{"uninstall":[{"quit":"io.balena.etcher.*"}]},{"app":["balenaEtcher.app"]}]}"#);
        receipt("deleted", r#"{"uninstall_artifacts":[{"app":["Old.app"]}]}"#);
        receipt("broken", "not json");
        receipt("noapp", r#"{"uninstall_artifacts":[{"zap":[]}]}"#);
        let json = br#"{"casks":[{"token":"etcher","artifacts":[{"app":["Etcher.app"],"target":"/Applications/Etcher.app"}]},
            {"token":"deleted","artifacts":[{"app":["New.app"]}]},{"token":"broken","artifacts":[{"app":["Broken.app"]}]},
            {"token":"noapp","artifacts":[{"app":["NoApp.app"]}]}]}"#;
        let got = missing_apps(json, &[d.join("Applications")], &[&room]);
        std::fs::remove_dir_all(&d).unwrap();
        let want: HashSet<Key> = ["deleted", "broken", "noapp"].map(|t| (true, t.to_string())).into();
        assert_eq!(got, want, "renamed app");
    }

    #[test]
    fn a_half_done_app_uninstall_is_finished_with_force() {
        let d = tmp("force");
        let leftover = "Error: It seems there is already an App at '/opt/homebrew/Caskroom/firefox/161.0/Firefox.app'.";
        let gone = "Error: It seems the App source '/Applications/Firefox.app' is not there.";
        for (line, args) in [
            (leftover, &["uninstall", "--cask", "--zap", "firefox"][..]),
            (leftover, &["uninstall", "--cask", "firefox"]),
            (gone, &["uninstall", "--cask", "firefox"]),
            (leftover, &["uninstall", "--cask", "mozilla/tap/firefox"]),
        ] {
            let fake = FakeRunner::new(vec![(false, vec![line]), (true, vec![])], vec![]);
            let (ok, log) = run(&fake, args, &d);
            let mut forced: Vec<&str> = args.to_vec();
            forced.insert(forced.len() - 1, "--force");
            assert!(ok, "{log:?}");
            assert_eq!(fake.calls(), [args.to_vec(), forced], "{log:?}");
            assert!(log.iter().any(|l| l.contains("--force")) && !log.iter().any(|l| l.starts_with("ERRORE")), "{log:?}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_keg_left_to_root_by_a_root_service_is_reclaimed_and_removed() {
        let d = tmp("reclaim");
        let stuck = vec!["Error: Could not remove redis keg! Do so manually:", "  sudo rm -rf /opt/homebrew/Cellar/redis/8.12.0"];
        for name in ["redis", "someone/tap/redis"] {
            let uninstall = ["uninstall", "--force", name];
            let fake = FakeRunner::new(vec![(false, stuck.clone()), (true, vec![]), (true, vec![])], vec![]);
            let (ok, log) = run(&fake, &uninstall, &d);
            assert_eq!(fake.calls(), [uninstall.to_vec(), vec!["reclaim", "redis"], uninstall.to_vec()], "keg left to root: {log:?}");
            assert!(ok && log.iter().any(|l| l.contains("password")) && !log.iter().any(|l| l.starts_with("ERRORE")), "{log:?}");
        }
        // password dialog cancelled: no second uninstall, and the failure is said
        let fake = FakeRunner::new(vec![(false, stuck.clone()), (false, vec!["sudo: no password was provided"])], vec![]);
        let (ok, log) = run(&fake, &["uninstall", "--force", "redis"], &d);
        assert_eq!(fake.calls().len(), 2, "{log:?}");
        assert!(!ok && log.iter().any(|l| l.starts_with("ERRORE")), "{log:?}");
        // only an uninstall gets the root command: an upgrade with the same message is left alone
        let fake = FakeRunner::new(vec![(false, stuck)], vec![]);
        let (ok, log) = run(&fake, &["upgrade", "redis"], &d);
        assert!(!ok && fake.calls().len() == 1, "{log:?}");
        // a name that would turn into the whole Cellar never reaches chown
        let fake = FakeRunner::new(vec![(false, vec!["Error: Could not remove . keg! Do so manually:"])], vec![]);
        let (ok, log) = run(&fake, &["uninstall", "--force", "a/b/."], &d);
        assert!(!ok && fake.calls().len() == 1, "{log:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn auth_asks_for_the_password_even_with_a_cached_ticket() {
        let cmd = RealRunner::for_test("/opt/homebrew/bin/brew").command(&[AUTH]);
        assert_eq!(cmd.get_program(), "/usr/bin/sudo");
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["-A", "-k", "/usr/bin/true"]);
    }

    #[test]
    fn reclaim_is_a_sudo_chown_of_that_keg_only() {
        let cmd = RealRunner::for_test("/opt/homebrew/bin/brew").command(&[RECLAIM, "redis"]);
        let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(cmd.get_program(), "/usr/bin/sudo");
        assert_eq!(args, ["-A", "/usr/sbin/chown", "-R", &current_uid(), "/opt/homebrew/Cellar/redis"]);
        // anything else after the marker is not this command
        let cmd = RealRunner::for_test("/opt/homebrew/bin/brew").command(&[RECLAIM, "redis", "/etc"]);
        assert_eq!(cmd.get_program(), "/opt/homebrew/bin/brew");
    }

    #[test]
    fn a_zap_that_trashed_files_says_where_the_data_went() {
        let d = tmp("trash");
        let trashed = vec!["==> Trashing files:", "~/Library/Application Support/Firefox"];
        let fake = FakeRunner::new(vec![(true, trashed.clone())], vec![]);
        let (ok, log) = run(&fake, &["uninstall", "--cask", "--zap", "firefox"], &d);
        assert!(ok && log.iter().any(|l| l.contains("Cestino")), "{log:?}");
        // nothing trashed, or the command failed: no claim about the Trash
        let fake = FakeRunner::new(vec![(true, vec!["==> Uninstalling Cask firefox"])], vec![]);
        let (_, log) = run(&fake, &["uninstall", "--cask", "firefox"], &d);
        assert!(!log.iter().any(|l| l.contains("Cestino")), "{log:?}");
        let fake = FakeRunner::new(vec![(false, trashed)], vec![]);
        let (_, log) = run(&fake, &["uninstall", "--cask", "--zap", "firefox"], &d);
        assert!(!log.iter().any(|l| l.contains("Cestino")), "{log:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn force_is_never_added_outside_a_half_done_uninstall_of_that_app() {
        let d = tmp("noforce");
        let leftover = "Error: It seems there is already an App at '/opt/homebrew/Caskroom/firefox/161.0/Firefox.app'.";
        let gone = "Error: It seems the App source '/Applications/Firefox.app' is not there.";
        for (line, args) in [
            // on upgrade the backup may be the user's only copy of the app
            (leftover, &["upgrade", "--cask", "firefox"][..]),
            (gone, &["upgrade"]),
            // another cask's leftover is not ours to overwrite
            (leftover, &["uninstall", "--cask", "thunderbird"]),
            // formulae have no app
            (gone, &["uninstall", "firefox"]),
            ("Error: Unable to remove some files. Please enable Full Disk Access", &["uninstall", "--cask", "firefox"]),
        ] {
            let fake = FakeRunner::new(vec![(false, vec![line])], vec![]);
            let (ok, log) = run(&fake, args, &d);
            assert!(!ok && fake.calls().len() == 1, "{args:?} {log:?}");
        }
        // the forced retry runs once: a second failure ends it
        let fake = FakeRunner::new(vec![(false, vec![gone]), (false, vec![gone]), (true, vec![])], vec![]);
        let (ok, log) = run(&fake, &["uninstall", "--cask", "firefox"], &d);
        assert!(!ok && fake.calls().len() == 2, "{log:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn full_disk_access_is_decided_by_the_first_probe_that_exists() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("fdaprobe");
        let (open, locked_file, locked_dir, missing) = (d.join("open"), d.join("locked"), d.join("lockeddir"), d.join("missing"));
        std::fs::write(&open, "x").unwrap();
        std::fs::write(&locked_file, "x").unwrap();
        std::fs::create_dir(&locked_dir).unwrap();
        for p in [&locked_file, &locked_dir] {
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o000)).unwrap();
        }
        assert_eq!(full_disk_access(std::slice::from_ref(&open)), Some(true));
        assert_eq!(full_disk_access(std::slice::from_ref(&locked_file)), Some(false));
        assert_eq!(full_disk_access(std::slice::from_ref(&locked_dir)), Some(false));
        assert_eq!(full_disk_access(&[missing.clone(), open.clone()]), Some(true));
        assert_eq!(full_disk_access(&[missing.clone(), locked_file.clone(), open]), Some(false));
        assert_eq!(full_disk_access(&[missing]), None);
        assert_eq!(full_disk_access(&[]), None);
        for p in [&locked_file, &locked_dir] {
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn clear_incomplete_removes_only_partial_downloads() {
        let d = tmp("clear");
        std::fs::write(d.join("a--postman.incomplete"), "").unwrap();
        std::fs::write(d.join("b--keep.zip"), "").unwrap();
        assert_eq!(clear_incomplete(&d), 1);
        assert!(d.join("b--keep.zip").exists() && !d.join("a--postman.incomplete").exists());
        assert_eq!(clear_incomplete(&d.join("missing")), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn detects_full_disk_access_and_resume_errors() {
        assert!(is_fda_error("Error: Unable to remove some files. Please enable Full Disk Access for your terminal under System Settings"));
        assert!(!is_fda_error("Error: No available cask with that name"));
        assert!(is_resume_error("curl: (56) HTTP server doesn't seem to support byte ranges. Cannot resume."));
        assert!(!is_resume_error("curl: (56) The requested URL returned error: 429"));
    }

    #[test]
    fn parses_services_json() {
        let v =
            parse_services(br#"[{"name":"tailscale","status":"none","user":"root","file":"/x","exit_code":null},{"name":"postgresql@16","status":"started"}]"#);
        assert_eq!(v, [("tailscale".to_string(), "none".to_string(), true), ("postgresql@16".to_string(), "started".to_string(), false)]);
        assert!(parse_services(b"not json").is_empty());
    }

    /// RealRunner against a throwaway script (not Homebrew): merged stdout+stderr, exit status, argv passed verbatim.
    #[test]
    fn real_runner_merges_streams_and_passes_argv_without_a_shell() {
        let d = tmp("real");
        let script = d.join("fakebrew");
        std::fs::write(&script, "#!/bin/sh\necho \"out:$1\"\necho \"err:$1\" >&2\n[ \"$1\" = ok ]\n").unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let r = RealRunner::for_test(script.to_str().unwrap());
        let (mut got, mut lines) = (true, vec![]);
        got &= r.run(&["ok".into()], &mut |l| lines.push(l));
        lines.sort();
        assert!(got && lines == ["err:ok", "out:ok"], "{lines:?}");
        let mut lines = vec![];
        assert!(!r.run(&["$(touch pwned);x".into()], &mut |l| lines.push(l)));
        assert!(lines.contains(&"out:$(touch pwned);x".to_string()) && !Path::new("pwned").exists());
        assert_eq!(r.output(&["ok"]).unwrap(), b"out:ok\n");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn auto_update_policy_by_operation() {
        use AutoUpdate::{Default as Keep, Suppress};
        let cases: &[(&[&str], AutoUpdate)] = &[
            (&["list", "--formula", "--versions"], Suppress),
            (&["list", "--pinned"], Suppress),
            (&["leaves"], Suppress),
            (&["outdated", "--json=v2"], Suppress),
            (&["services", "list", "--json"], Suppress),
            (&["uses", "--installed", "wget"], Suppress),
            (&["uninstall", "--cask", "x"], Suppress),
            (&["uninstall", "--cask", "--zap", "x"], Suppress),
            (&["pin", "wget"], Suppress),
            (&["unpin", "wget"], Suppress),
            (&["services", "start", "x"], Suppress),
            (&["services", "restart", "x"], Suppress),
            (&["cleanup"], Suppress),
            (&["doctor"], Suppress),
            (&["bundle", "dump", "--file=/x"], Suppress),
            (&["bundle", "check"], Suppress),
            (&["something-new"], Suppress),
            (&[], Suppress),
            (&["install", "wget"], Keep),
            (&["install", "--cask", "x"], Keep),
            (&["upgrade"], Keep),
            (&["upgrade", "--cask", "x"], Keep),
            (&["reinstall", "x"], Keep),
            (&["update"], Keep),
            (&["update", "-q"], Keep),
            (&["bundle"], Keep),
            (&["bundle", "install"], Keep),
        ];
        for (args, want) in cases {
            assert_eq!(auto_update_policy(args), *want, "{args:?}");
        }
    }

    /// Fake brew prints the variable it sees: every operation, through both run() and output(), gets the policy;
    /// our own process environment is never modified.
    #[test]
    fn policy_is_applied_identically_by_run_and_output() {
        let d = tmp("env");
        let script = d.join("fakebrew");
        std::fs::write(&script, "#!/bin/sh\necho \"nau=${HOMEBREW_NO_AUTO_UPDATE:-unset}\"\n").unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let r = RealRunner::for_test(script.to_str().unwrap());
        let parent = std::env::var("HOMEBREW_NO_AUTO_UPDATE").ok();
        let inherited = format!("nau={}\n", parent.clone().unwrap_or("unset".into()));
        let ops: &[&[&str]] = &[
            &["outdated", "--json=v2"],
            &["uninstall", "x"],
            &["pin", "x"],
            &["services", "stop", "x"],
            &["cleanup"],
            &["doctor"],
            &["bundle", "dump"],
            &["update"],
            &["update", "-q"],
            &["install", "x"],
            &["upgrade"],
        ];
        for args in ops {
            let want = if auto_update_policy(args) == AutoUpdate::Suppress { "nau=1\n".to_string() } else { inherited.clone() };
            let owned: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let mut lines = vec![];
            assert!(r.run(&owned, &mut |l| lines.push(l)), "{args:?}");
            assert_eq!(format!("{}\n", lines.join("\n")), want, "run {args:?}");
            assert_eq!(String::from_utf8(r.output(args).unwrap()).unwrap(), want, "output {args:?}");
        }
        assert_eq!(std::env::var("HOMEBREW_NO_AUTO_UPDATE").ok(), parent);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn load_state_reads_everything_from_the_runner() {
        let fake = FakeRunner::new(
            vec![],
            vec![
                ("list --formula --versions", "wget\nopenssl@3\n"),
                ("list --cask --versions", "firefox\n"),
                ("leaves", "wget\n"),
                ("list --pinned", "openssl@3\n"),
                ("outdated --json=v2", r#"{"formulae":[{"name":"wget"}],"casks":[{"name":"firefox"}]}"#),
                ("services list --json", r#"[{"name":"postgresql@16","status":"started"}]"#),
            ],
        );
        let st = load_state(&fake).unwrap();
        assert_eq!(st.installed.len(), 3);
        assert!(st.outdated.contains(&(false, "wget".into())) && st.outdated.contains(&(true, "firefox".into())));
        assert_eq!((st.leaves.len(), st.pinned.len(), st.services.len()), (1, 1, 1));
        let (o, _) = parse_outdated(br#"{"formulae":[{"name":"a","pinned":true},{"name":"b","pinned":false}],"casks":[]}"#).unwrap();
        assert_eq!(o, [(false, "b".to_string())].into(), "pinned formulae can't be upgraded: not outdated");
        // garbage where JSON is expected is an error, not an empty state
        assert!(load_state(&FakeRunner::new(vec![], vec![("outdated --json=v2", "garbage")])).is_err());
    }

    #[test]
    fn an_update_to_the_version_already_installed_is_not_outdated() {
        let (o, v) = parse_outdated(
            br#"{"formulae":[],"casks":[
                {"name":"zed-delta","installed_versions":["0.29.1"],"current_version":"0.29.1"},
                {"name":"lulu","installed_versions":["4.5.7"],"current_version":"4.6.0"}]}"#,
        )
        .unwrap();
        assert_eq!(o, [(true, "lulu".to_string())].into(), "same version: nothing to install");
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn greedy_only_updates_are_flagged_and_merged_into_outdated() {
        let mut outputs = EMPTY_OK.to_vec();
        outputs.push((
            "outdated --json=v2 --greedy-auto-updates",
            r#"{"formulae":[],"casks":[{"name":"brave-browser","installed_versions":"1","current_version":"2"}]}"#,
        ));
        let st = load_state(&FakeRunner::new(vec![], outputs)).unwrap();
        assert!(st.greedy.contains(&(true, "brave-browser".into())) && st.outdated.contains(&(true, "brave-browser".into())));
        assert_eq!(st.outdated_ver[&(true, "brave-browser".into())], ("1".into(), "2".into()));
        // a failing --greedy call (absent here) leaves the plain list untouched
        assert!(load_state(&FakeRunner::new(vec![], EMPTY_OK.to_vec())).unwrap().greedy.is_empty());
    }

    #[test]
    fn dropping_greedy_keeps_only_the_plain_updates() {
        let mut outputs = EMPTY_OK.to_vec();
        outputs.retain(|(a, _)| *a != "outdated --json=v2");
        outputs.push(("outdated --json=v2", r#"{"formulae":[{"name":"wget"}],"casks":[]}"#));
        outputs.push((
            "outdated --json=v2 --greedy-auto-updates",
            r#"{"formulae":[{"name":"wget"}],"casks":[{"name":"brave-browser","installed_versions":"1","current_version":"2"}]}"#,
        ));
        let mut st = load_state(&FakeRunner::new(vec![], outputs)).unwrap();
        st.drop_greedy();
        assert_eq!(st.outdated, [(false, "wget".to_string())].into());
        assert!(st.greedy.is_empty() && !st.outdated_ver.contains_key(&(true, "brave-browser".into())));
    }

    #[test]
    fn run_brew_ends_with_an_outcome_line() {
        let d = tmp("outcome");
        for (ok, last) in [(true, "Completato"), (false, "Non riuscito")] {
            let (tx, rx) = std::sync::mpsc::channel();
            run_brew(&FakeRunner::new(vec![(ok, vec![])], vec![]), &tx, &["upgrade".into()], &d);
            let lines: Vec<_> = rx.try_iter().filter_map(|m| if let Msg::Log(l) = m { Some(l) } else { None }).collect();
            assert_eq!(lines.last().map(String::as_str), Some(last));
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    const EMPTY_OK: [(&str, &str); 6] = [
        ("list --formula --versions", ""),
        ("list --cask --versions", ""),
        ("leaves", ""),
        ("list --pinned", ""),
        ("outdated --json=v2", r#"{"formulae":[],"casks":[]}"#),
        ("services list --json", "[]"),
    ];

    #[test]
    fn really_empty_installation_is_ok_and_empty() {
        let st = load_state(&FakeRunner::new(vec![], EMPTY_OK.to_vec())).unwrap();
        assert!(st.installed.is_empty() && st.outdated.is_empty() && st.services.is_empty());
    }

    #[test]
    fn missing_or_failing_brew_is_an_error() {
        // nothing answers (brew missing)
        let e = load_state(&FakeRunner::new(vec![], vec![])).unwrap_err();
        assert!(e.contains("Homebrew") && e.contains("list --formula"), "{e}");
        // one essential read fails
        for (skip, (cmd, _)) in EMPTY_OK.iter().enumerate().take(5) {
            let mut o = EMPTY_OK.to_vec();
            o.remove(skip);
            assert!(load_state(&FakeRunner::new(vec![], o)).is_err(), "without {cmd}");
        }
        // services are best-effort
        let st = load_state(&FakeRunner::new(vec![], EMPTY_OK[..5].to_vec())).unwrap();
        assert!(st.services.is_empty());
    }

    #[test]
    fn real_runner_reports_nonzero_exit_and_missing_binary_as_errors() {
        let d = tmp("state-err");
        let bad = d.join("brew-bad");
        std::fs::write(&bad, "#!/bin/sh\necho partial\nexit 3\n").unwrap();
        let good = d.join("brew-good");
        std::fs::write(&good, "#!/bin/sh\nexit 0\n").unwrap();
        for f in [&bad, &good] {
            std::fs::set_permissions(f, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        assert!(load_state(&RealRunner::for_test(bad.to_str().unwrap())).is_err());
        assert!(RealRunner::for_test(d.join("nope").to_str().unwrap()).output(&["list"]).is_none());
        assert!(load_state(&RealRunner::for_test(d.join("nope").to_str().unwrap())).is_err());
        // exit 0 with no output: a successful empty read (outdated JSON is empty, hence unparsable -> error)
        assert_eq!(RealRunner::for_test(good.to_str().unwrap()).output(&["list"]), Some(vec![]));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
