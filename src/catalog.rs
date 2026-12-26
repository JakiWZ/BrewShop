use crate::category::Category;
use crate::i18n::t;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

#[derive(Clone, Default, Debug)]
pub struct Pkg {
    pub cask: bool,
    pub name: String,
    pub title: String, // cask display name, searched too
    pub desc: String,
    pub version: String,
    pub homepage: String,
    pub license: String, // formulae only; the cask API has none
    pub deps: Vec<String>,
    pub deprecated: bool,        // still installable, but Homebrew plans to drop it
    pub disabled: bool,          // Homebrew refuses to install it
    pub caveats: String,         // Homebrew's own notes for whoever installs it
    pub risks: Vec<Risk>,        // why installing it is not safe (empty = nothing known)
    pub risky_deps: Vec<String>, // unsafe formulae this one needs, directly or not
    pub unverified: bool,        // cask without checksum: said in its details, but not unsafe by itself
    pub category: Category,
    pub installs: u32, // installations in the last 30 days (Homebrew's analytics); 0 = unknown
    pub rank: u32,     // position by `installs` among all packages; 0 = no figure
    pub hay: String,   // lowercased name+title+desc, built once so searching doesn't allocate per keystroke
}

/// What makes a package unsafe: shown before the download, which then needs the administrator password.
#[derive(Debug, Clone, PartialEq)]
pub enum Risk {
    /// With Homebrew's `deprecation_reason`: a code or a free English text.
    Deprecated(String),
    Http,
    /// A tap other than homebrew/core and homebrew/cask.
    Tap(String),
    /// An unsafe formula that would be downloaded along with the package.
    Dependency(String),
}

impl Risk {
    pub fn describe(&self) -> String {
        match self {
            Risk::Deprecated(code) => {
                let why = match code.as_str() {
                    "discontinued" => t("non più sviluppato", "discontinued"),
                    "unmaintained" => t("senza manutenzione", "unmaintained"),
                    "repo_archived" => t("repository archiviato", "repository archived"),
                    "repo_removed" => t("repository rimosso", "repository removed"),
                    "deprecated_upstream" => t("abbandonato dagli autori", "deprecated by its authors"),
                    "unsupported" => t("non supportato", "unsupported"),
                    "fails_gatekeeper_check" => t("non supera il controllo di sicurezza di macOS (Gatekeeper)", "fails the macOS security check (Gatekeeper)"),
                    "checksum_mismatch" => t("il file scaricato cambia senza preavviso", "the downloaded file changes without notice"),
                    "" => t("motivo non indicato", "no reason given"),
                    other => other,
                };
                crate::tf!("Deprecato da Homebrew: {why}", "Deprecated by Homebrew: {why}")
            }
            Risk::Http => t("Scaricato via http, senza cifratura", "Downloaded over http, without encryption").into(),
            Risk::Tap(tap) => crate::tf!("Da un tap di terze parti: {tap}", "From a third-party tap: {tap}"),
            Risk::Dependency(name) => crate::tf!("Installa anche una dipendenza non sicura: {name}", "Also installs an unsafe dependency: {name}"),
        }
    }
}

fn risks(deprecated: bool, reason: Option<String>, url: Option<&str>, tap: Option<String>) -> Vec<Risk> {
    let tap = tap.filter(|t| !matches!(t.as_str(), "" | "homebrew/core" | "homebrew/cask"));
    [deprecated.then(|| Risk::Deprecated(reason.unwrap_or_default())), url.is_some_and(|u| u.starts_with("http://")).then_some(Risk::Http), tap.map(Risk::Tap)]
        .into_iter()
        .flatten()
        .collect()
}

impl Pkg {
    pub fn with_hay(mut self) -> Self {
        self.category = crate::category::of(self.cask, &self.name, &self.desc);
        self.hay = format!("{}\n{}\n{}", self.name, self.title, self.desc).to_lowercase();
        self
    }
}

#[derive(Deserialize)]
struct RawFormula {
    name: String,
    desc: Option<String>,
    homepage: Option<String>,
    license: Option<String>,
    versions: Option<RawVersions>,
    #[serde(default)]
    dependencies: Vec<String>,
    deprecated: Option<bool>,
    disabled: Option<bool>,
    caveats: Option<String>,
    deprecation_reason: Option<String>,
    tap: Option<String>,
    urls: Option<serde_json::Value>,
}
#[derive(Deserialize)]
struct RawVersions {
    stable: Option<String>,
}
#[derive(Deserialize)]
struct RawCask {
    token: String,
    #[serde(default)]
    name: Vec<String>,
    desc: Option<String>,
    homepage: Option<String>,
    version: Option<String>,
    deprecated: Option<bool>,
    disabled: Option<bool>,
    caveats: Option<String>,
    deprecation_reason: Option<String>,
    tap: Option<String>,
    url: Option<String>,
    sha256: Option<String>,
}

pub fn parse_formulae(json: &[u8]) -> serde_json::Result<Vec<Pkg>> {
    Ok(serde_json::from_slice::<Vec<RawFormula>>(json)?
        .into_iter()
        .map(|f| {
            let url = f.urls.as_ref().and_then(|u| u["stable"]["url"].as_str());
            Pkg {
                risky_deps: vec![],
                unverified: false,
                category: Default::default(),
                installs: 0,
                rank: 0,
                risks: risks(f.deprecated.unwrap_or(false), f.deprecation_reason, url, f.tap),
                cask: false,
                name: f.name,
                title: String::new(),
                desc: f.desc.unwrap_or_default(),
                version: f.versions.and_then(|v| v.stable).unwrap_or_default(),
                homepage: f.homepage.unwrap_or_default(),
                license: f.license.unwrap_or_default(),
                deps: f.dependencies,
                deprecated: f.deprecated.unwrap_or(false),
                disabled: f.disabled.unwrap_or(false),
                caveats: f.caveats.unwrap_or_default(),
                hay: String::new(),
            }
            .with_hay()
        })
        .collect())
}

