//! Cross-process lock for Homebrew mutations (GUI, its workers and `--notify`).
//!
//! `flock(2)` through `std::fs::File`: the kernel drops the lock when the process dies, crash or SIGKILL included, so
//! there is nothing stale to detect and the file is never deleted. The file's content (pid + operation) is only a hint
//! for the "waiting" message, never the lock itself. Reads take no lock. Not nested: flock is per file description,
//! so locking twice from one thread would wait for itself (it just times out).
//! ponytail: polling every 250 ms, no FIFO fairness, no cancel while waiting; an OperationQueue can replace it in V1.

use crate::brew::BrewRunner;
use crate::i18n::t;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(250);

/// Operations that only read state. Anything else (including unknown verbs) is a mutation and takes the lock.
pub fn is_read_only<S: AsRef<str>>(args: &[S]) -> bool {
    matches!(
        (args.first().map(AsRef::as_ref), args.get(1).map(AsRef::as_ref)),
        (Some("list" | "leaves" | "outdated" | "uses" | "doctor" | "info"), _)
            | (Some("tap"), None)
            | (Some("services"), Some("list"))
            | (Some("bundle"), Some("dump" | "check" | "list"))
    )
}

pub fn lock_path() -> PathBuf {
    crate::brew::home().join("Library/Application Support/BrewShop/brew.lock")
}

#[derive(Debug)]
pub enum LockError {
    Timeout,
    Cancelled,
    Io(std::io::Error),
}

pub struct BrewGuard {
    file: File,
    pub waited: bool,
}

impl BrewGuard {
    /// The locked file, to hand to the child. No explicit unlock on drop: `LOCK_UN` would release the lock for every
    /// process sharing this open file description, children included. Closing our fd is enough; the lock then ends
    /// when the last holder (us, `brew`, anything it spawned that kept fd 0) is gone.
    pub fn file(&self) -> &File {
        &self.file
    }
}

/// "upgrade, pid 123" from the hint left by the current holder, if it is readable.
fn holder(path: &Path) -> Option<String> {
    let s = std::fs::read_to_string(path).ok()?;
    let (pid, op) = s.trim().split_once(' ')?;
    (pid.parse::<u32>().is_ok() && !op.is_empty() && op.len() < 40).then(|| format!("{op}, pid {pid}"))
}

/// Take the exclusive lock, waiting up to `timeout`. `on_wait` is called once, with the message to show, if it has to wait.
pub fn acquire(path: &Path, timeout: Duration, op: &str, on_wait: &mut dyn FnMut(String)) -> Result<BrewGuard, LockError> {
    acquire_until(path, timeout, op, on_wait, &|| false)
}

/// `acquire` that also gives up (`Cancelled`) as soon as `stop` says so while it waits.
pub fn acquire_until(path: &Path, timeout: Duration, op: &str, on_wait: &mut dyn FnMut(String), stop: &dyn Fn() -> bool) -> Result<BrewGuard, LockError> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(LockError::Io)?;
    }
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path).map_err(LockError::Io)?;
    let (start, mut waited) = (Instant::now(), false);
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(TryLockError::Error(e)) => return Err(LockError::Io(e)),
            Err(TryLockError::WouldBlock) => {
                let left = timeout.saturating_sub(start.elapsed());
                if left.is_zero() {
                    return Err(LockError::Timeout);
                }
                if stop() {
                    return Err(LockError::Cancelled);
                }
                if !waited {
                    waited = true;
                    on_wait(match holder(path) {
                        Some(h) => {
                            crate::tf!("In attesa: un'altra operazione Homebrew è in corso ({h})…", "Waiting: another Homebrew operation is in progress ({h})…")
                        }
                        None => t("In attesa: un'altra operazione Homebrew è in corso…", "Waiting: another Homebrew operation is in progress…").into(),
                    });
                }
                std::thread::sleep(POLL.min(left));
            }
        }
    }
    // hint for whoever waits next; failure to write it is harmless
    let _ = file.set_len(0);
    let _ = (&file).write_all(format!("{} {op}\n", std::process::id()).as_bytes());
    let _ = (&file).seek(SeekFrom::End(0)); // the child's stdin shares this offset: reads from it give EOF
    Ok(BrewGuard { file, waited })
}

/// Serializes mutations across processes; reads go straight to the inner runner.
pub struct LockingRunner<R> {
    inner: R,
    path: PathBuf,
    timeout: Duration,
    stop: std::sync::atomic::AtomicBool, // cancel requested: ends a wait for the lock
}

impl<R> LockingRunner<R> {
    pub fn new(inner: R, path: PathBuf, timeout: Duration) -> Self {
        Self { inner, path, timeout, stop: Default::default() }
    }
}

impl<R: BrewRunner> BrewRunner for LockingRunner<R> {
    fn run(&self, args: &[String], line: &mut dyn FnMut(String)) -> bool {
        if is_read_only(args) {
            return self.inner.run(args, line);
        }
        let op = args.first().map_or("?", String::as_str);
        // fail closed: without the lock we do not touch Homebrew
        let stop = || self.stop.load(std::sync::atomic::Ordering::SeqCst);
        let _guard = match acquire_until(&self.path, self.timeout, op, &mut |m| line(m), &stop) {
            Ok(g) => g,
            Err(LockError::Cancelled) => return false, // `take_cancelled` tells the caller why
            Err(LockError::Timeout) => {
                line(crate::tf!(
                    "Timeout: un'altra operazione Homebrew è ancora in corso dopo {} s, riprova più tardi. Se persiste, vedi chi tiene il lock con: lsof \"{}\"",
                    "Timeout: another Homebrew operation is still in progress after {} s, try again later. If it persists, see who holds the lock with: lsof \"{}\"",
                    self.timeout.as_secs(),
                    self.path.display()
                ));
                return false;
            }
            Err(LockError::Io(e)) => {
                line(crate::tf!("Impossibile ottenere il lock ({}): {e}", "Could not get the lock ({}): {e}", self.path.display()));
                return false;
            }
        };
        if _guard.waited {
            line(t("Lock acquisito, avvio.", "Lock acquired, starting.").into());
        }
        self.inner.run_holding(args, line, _guard.file())
    }

    fn output(&self, args: &[&str]) -> Option<Vec<u8>> {
        if is_read_only(args) {
            return self.inner.output(args);
        }
        let _guard = acquire(&self.path, self.timeout, args.first().copied().unwrap_or("?"), &mut |_| {}).ok()?;
        self.inner.output_holding(args, _guard.file())
    }

    fn cancel(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        self.inner.cancel();
    }