pub fn parse_casks(json: &[u8]) -> serde_json::Result<Vec<Pkg>> {
    Ok(serde_json::from_slice::<Vec<RawCask>>(json)?
        .into_iter()
        .map(|c| {
            Pkg {
                risky_deps: vec![],
                unverified: c.sha256.as_deref() == Some("no_check"),
                category: Default::default(),
                installs: 0,
                rank: 0,
                risks: risks(c.deprecated.unwrap_or(false), c.deprecation_reason, c.url.as_deref(), c.tap),
                cask: true,
                name: c.token,
                title: c.name.into_iter().next().unwrap_or_default(),
                desc: c.desc.unwrap_or_default(),
                version: c.version.unwrap_or_default(),
                homepage: c.homepage.unwrap_or_default(),
                license: String::new(),
                deps: vec![],
                deprecated: c.deprecated.unwrap_or(false),
                disabled: c.disabled.unwrap_or(false),
                caveats: c.caveats.unwrap_or_default(),
                hay: String::new(),
            }
            .with_hay()
        })
        .collect())
}

/// `brew info --installed --json=v2`: the same entries as the API, for what is installed (third-party taps included).
pub fn parse_info(json: &[u8]) -> Vec<Pkg> {
    let v: serde_json::Value = serde_json::from_slice(json).unwrap_or_default();
    let part = |field: &str, cask| parse(cask, &serde_json::to_vec(&v[field]).unwrap_or_default()).unwrap_or_default();
    [part("formulae", false), part("casks", true)].concat()
}

pub const FORMULA_URL: &str = "https://formulae.brew.sh/api/formula.json";
pub const CASK_URL: &str = "https://formulae.brew.sh/api/cask.json";
/// (cache file, URL, is_cask)
const FILES: [(&str, &str, bool); 2] = [("formula.json", FORMULA_URL, false), ("cask.json", CASK_URL, true)];
/// How long a refresh waits for another one before serving the cache instead. Short on purpose, and not zero:
/// a thread forking elsewhere can hold a close-on-exec copy of the lock fd for a moment.
const LOCK_WAIT: Duration = Duration::from_millis(500);
/// A cache younger than this is used without touching the network.
pub const TTL: Duration = Duration::from_secs(86400);

pub fn cache_dir() -> PathBuf {
    crate::brew::home().join("Library/Caches/brewshop")
}

#[derive(Debug, Clone, PartialEq)]
pub enum CatalogStatus {
    /// Just downloaded, validated and swapped in.
    Fresh,
    /// Valid cache, still young (or another refresh is in progress elsewhere).
    Cached { age: Duration },
    /// Refresh failed: the previous valid catalog is kept.
    Stale { age: Duration, error: String },
    /// No valid catalog and the refresh failed.
    Unavailable { error: String },
}

impl CatalogStatus {
    pub fn error(&self) -> Option<&str> {
        match self {
            Self::Stale { error, .. } | Self::Unavailable { error } => Some(error),
            _ => None,
        }
    }
}

pub struct CatalogOutcome {
    /// New data to show. `None`: keep what the GUI already has (or there is nothing at all).
    pub pkgs: Option<Vec<Pkg>>,
    pub status: CatalogStatus,
}

#[derive(PartialEq)]
pub enum Level {
    Ok,
    Warn,
    Error,
}

pub fn age_text(age: Duration) -> String {
    match age.as_secs() {
        s if s < 60 => t("meno di 1 min fa", "less than 1 min ago").into(),
        s if s < 3600 => crate::tf!("{} min fa", "{} min ago", s / 60),
        s if s < 48 * 3600 => crate::tf!("{} h fa", "{} h ago", s / 3600),
        s => crate::tf!("{} giorni fa", "{} days ago", s / 86400),
    }
}

/// Text for the top bar, its severity, and the detail for the tooltip.
pub fn status_label(s: &CatalogStatus) -> (String, Level, Option<String>) {
    match s {
        CatalogStatus::Fresh => (t("Catalogo aggiornato", "Catalog up to date").into(), Level::Ok, None),
        CatalogStatus::Cached { age } => (crate::tf!("Catalogo aggiornato ({})", "Catalog up to date ({})", age_text(*age)), Level::Ok, None),
        CatalogStatus::Stale { age, error } => (
            crate::tf!("Catalogo non aggiornato: uso la cache ({})", "Catalog not refreshed: using the cache ({})", age_text(*age)),
            Level::Warn,
            Some(crate::tf!("Aggiornamento fallito: {error}", "Refresh failed: {error}")),
        ),
        CatalogStatus::Unavailable { error } => (
            t("Catalogo non disponibile (offline?): solo pacchetti installati", "Catalog unavailable (offline?): installed packages only").into(),
            Level::Error,
            Some(crate::tf!("Aggiornamento fallito: {error}", "Refresh failed: {error}")),
        ),
    }
}

/// (cache file, URL, is_cask): how often each package was installed. Optional: without it the lists stay alphabetical.
const POPULARITY: [(&str, &str, bool); 2] = [
    ("popularity-formula.json", "https://formulae.brew.sh/api/analytics/install-on-request/30d.json", false),
    ("popularity-cask.json", "https://formulae.brew.sh/api/analytics/cask-install/30d.json", true),
];