    fn take_cancelled(&self) -> bool {
        // both: `|` not `||`, each flag must be cleared
        self.stop.swap(false, std::sync::atomic::Ordering::SeqCst) | self.inner.take_cancelled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brew::{AutoUpdate, RealRunner, auto_update_policy};
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("brewshop-lock-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn take(path: &Path, ms: u64) -> Result<BrewGuard, LockError> {
        acquire(path, Duration::from_millis(ms), "upgrade", &mut |_| {})
    }

    /// Re-run this test binary as a separate process. Without BREWSHOP_LOCK_HELPER this test does nothing.
    #[test]
    fn child_helper() {
        let Ok(mode) = std::env::var("BREWSHOP_LOCK_HELPER") else { return };
        let path = PathBuf::from(std::env::var("BREWSHOP_LOCK_PATH").unwrap());
        if mode == "runner" {
            // a simulated BrewShop: runs a mutation through the real stack against a fake brew script
            let script = std::env::var("BREWSHOP_LOCK_SCRIPT").unwrap();
            let r = LockingRunner::new(RealRunner::for_test(&script), path, Duration::from_secs(10));
            r.run(&["upgrade".to_string()], &mut |l| {
                if l == "started" {
                    println!("STARTED");
                    std::io::stdout().flush().unwrap();
                }
            });
            return;
        }
        let ms: u64 = std::env::var("BREWSHOP_LOCK_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        match (mode.as_str(), take(&path, ms)) {
            ("hold", Ok(_g)) => {
                println!("ACQUIRED");
                std::io::stdout().flush().unwrap();
                std::thread::sleep(Duration::from_secs(60)); // the parent kills us long before
            }
            (_, Ok(_)) => println!("RESULT:OK"),
            (_, Err(LockError::Timeout)) => println!("RESULT:TIMEOUT"),
            (_, Err(e)) => println!("RESULT:ERR {e:?}"),
        }
    }

    fn child(mode: &str, path: &Path, ms: u64) -> std::process::Child {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lock::tests::child_helper", "--nocapture", "--test-threads=1"])
            .env("BREWSHOP_LOCK_HELPER", mode)
            .env("BREWSHOP_LOCK_PATH", path)
            .env("BREWSHOP_LOCK_MS", ms.to_string())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn child_says(c: &mut std::process::Child, marker: &str) -> bool {
        let mut lines = BufReader::new(c.stdout.take().unwrap()).lines();
        let found = lines.by_ref().map_while(Result::ok).any(|l| l.ends_with(marker)); // the harness prints "test … ... " before our line
        // keep the pipe open: closed, the child's harness prints "Broken pipe" when it reports its result
        std::thread::spawn(move || lines.for_each(drop));
        found
    }

    #[test]
    fn read_only_classification() {
        for ro in [
            &["list", "--formula", "--versions"][..],
            &["leaves"],
            &["outdated", "--json=v2"],
            &["services", "list", "--json"],
            &["uses", "--installed", "x"],
            &["info", "--installed", "--json=v2"],
            &["tap"],
            &["doctor"],
            &["bundle", "dump"],
            &["bundle", "check"],
        ] {
            assert!(is_read_only(ro), "{ro:?}");
        }
        for rw in [
            &["install", "x"][..],
            &["tap", "user/repo"],
            &["untap", "user/repo"],
            &["upgrade"],
            &["reinstall", "x"],
            &["uninstall", "--zap", "x"],
            &["pin", "x"],
            &["unpin", "x"],
            &["services", "start", "x"],
            &["services", "restart", "x"],
            &["cleanup"],
            &["update"],
            &["update", "-q"],
            &["bundle"],
            &["bundle", "install"],
            &["new-thing"],
            &[],
        ] {
            assert!(!is_read_only(rw), "{rw:?}");
        }
        // anything that lets brew refresh its index to act must take the lock
        for args in [&["install", "x"][..], &["upgrade"], &["update"], &["bundle"]] {
            assert_eq!(auto_update_policy(args), AutoUpdate::Default);
            assert!(!is_read_only(args));
        }
    }

    #[test]
    fn mutual_exclusion_between_processes() {
        let d = tmp("excl");
        let path = d.join("brew.lock");
        let guard = take(&path, 0).unwrap();
        assert!(child_says(&mut child("try", &path, 0), "RESULT:TIMEOUT"));
        drop(guard);
        assert!(child_says(&mut child("try", &path, 3000), "RESULT:OK"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn lock_is_released_when_the_holder_is_killed() {
        let d = tmp("crash");
        let path = d.join("brew.lock");
        let mut c = child("hold", &path, 5000);
        let mut out = BufReader::new(c.stdout.take().unwrap());
        let mut l = String::new();
        loop {
            l.clear();
            assert!(out.read_line(&mut l).unwrap() > 0, "child exited early");
            if l.trim().ends_with("ACQUIRED") {
                break;
            }
        }
        assert!(matches!(take(&path, 0), Err(LockError::Timeout)), "held by the child");
        assert!(holder(&path).is_some_and(|h| h.starts_with("upgrade, pid ")));
        c.kill().unwrap(); // SIGKILL: no destructor runs
        c.wait().unwrap();
        let g = take(&path, 3000);
        assert!(g.is_ok(), "{g:?}", g = g.as_ref().err());
        assert!(path.exists(), "the lock file is never deleted");
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Counts concurrent mutations inside the inner runner.
    #[derive(Default)]
    struct Probe {
        active: AtomicUsize,
        max: AtomicUsize,
        calls: AtomicUsize,
    }
    impl BrewRunner for Probe {
        fn run(&self, _: &[String], _: &mut dyn FnMut(String)) -> bool {
            let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.max.fetch_max(now, Ordering::SeqCst);
            self.calls.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(5));
            self.active.fetch_sub(1, Ordering::SeqCst);
            true
        }
        fn output(&self, _: &[&str]) -> Option<Vec<u8>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Some(vec![])
        }
    }

    #[test]
    fn contending_mutations_never_overlap_and_all_finish() {
        let d = tmp("dead");
        let probe = Arc::new(Probe::default());
        let r = Arc::new(LockingRunner::new(probe.clone(), d.join("brew.lock"), Duration::from_secs(20)));
        let start = Instant::now();
        let hs: Vec<_> = (0..8)
            .map(|_| {
                let r = r.clone();
                std::thread::spawn(move || (0..3).all(|_| r.run(&["upgrade".to_string()], &mut |_| {})))
            })
            .collect();
        assert!(hs.into_iter().all(|h| h.join().unwrap()));
        assert_eq!((probe.max.load(Ordering::SeqCst), probe.calls.load(Ordering::SeqCst)), (1, 24));
        assert!(start.elapsed() < Duration::from_secs(15), "no deadlock, bounded time");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn reads_do_not_wait_for_a_held_lock() {
        let d = tmp("reads");
        let path = d.join("brew.lock");
        let _held = take(&path, 0).unwrap();
        let probe = Arc::new(Probe::default());
        let r = LockingRunner::new(probe.clone(), path, Duration::from_secs(30));
        let t = Instant::now();
        assert!(r.run(&["list".to_string()], &mut |_| {}) && r.run(&["doctor".to_string()], &mut |_| {}));
        assert!(r.output(&["outdated", "--json=v2"]).is_some() && r.output(&["services", "list", "--json"]).is_some());
        assert!(t.elapsed() < Duration::from_secs(2));
        assert_eq!(probe.calls.load(Ordering::SeqCst), 4);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn timeout_fails_closed_with_a_clear_message() {
        let d = tmp("timeout");
        let path = d.join("brew.lock");
        let _held = take(&path, 0).unwrap();
        // the same thread asking twice only times out, it does not hang (flock is per file description)
        assert!(matches!(take(&path, 100), Err(LockError::Timeout)));
        let probe = Arc::new(Probe::default());
        let r = LockingRunner::new(probe.clone(), path, Duration::from_millis(600));
        let (mut log, t) = (vec![], Instant::now());
        assert!(!r.run(&["upgrade".to_string()], &mut |l| log.push(l)));
        assert!(t.elapsed() >= Duration::from_millis(600) && t.elapsed() < Duration::from_secs(5));
        assert_eq!(probe.calls.load(Ordering::SeqCst), 0, "brew must not start without the lock");
        assert!(log.iter().filter(|l| l.starts_with("In attesa")).count() == 1, "{log:?}");
        assert!(log.last().unwrap().starts_with("Timeout"), "{log:?}");
        assert!(r.output(&["update", "-q"]).is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn waiting_message_names_the_holder_and_survives_a_garbled_hint() {
        let d = tmp("hint");
        let path = d.join("brew.lock");
        let g = take(&path, 0).unwrap();
        let mut msgs = vec![];
        assert!(matches!(acquire(&path, Duration::from_millis(400), "x", &mut |m| msgs.push(m)), Err(LockError::Timeout)));
        assert!(msgs[0].contains("upgrade") && msgs[0].contains(&std::process::id().to_string()), "{msgs:?}");
        std::fs::write(&path, "\u{0}garbage without pid").unwrap(); // does not affect the lock itself
        let mut msgs = vec![];
        assert!(matches!(acquire(&path, Duration::from_millis(400), "x", &mut |m| msgs.push(m)), Err(LockError::Timeout)));
        assert_eq!(msgs, ["In attesa: un'altra operazione Homebrew è in corso…"]);
        drop(g);
        assert!(take(&path, 1000).is_ok());
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn script(d: &Path, name: &str, body: &str) -> PathBuf {
        let p = d.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        p
    }

    fn alive(pid: &str) -> bool {
        Command::new("kill").args(["-0", pid]).stderr(Stdio::null()).status().unwrap().success()
    }

    fn wait_until(what: &str, limit: Duration, mut f: impl FnMut() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < limit, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The parent dies (SIGKILL) while `brew` keeps running: the lock must stay held until `brew` really ends.
    #[test]
    fn lock_outlives_a_killed_parent_until_the_child_exits() {
        let d = tmp("orphan");
        let (path, pidfile, stop) = (d.join("brew.lock"), d.join("pid"), d.join("stop"));
        // bounded loop (30 s) so a failing test never leaks a process; silent after the first line, so the orphan is not killed by SIGPIPE once its reader is gone
        let brew =
            script(&d, "fakebrew", "echo started\necho $$ > \"$PIDFILE\"\nn=0; while [ ! -e \"$STOPFILE\" ] && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done");
        let mut parent = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lock::tests::child_helper", "--nocapture", "--test-threads=1"])
            .env("BREWSHOP_LOCK_HELPER", "runner")
            .env("BREWSHOP_LOCK_PATH", &path)
            .env("BREWSHOP_LOCK_SCRIPT", &brew)
            .env("PIDFILE", &pidfile)
            .env("STOPFILE", &stop)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        assert!(child_says(&mut parent, "STARTED"));
        wait_until("brew pid", Duration::from_secs(5), || std::fs::read_to_string(&pidfile).is_ok_and(|s| s.ends_with('\n')));
        let pid = std::fs::read_to_string(&pidfile).unwrap().trim().to_string();
        parent.kill().unwrap();
        parent.wait().unwrap();

        assert!(alive(&pid), "brew survives its parent");
        assert!(matches!(take(&path, 0), Err(LockError::Timeout)), "lock still held by the orphan");
        assert!(child_says(&mut child("try", &path, 0), "RESULT:TIMEOUT"), "another process cannot get it either");

        // a cooperating BrewShop waits, and does not start brew while the orphan runs
        let probe = Arc::new(Probe::default());
        let r = Arc::new(LockingRunner::new(probe.clone(), path.clone(), Duration::from_secs(10)));
        let r2 = r.clone();
        let waiter = std::thread::spawn(move || r2.run(&["upgrade".to_string()], &mut |_| {}));
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(probe.calls.load(Ordering::SeqCst), 0);
        assert!(alive(&pid));

        std::fs::write(&stop, "").unwrap();
        let t = Instant::now();
        assert!(waiter.join().unwrap());
        assert!(t.elapsed() < Duration::from_secs(5), "released soon after the child exited");
        assert_eq!(probe.calls.load(Ordering::SeqCst), 1);
        wait_until("brew to exit", Duration::from_secs(5), || !alive(&pid));
        assert!(take(&path, 1000).is_ok());
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn runner(d: &Path, body: &str) -> LockingRunner<RealRunner> {
        LockingRunner::new(RealRunner::for_test(script(d, "fakebrew", body).to_str().unwrap()), d.join("brew.lock"), Duration::from_secs(5))
    }

    fn run_lines(r: &LockingRunner<RealRunner>) -> (bool, Vec<String>) {
        let mut lines = vec![];
        let ok = r.run(&["upgrade".to_string()], &mut |l| lines.push(l));
        (ok, lines)
    }

    #[test]
    fn a_descendant_that_keeps_stdin_extends_the_lock_past_brew() {
        let d = tmp("grand");
        let (path, gstop) = (d.join("brew.lock"), d.join("gstop"));
        // brew exits at once; its background job keeps stdin (`<&0`) but not the output pipe
        let r = runner(
            &d,
            &format!("( n=0; while [ ! -e '{}' ] && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done ) <&0 >/dev/null 2>&1 &\necho launched", gstop.display()),
        );
        let (ok, lines) = run_lines(&r);
        assert!(ok && lines == ["launched"], "{lines:?}");
        assert!(matches!(take(&path, 0), Err(LockError::Timeout)), "brew is gone but a descendant still holds the lock");
        std::fs::write(&gstop, "").unwrap();
        wait_until("lock release", Duration::from_secs(5), || take(&path, 0).is_ok());
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Documents the limit: a descendant that redirects stdin does not extend the lock.
    #[test]
    fn a_descendant_with_stdin_on_dev_null_does_not_hold_the_lock() {
        let d = tmp("detached");
        let gstop = d.join("gstop");
        let r = runner(
            &d,
            &format!(
                "( n=0; while [ ! -e '{}' ] && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done ) </dev/null >/dev/null 2>&1 &\necho launched",
                gstop.display()
            ),
        );
        assert!(run_lines(&r).0);
        // a concurrent fork elsewhere in the test binary may briefly hold a CLOEXEC copy of the fd
        wait_until("lock release", Duration::from_secs(5), || take(&d.join("brew.lock"), 0).is_ok());
        std::fs::write(&gstop, "").unwrap();
        std::thread::sleep(Duration::from_millis(400)); // let the background loop see the stop file before the dir goes
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn locked_children_see_eof_on_stdin_and_the_lock_is_free_after_a_normal_run() {
        let d = tmp("eof");
        let r = runner(&d, "if read x; then echo stdin=data; else echo stdin=eof; fi");
        let (ok, lines) = run_lines(&r);
        assert!(ok && lines == ["stdin=eof"], "{lines:?}");
        // no descendants: released as soon as run() returns (a fork in a parallel test may hold a CLOEXEC copy for a moment)
        wait_until("lock release", Duration::from_secs(3), || take(&d.join("brew.lock"), 0).is_ok());
        // same through output(), as used by `--notify`'s `update -q`
        let out = r.output(&["update", "-q"]).unwrap();
        assert_eq!(out, b"stdin=eof\n");
        wait_until("lock release", Duration::from_secs(3), || take(&d.join("brew.lock"), 0).is_ok());
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Lock outside, auto-update policy inside: same env values as without the lock, for every operation.
    #[test]
    fn locking_does_not_change_the_auto_update_policy() {
        let d = tmp("policy");
        let script = d.join("fakebrew");
        std::fs::write(&script, "#!/bin/sh\necho \"nau=${HOMEBREW_NO_AUTO_UPDATE:-unset}\"\n").unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let r = LockingRunner::new(RealRunner::for_test(script.to_str().unwrap()), d.join("brew.lock"), Duration::from_secs(5));
        let inherited = format!("nau={}\n", std::env::var("HOMEBREW_NO_AUTO_UPDATE").unwrap_or("unset".into()));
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
            // a CLOEXEC copy of the previous lock fd in a concurrently forking test can cause a short wait notice: ignore it
            lines.retain(|l| !l.starts_with("In attesa") && !l.starts_with("Lock acquisito"));
            assert_eq!(format!("{}\n", lines.join("\n")), want, "run {args:?}");
            assert_eq!(String::from_utf8(r.output(args).unwrap()).unwrap(), want, "output {args:?}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