/// Name to install count. Anything unexpected is skipped; the counts come as text with thousands separators.
fn parse_popularity(bytes: &[u8], cask: bool) -> HashMap<String, u32> {
    let v: serde_json::Value = serde_json::from_slice(bytes).unwrap_or_default();
    let key = if cask { "cask" } else { "formula" };
    v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| Some((i[key].as_str()?.to_string(), i["count"].as_str()?.replace(',', "").parse().ok()?)))
        .collect()
}

/// Fill `installs`, downloading when a `source` is given and falling back to the last good copy on disk.
pub fn add_popularity(pkgs: &mut [Pkg], dir: &Path, source: Option<&dyn CatalogSource>) {
    for (file, url, cask) in POPULARITY {
        let path = dir.join(file);
        let downloaded = source.and_then(|s| s.fetch(url).ok()).and_then(|bytes| {
            let counts = parse_popularity(&bytes, cask);
            if counts.is_empty() {
                return None;
            }
            // a failed write only costs the offline copy
            let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
            if std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, &path)).is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            Some(counts)
        });
        let counts = downloaded.unwrap_or_else(|| std::fs::read(&path).map_or_else(|_| Default::default(), |b| parse_popularity(&b, cask)));
        for p in pkgs.iter_mut().filter(|p| p.cask == cask) {
            p.installs = counts.get(&p.name).copied().unwrap_or(0);
        }
    }
    // one ranking for apps and tools together, the order Discover shows them in
    let mut ranked: Vec<usize> = (0..pkgs.len()).filter(|&i| pkgs[i].installs > 0).collect();
    ranked.sort_by_key(|&i| std::cmp::Reverse(pkgs[i].installs));
    for (n, i) in ranked.into_iter().enumerate() {
        pkgs[i].rank = n as u32 + 1;
    }
}

/// Where the catalog bytes come from. The real one is HTTP; tests script it.
pub trait CatalogSource: Send + Sync {
    fn fetch(&self, url: &str) -> Result<Vec<u8>, String>;
}

pub struct UreqSource {
    agent: ureq::Agent,
}

impl UreqSource {
    pub fn new() -> Self {
        // a server that doesn't answer fails fast; a slow link gets time for the ~8 MB (gzip) of both files, but a hung
        // connection must not leave the GUI "loading" forever
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_global(Some(Duration::from_secs(600)))
            .build();
        Self { agent: config.into() }
    }
}

impl CatalogSource for UreqSource {
    /// non-2xx is an error; ureq also errors when the connection closes before `Content-Length` bytes arrived.
    fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
        let resp = self.agent.get(url).call().map_err(|e| e.to_string())?;
        resp.into_body().with_config().limit(200 << 20).read_to_vec().map_err(|e| e.to_string())
    }
}

fn parse(cask: bool, bytes: &[u8]) -> serde_json::Result<Vec<Pkg>> {
    if cask { parse_casks(bytes) } else { parse_formulae(bytes) }
}

fn merge(parts: Vec<Vec<Pkg>>) -> Vec<Pkg> {
    let mut all: Vec<Pkg> = parts.into_iter().flatten().collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    mark_risky_deps(&mut all);
    all
}

/// Done once per load: the lists ask about every visible row at every frame.
/// shortcut: formula dependencies only; a cask's `depends_on` is not read (none leads to an unsafe one today).
fn mark_risky_deps(all: &mut [Pkg]) {
    let formulae: HashMap<&str, &Pkg> = all.iter().filter(|p| !p.cask).map(|p| (p.name.as_str(), p)).collect();
    let found: Vec<Vec<String>> = all
        .iter()
        .map(|p| {
            if p.cask {
                return vec![];
            }
            let (mut seen, mut todo, mut bad) = (HashSet::new(), p.deps.iter().collect::<Vec<_>>(), vec![]);
            while let Some(name) = todo.pop() {
                if let Some(dep) = formulae.get(name.as_str()).filter(|_| seen.insert(name)) {
                    todo.extend(&dep.deps);
                    if !dep.risks.is_empty() {
                        bad.push(name.clone());
                    }
                }
            }
            bad.sort();
            bad
        })
        .collect();
    for (p, bad) in all.iter_mut().zip(found) {
        p.risky_deps = bad;
    }
}

/// The pair of cache files, both parsed and non-empty, or nothing. A broken file is left alone, never deleted.
struct Cached {
    parts: Vec<Vec<Pkg>>,
    age: Duration,
}

/// `parse: false` reads only the files' age (`parts` stays empty): for a caller that already shows a catalog,
/// parsing 50 MB on every failed offline retry would be pure CPU burn.
fn read_cache(dir: &Path, now: SystemTime, parse_it: bool) -> Option<Cached> {
    let mut parts = vec![];
    let mut age = Duration::ZERO;
    for (file, _, cask) in FILES {
        let path = dir.join(file);
        let modified = std::fs::metadata(&path).ok()?.modified();
        if parse_it {
            parts.push(parse(cask, &std::fs::read(&path).ok()?).ok().filter(|p| !p.is_empty())?);
        }
        age = age.max(modified.ok().and_then(|t| now.duration_since(t).ok()).unwrap_or(TTL));
    }
    Some(Cached { parts, age })
}

/// The cache as it is, whatever its age and without the network: something to show at once while the refresh runs.
pub fn cached_catalog(dir: &Path, now: SystemTime) -> Option<CatalogOutcome> {
    read_cache(dir, now, true).map(|c| CatalogOutcome { status: CatalogStatus::Cached { age: c.age }, pkgs: Some(merge(c.parts)) })
}

/// Temp files of one refresh; whatever is still listed when this drops is removed (error, panic, early return).
struct Tmp(Vec<PathBuf>);

impl Drop for Tmp {
    fn drop(&mut self) {
        self.0.iter().for_each(|p| drop(std::fs::remove_file(p)));
    }
}

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Download, validate and write both files to temp names next to the targets; nothing is replaced yet.
/// All-or-nothing: only when both are good are they renamed over the cache, so the pair is never half updated.
/// `old_len(i)`: how many entries the current cache has for file `i`; only asked once a download has parsed.
fn download_pair(dir: &Path, source: &dyn CatalogSource, old_len: &dyn Fn(usize) -> Option<usize>) -> Result<Vec<Vec<Pkg>>, String> {
    let mut tmp = Tmp(vec![]);
    let (mut parts, mut targets) = (vec![], vec![]);
    for (i, (file, url, cask)) in FILES.into_iter().enumerate() {
        let bytes = source.fetch(url).map_err(|e| format!("{file}: {e}"))?;
        let pkgs = parse(cask, &bytes).map_err(|e| crate::tf!("{file}: JSON non valido ({e})", "{file}: invalid JSON ({e})"))?;
        if pkgs.is_empty() {
            return Err(crate::tf!("{file}: catalogo vuoto", "{file}: empty catalog"));
        }
        // a response that parses but is far smaller than what we already have is not trusted
        if let Some(old) = old_len(i).filter(|n| pkgs.len() < n / 2) {
            return Err(crate::tf!("{file}: risposta sospetta ({} voci contro {old})", "{file}: suspicious response ({} entries against {old})", pkgs.len()));
        }
        let path = dir.join(format!("{file}.{}.{}.tmp", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        tmp.0.push(path.clone());
        let mut f = std::fs::File::create(&path).map_err(|e| format!("{file}: {e}"))?;
        f.write_all(&bytes).and_then(|_| f.sync_all()).map_err(|e| crate::tf!("{file}: scrittura fallita ({e})", "{file}: write failed ({e})"))?;
        targets.push(dir.join(file));
        parts.push(pkgs);
    }
    // both validated: swap in, atomically per file. ponytail: the two renames are not atomic together
    for (from, to) in tmp.0.iter().zip(&targets) {
        std::fs::rename(from, to).map_err(|e| crate::tf!("sostituzione di {} fallita ({e})", "replacing {} failed ({e})", to.display()))?;
    }
    tmp.0.clear();
    Ok(parts)
}

/// Leftovers of crashed refreshes. Only called while holding catalog.lock, so no live refresh can own them.
fn sweep_tmp(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".tmp") && FILES.iter().any(|(f, _, _)| name.starts_with(&format!("{f}."))) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Load the catalog: from the cache when young, otherwise refresh it. The previous valid cache is never removed
/// and never replaced by anything that has not been fully validated. `have_data`: the GUI already shows a
/// catalog, so a failed refresh can answer `pkgs: None` instead of re-reading the disk.
pub fn load_catalog(dir: &Path, source: &dyn CatalogSource, force: bool, have_data: bool, now: SystemTime) -> CatalogOutcome {
    let cached = read_cache(dir, now, !have_data);
    let keep = |c: Option<Cached>, status: &dyn Fn(Duration) -> CatalogStatus, none: CatalogStatus| match c {
        Some(c) => CatalogOutcome { status: status(c.age), pkgs: (!have_data).then(|| merge(c.parts)) },
        None => CatalogOutcome { pkgs: None, status: none },
    };
    if !force && cached.as_ref().is_some_and(|c| c.age < TTL) {
        return keep(cached, &|age| CatalogStatus::Cached { age }, CatalogStatus::Fresh);
    }
    // one refresh at a time on this machine (threads and other BrewShop instances alike)
    let _lock = match crate::lock::acquire(&dir.join("catalog.lock"), LOCK_WAIT, "catalogo", &mut |_| {}) {
        Ok(g) => g,
        Err(crate::lock::LockError::Timeout | crate::lock::LockError::Cancelled) => {
            let none =
                CatalogStatus::Unavailable { error: t("un altro aggiornamento del catalogo è in corso", "another catalog refresh is in progress").into() };
            return keep(cached, &|age| CatalogStatus::Cached { age }, none);
        }
        Err(crate::lock::LockError::Io(e)) => {
            let error = crate::tf!("lock del catalogo non disponibile ({e})", "catalog lock unavailable ({e})");
            return keep(cached, &|age| CatalogStatus::Stale { age, error: error.clone() }, CatalogStatus::Unavailable { error: error.clone() });
        }
    };
    // someone may have published while we waited: re-read, and don't download what is already there
    let before = cached.as_ref().map(|c| c.age);
    let cached = read_cache(dir, now, !have_data);
    if cached.as_ref().is_some_and(|c| c.age < TTL && before.is_none_or(|b| c.age < b)) {
        let fresh = if have_data { read_cache(dir, now, true) } else { cached };
        return CatalogOutcome { pkgs: fresh.map(|c| merge(c.parts)), status: CatalogStatus::Fresh };
    }
    sweep_tmp(dir);
    // with `have_data` the cache was not parsed above: parse it only now that a download has arrived to compare with
    let parsed = std::cell::OnceCell::new();
    let old_len = |i: usize| {
        let c = if have_data { parsed.get_or_init(|| read_cache(dir, now, true)).as_ref() } else { cached.as_ref() };
        c.map(|c| c.parts[i].len())
    };
    match download_pair(dir, source, &old_len) {
        Ok(parts) => CatalogOutcome { pkgs: Some(merge(parts)), status: CatalogStatus::Fresh },
        Err(error) => keep(cached, &|age| CatalogStatus::Stale { age, error: error.clone() }, CatalogStatus::Unavailable { error: error.clone() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn popularity_is_downloaded_kept_and_survives_bad_answers() {
        struct Stats(Result<&'static str, ()>);
        impl CatalogSource for Stats {
            fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
                let body = self.0.map_err(|_| "offline".to_string())?;
                Ok(if url.contains("cask-install") { body.replace("KEY", "cask") } else { body.replace("KEY", "formula") }.into_bytes())
            }
        }
        let dir = std::env::temp_dir().join(format!("brewshop-pop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut pkgs = vec![Pkg { name: "a".into(), cask: true, ..Default::default() }, Pkg { name: "a".into(), ..Default::default() }];
        add_popularity(&mut pkgs, &dir, None);
        assert_eq!([pkgs[0].installs, pkgs[1].installs], [0, 0], "nothing cached yet");
        let good = Stats(Ok(r#"{"items":[{"KEY":"a","count":"513,959"},{"KEY":"b","count":"x"},{"count":"3"}]}"#));
        add_popularity(&mut pkgs, &dir, Some(&good));
        assert_eq!([pkgs[0].installs, pkgs[1].installs], [513_959, 513_959]);
        assert_eq!([pkgs[0].rank, pkgs[1].rank], [1, 2], "one ranking across apps and tools");
        for bad in [Stats(Err(())), Stats(Ok("<html>")), Stats(Ok(r#"{"items":[]}"#))] {
            pkgs[0].installs = 0;
            add_popularity(&mut pkgs, &dir, Some(&bad));
            assert_eq!(pkgs[0].installs, 513_959, "the last good copy stays");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unsafe_packages_say_why() {
        let c = parse_casks(
            br#"[{"token":"a","deprecated":true,"deprecation_reason":"discontinued","sha256":"no_check","url":"http://x/a.dmg","tap":"me/tap"},
                 {"token":"b","sha256":"ab12","url":"https://x/b.dmg","tap":"homebrew/cask"},
                 {"token":"c","sha256":"no_check","url":"https://x/c.dmg","tap":"homebrew/cask"}]"#,
        )
        .unwrap();
        assert_eq!(c[0].risks, [Risk::Deprecated("discontinued".into()), Risk::Http, Risk::Tap("me/tap".into())]);
        assert!(c[1].risks.is_empty());
        assert!(c[2].risks.is_empty(), "a missing checksum alone is not unsafe");
        assert_eq!([c[0].unverified, c[1].unverified, c[2].unverified], [true, false, true]);
        let f =
            parse_formulae(br#"[{"name":"f","urls":{"stable":{"url":"http://x/f.tar.gz"}},"tap":"homebrew/core"},{"name":"g","urls":{},"tap":null}]"#).unwrap();
        assert_eq!(f[0].risks, [Risk::Http]);
        assert!(f[1].risks.is_empty());
    }

    #[test]
    fn unsafe_dependencies_are_found_through_the_whole_tree() {
        let f = parse_formulae(
            br#"[{"name":"app","dependencies":["mid","gone"]},{"name":"mid","dependencies":["old","app"]},
                 {"name":"old","deprecated":true},{"name":"safe","dependencies":[]}]"#,
        )
        .unwrap();
        let all = merge(vec![f]);
        let bad = |n: &str| all.iter().find(|p| p.name == n).unwrap().risky_deps.clone();
        assert_eq!(bad("app"), ["old"], "indirect, with a cycle and a dependency missing from the catalog");
        assert_eq!(bad("mid"), ["old"]);
        assert!(bad("old").is_empty() && bad("safe").is_empty());
    }

    #[test]
    fn parses_api_samples() {
        let f =
            parse_formulae(br#"[{"name":"wget","desc":"Get files","homepage":"https://x","versions":{"stable":"1.2"},"dependencies":["openssl"]}]"#).unwrap();
        assert_eq!((f[0].name.as_str(), f[0].version.as_str(), f[0].deps.len()), ("wget", "1.2", 1));
        let c = parse_casks(br#"[{"token":"firefox","desc":null,"homepage":"https://y","version":"9"}]"#).unwrap();
        assert!(c[0].cask && c[0].desc.is_empty() && !c[0].deprecated && c[0].caveats.is_empty());
        let c = parse_casks(br#"[{"token":"old","deprecated":true,"disabled":true,"caveats":"needs Rosetta"}]"#).unwrap();
        assert!(c[0].deprecated && c[0].disabled && c[0].caveats == "needs Rosetta");
        let info = parse_info(br#"{"formulae":[{"name":"mytool","desc":"From a tap","caveats":null}],"casks":[{"token":"myapp","version":"2"}]}"#);
        assert_eq!(info.iter().map(|p| (p.cask, p.name.as_str())).collect::<Vec<_>>(), [(false, "mytool"), (true, "myapp")]);
        assert!(parse_info(b"garbage").is_empty());
    }

    /// Replaces the old test that read the real catalog cache from $HOME.
    #[test]
    fn cask_title_comes_from_first_display_name() {
        let c = parse_casks(br#"[{"token":"visual-studio-code","name":["Visual Studio Code","VS Code"],"desc":"Editor"}]"#).unwrap();
        assert_eq!(c[0].title, "Visual Studio Code");
        assert!(c[0].hay.contains("visual studio code"));
        assert!(parse_formulae(b"[]").unwrap().is_empty());
        assert!(parse_casks(b"not json").is_err());
    }

    use std::collections::HashMap;
    use std::io::Read;
    use std::net::TcpListener;
    use std::process::{Command, Stdio};
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{Receiver, Sender, channel};

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("brewshop-cat-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn formulae(n: usize) -> Vec<u8> {
        let items: Vec<_> = (0..n).map(|i| format!(r#"{{"name":"f{i}","desc":"d","homepage":"h","versions":{{"stable":"1"}}}}"#)).collect();
        format!("[{}]", items.join(",")).into_bytes()
    }

    fn casks(n: usize) -> Vec<u8> {
        let items: Vec<_> = (0..n).map(|i| format!(r#"{{"token":"c{i}","name":["C{i}"],"desc":"d","homepage":"h","version":"1"}}"#)).collect();
        format!("[{}]", items.join(",")).into_bytes()
    }

    /// Scripted source: per-URL result, call counter, optional gate that holds the first fetch.
    struct Fake {
        resp: Mutex<HashMap<&'static str, Result<Vec<u8>, String>>>,
        calls: AtomicUsize,
        gate: Mutex<Option<(Sender<()>, Receiver<()>)>>,
    }

    impl Fake {
        fn new(f: Result<Vec<u8>, String>, c: Result<Vec<u8>, String>) -> Self {
            Self { resp: Mutex::new([(FORMULA_URL, f), (CASK_URL, c)].into()), calls: AtomicUsize::new(0), gate: Mutex::new(None) }
        }
        fn ok(nf: usize, nc: usize) -> Self {
            Self::new(Ok(formulae(nf)), Ok(casks(nc)))
        }
        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl CatalogSource for Fake {
        fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some((entered, release)) = self.gate.lock().unwrap().take() {
                entered.send(()).unwrap();
                release.recv().unwrap();
            }
            self.resp.lock().unwrap()[url].clone()
        }
    }

    /// Never reached: proves no network was used.
    struct NoNetwork;
    impl CatalogSource for NoNetwork {
        fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
            panic!("network used for {url}")
        }
    }

    fn seed(dir: &Path, nf: usize, nc: usize, age: Duration) -> (Vec<u8>, Vec<u8>) {
        let (f, c) = (formulae(nf), casks(nc));
        std::fs::write(dir.join("formula.json"), &f).unwrap();
        std::fs::write(dir.join("cask.json"), &c).unwrap();
        for file in ["formula.json", "cask.json"] {
            std::fs::File::options().write(true).open(dir.join(file)).unwrap().set_modified(SystemTime::now() - age).unwrap();
        }
        (f, c)
    }

    fn on_disk(dir: &Path) -> (Vec<u8>, Vec<u8>) {
        (std::fs::read(dir.join("formula.json")).unwrap(), std::fs::read(dir.join("cask.json")).unwrap())
    }

    fn tmp_files(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> =
            std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".tmp")).collect();
        v.sort();
        v
    }

    const OLD: Duration = Duration::from_secs(30 * 3600);

    #[test]
    fn a_caller_with_data_gets_the_age_without_parsing_and_the_cache_can_be_shown_at_any_age() {
        let d = tmp("noparse");
        seed(&d, 4, 3, OLD);
        let o = cached_catalog(&d, SystemTime::now()).unwrap();
        assert!(matches!(o.status, CatalogStatus::Cached { age } if age >= OLD) && o.pkgs.unwrap().len() == 7);
        // an unparsable file proves the failed refresh never parsed it: the status comes from the files' age alone
        std::fs::write(d.join("formula.json"), b"not json").unwrap();
        let off = Fake::new(Err("offline".into()), Err("offline".into()));
        let o = load_catalog(&d, &off, true, true, SystemTime::now());
        assert!(matches!(o.status, CatalogStatus::Stale { .. }) && o.pkgs.is_none(), "{:?}", o.status);
        assert!(cached_catalog(&d, SystemTime::now()).is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn successful_download_replaces_the_cache_with_validated_data() {
        let d = tmp("ok");
        seed(&d, 4, 4, OLD);
        let src = Fake::ok(10, 6);
        let o = load_catalog(&d, &src, false, false, SystemTime::now());
        assert_eq!(o.status, CatalogStatus::Fresh);
        let pkgs = o.pkgs.unwrap();
        assert_eq!((pkgs.len(), pkgs.iter().filter(|p| p.cask).count()), (16, 6));
        assert!(pkgs.windows(2).all(|w| w[0].name <= w[1].name));
        assert_eq!(on_disk(&d), (formulae(10), casks(6)));
        assert!(tmp_files(&d).is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn network_error_keeps_the_previous_cache_byte_for_byte() {
        let d = tmp("net");
        let before = seed(&d, 5, 3, OLD);
        let src = Fake::new(Err("connessione rifiutata".into()), Err("connessione rifiutata".into()));
        let o = load_catalog(&d, &src, false, false, SystemTime::now());
        assert!(matches!(&o.status, CatalogStatus::Stale { error, .. } if error.contains("formula.json") && error.contains("rifiutata")), "{:?}", o.status);
        assert_eq!(o.pkgs.unwrap().len(), 8, "the stale cache is still served");
        assert_eq!(on_disk(&d), before);
        assert!(tmp_files(&d).is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn invalid_or_truncated_json_is_rejected_and_nothing_is_replaced() {
        let d = tmp("bad");
        let before = seed(&d, 5, 3, OLD);
        let full = formulae(20);
        for body in [b"<html>502 Bad Gateway</html>".to_vec(), full[..full.len() / 2].to_vec(), b"[]".to_vec(), b"{}".to_vec()] {
            let o = load_catalog(&d, &Fake::new(Ok(body), Ok(casks(3))), true, true, SystemTime::now());
            assert!(matches!(&o.status, CatalogStatus::Stale { error, .. } if error.starts_with("formula.json")), "{:?}", o.status);
            assert!(o.pkgs.is_none(), "have_data: the GUI keeps what it has");
            assert_eq!(on_disk(&d), before);
            assert!(tmp_files(&d).is_empty());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_failing_second_catalog_publishes_nothing_not_even_the_first() {
        let d = tmp("second");
        let before = seed(&d, 5, 3, OLD);
        let src = Fake::new(Ok(formulae(50)), Err("HTTP 503".into()));
        let o = load_catalog(&d, &src, false, false, SystemTime::now());
        assert!(matches!(&o.status, CatalogStatus::Stale { error, .. } if error.starts_with("cask.json")), "{:?}", o.status);
        assert_eq!(o.pkgs.unwrap().len(), 8, "old, coherent pair: no new formulae next to old casks");
        assert_eq!(on_disk(&d), before);
        assert_eq!(src.calls(), 2);
        assert!(tmp_files(&d).is_empty(), "the downloaded-but-unused formulae are cleaned up");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_suspiciously_small_response_is_not_trusted() {
        let d = tmp("small");
        let before = seed(&d, 100, 100, OLD);
        let o = load_catalog(&d, &Fake::ok(10, 100), true, true, SystemTime::now());
        assert!(matches!(&o.status, CatalogStatus::Stale { error, .. } if error.contains("sospetta")), "{:?}", o.status);
        assert_eq!(on_disk(&d), before);
        // a catalog that merely shrank a bit is fine
        assert_eq!(load_catalog(&d, &Fake::ok(80, 100), true, true, SystemTime::now()).status, CatalogStatus::Fresh);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// A refresh that dies (here: abort during the second download) leaves the old cache intact.
    #[test]
    fn child_helper() {
        if std::env::var("BREWSHOP_CAT_HELPER").is_err() {
            return;
        }
        struct Dies;
        impl CatalogSource for Dies {
            fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
                if url == CASK_URL {
                    std::process::abort();
                }
                Ok(formulae(50))
            }
        }
        let dir = PathBuf::from(std::env::var("BREWSHOP_CAT_DIR").unwrap());
        load_catalog(&dir, &Dies, true, false, SystemTime::now());
    }

    #[test]
    fn interruption_before_the_swap_leaves_the_cache_valid_and_the_next_refresh_cleans_up() {
        let d = tmp("abort");
        let before = seed(&d, 5, 3, OLD);
        let st = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "catalog::tests::child_helper", "--nocapture", "--test-threads=1"])
            .env("BREWSHOP_CAT_HELPER", "1")
            .env("BREWSHOP_CAT_DIR", &d)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(!st.success(), "the helper aborted mid-refresh");
        assert_eq!(on_disk(&d), before, "old cache untouched");
        assert_eq!(tmp_files(&d).len(), 1, "the crash left a temp file behind");
        // the leftovers are never read as a cache, and the cache itself is still served
        let o = load_catalog(&d, &NoNetwork, false, false, SystemTime::now() - OLD + Duration::from_secs(3600));
        assert!(matches!(o.status, CatalogStatus::Cached { .. }), "{:?}", o.status);
        let o = load_catalog(&d, &Fake::ok(7, 7), false, false, SystemTime::now());
        assert_eq!(o.status, CatalogStatus::Fresh);
        assert!(tmp_files(&d).is_empty(), "stale temp files swept under the lock");
        assert_eq!(on_disk(&d), (formulae(7), casks(7)));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_young_valid_cache_needs_no_network_unless_forced() {
        let d = tmp("young");
        seed(&d, 4, 4, Duration::from_secs(3600));
        let o = load_catalog(&d, &NoNetwork, false, false, SystemTime::now());
        assert!(matches!(o.status, CatalogStatus::Cached { age } if age >= Duration::from_secs(3590)), "{:?}", o.status);
        assert_eq!(o.pkgs.unwrap().len(), 8);
        assert!(!d.join("catalog.lock").exists(), "no lock, no refresh attempt");
        let src = Fake::ok(9, 9);
        assert_eq!(load_catalog(&d, &src, true, true, SystemTime::now()).status, CatalogStatus::Fresh);
        assert_eq!(src.calls(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn offline_start() {
        let off = || Fake::new(Err("offline".into()), Err("offline".into()));
        // no cache at all
        let d = tmp("off1");
        let o = load_catalog(&d, &off(), false, false, SystemTime::now());
        assert!(matches!(o.status, CatalogStatus::Unavailable { .. }) && o.pkgs.is_none());
        assert!(!d.join("formula.json").exists() && tmp_files(&d).is_empty());
        // an old cache is still better than nothing (it used to be ignored)
        seed(&d, 4, 4, Duration::from_secs(5 * 86400));
        let o = load_catalog(&d, &off(), false, false, SystemTime::now());
        assert!(matches!(o.status, CatalogStatus::Stale { age, .. } if age >= Duration::from_secs(5 * 86400 - 5)));
        assert_eq!(o.pkgs.unwrap().len(), 8);
        // a corrupt file is neither used nor deleted
        std::fs::write(d.join("cask.json"), b"[{\"token\":").unwrap();
        let o = load_catalog(&d, &off(), false, false, SystemTime::now());
        assert!(matches!(o.status, CatalogStatus::Unavailable { .. }) && o.pkgs.is_none());
        assert_eq!(std::fs::read(d.join("cask.json")).unwrap(), b"[{\"token\":");
        // and the next successful refresh repairs it
        assert_eq!(load_catalog(&d, &Fake::ok(5, 5), false, false, SystemTime::now()).status, CatalogStatus::Fresh);
        assert_eq!(on_disk(&d).1, casks(5));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn concurrent_refreshes_do_not_overwrite_each_other() {
        let d = tmp("conc");
        seed(&d, 4, 4, OLD);
        let (entered_tx, entered) = channel();
        let (release, release_rx) = channel();
        let slow = Arc::new(Fake::ok(20, 20));
        *slow.gate.lock().unwrap() = Some((entered_tx, release_rx));
        let (d1, s1) = (d.clone(), slow.clone());
        let first = std::thread::spawn(move || load_catalog(&d1, &*s1, true, false, SystemTime::now()));
        entered.recv_timeout(Duration::from_secs(5)).unwrap(); // the first refresh is inside its download

        let second_src = Fake::ok(99, 99);
        let o = load_catalog(&d, &second_src, true, false, SystemTime::now());
        assert_eq!(second_src.calls(), 0, "the second one does not download");
        assert!(matches!(o.status, CatalogStatus::Cached { .. }), "{:?}", o.status);
        assert_eq!(o.pkgs.unwrap().len(), 8, "it serves the existing cache meanwhile");

        release.send(()).unwrap();
        assert_eq!(first.join().unwrap().status, CatalogStatus::Fresh);
        assert_eq!(slow.calls(), 2);
        assert_eq!(on_disk(&d), (formulae(20), casks(20)));
        // with nothing to fall back on, the loser says why
        let e = tmp("conc2");
        let _held = crate::lock::acquire(&e.join("catalog.lock"), Duration::ZERO, "x", &mut |_| {}).unwrap();
        let o = load_catalog(&e, &NoNetwork, true, false, SystemTime::now());
        assert!(matches!(&o.status, CatalogStatus::Unavailable { error } if error.contains("in corso")), "{:?}", o.status);
        std::fs::remove_dir_all(&d).unwrap();
        drop(_held);
        std::fs::remove_dir_all(&e).unwrap();
    }

    /// Another process publishes a fresh cache while we wait for catalog.lock: we use it and do not download.
    #[test]
    fn cache_published_while_waiting_for_the_lock_is_used_without_downloading() {
        for (tag, force) in [("wait1", false), ("wait2", true)] {
            let d = tmp(tag);
            seed(&d, 4, 4, OLD);
            let held = crate::lock::acquire(&d.join("catalog.lock"), Duration::ZERO, "x", &mut |_| {}).unwrap();
            let d2 = d.clone();
            let waiter = std::thread::spawn(move || load_catalog(&d2, &NoNetwork, force, true, SystemTime::now()));
            std::thread::sleep(Duration::from_millis(100)); // it has read the old cache and is polling the lock
            let (f, c) = seed(&d, 7, 7, Duration::from_secs(10)); // older than the waiter's `now`, still far fresher than the old cache
            drop(held);
            let o = waiter.join().expect("no download attempted");
            assert_eq!(o.status, CatalogStatus::Fresh);
            assert_eq!(o.pkgs.unwrap().len(), 14, "the GUI gets the data the other process published");
            assert_eq!(on_disk(&d), (f, c));
            std::fs::remove_dir_all(&d).unwrap();
        }
    }

    /// One-shot HTTP server on loopback.
    fn serve(response: Vec<u8>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut buf = [0u8; 2048];
            let _ = c.read(&mut buf);
            let _ = c.write_all(&response);
        }); // dropping the socket closes the connection
        url
    }

    #[test]
    fn ureq_source_rejects_incomplete_and_failed_responses() {
        let src = UreqSource::new();
        let ok = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]".to_vec());
        assert_eq!(src.fetch(&ok).unwrap(), b"[]");
        let cut = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n[{\"name\"".to_vec());
        assert!(src.fetch(&cut).is_err(), "connection closed before Content-Length bytes");
        let err = serve(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec());
        assert!(src.fetch(&err).unwrap_err().contains("500"));
        let refused = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", refused.local_addr().unwrap());
        drop(refused);
        assert!(src.fetch(&url).is_err(), "connection refused");
    }

    #[test]
    fn status_labels() {
        let age = Duration::from_secs(3 * 3600);
        assert_eq!(status_label(&CatalogStatus::Fresh).0, "Catalogo aggiornato");
        assert_eq!(status_label(&CatalogStatus::Cached { age }).0, "Catalogo aggiornato (3 h fa)");
        let (t, l, d) = status_label(&CatalogStatus::Stale { age: Duration::from_secs(3 * 86400), error: "x".into() });
        assert!(t.contains("non aggiornato") && t.contains("3 giorni fa") && l == Level::Warn && d.unwrap().contains('x'));
        let (t, l, _) = status_label(&CatalogStatus::Unavailable { error: "y".into() });
        assert!(t.contains("non disponibile") && l == Level::Error);
        assert_eq!(age_text(Duration::from_secs(10)), "meno di 1 min fa");
        assert_eq!(age_text(Duration::from_secs(600)), "10 min fa");
    }
}
