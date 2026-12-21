//! Persistent, size-bounded log for `--notify`: under launchd stdout/stderr go to /dev/null, so a failing agent leaves no trace.
//! Only outcomes are logged (never brew output, environment or package names). Logging errors are ignored on purpose.
use crate::i18n::t;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// When the file grows past this it becomes `<name>.1` (replacing the previous one): at most ~2x this on disk.
const MAX_BYTES: u64 = 128 * 1024;

/// `~/Library/Logs/BrewShop/notify.log`; `None` without HOME (never a relative path).
pub fn log_path() -> Option<PathBuf> {
    #[cfg(test)]
    let home = crate::brew::test_home();
    #[cfg(not(test))]
    let home = PathBuf::from(std::env::var_os("HOME").filter(|h| !h.is_empty())?);
    Some(home.join("Library/Logs/BrewShop/notify.log"))
}

/// UTC `YYYY-MM-DDTHH:MM:SSZ` (days-to-civil, so no date crate is needed).
pub fn timestamp(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Local time `YYYY-MM-DDTHH:MM:SS` for what the user reads in the app. The UTC offset is asked once to `date`
/// (no date crate): a daylight-saving change during a session shifts the clock by an hour until the next launch.
pub fn local_timestamp(t: SystemTime) -> String {
    static OFFSET: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    let secs = *OFFSET.get_or_init(|| {
        let out = std::process::Command::new("/bin/date").arg("+%z").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        out.ok().and_then(|z| parse_offset(&z)).unwrap_or(0)
    });
    let shifted = if secs >= 0 { t + std::time::Duration::from_secs(secs as u64) } else { t - std::time::Duration::from_secs(secs.unsigned_abs()) };
    timestamp(shifted).trim_end_matches('Z').to_string()
}

/// `+0130` -> 5400, `-0500` -> -18000.
fn parse_offset(z: &str) -> Option<i64> {
    let (sign, digits) = (if z.starts_with('-') { -1 } else { 1 }, z.get(1..5)?);
    Some(sign * (digits[..2].parse::<i64>().ok()? * 3600 + digits[2..].parse::<i64>().ok()? * 60))
}

/// Appends one line (private directory 0700, file 0600), rotating first if the file is too big.
pub fn log(path: Option<&Path>, msg: &str) {
    let Some(path) = path else { return };
    let _ = write_line(path, msg, SystemTime::now());
}

fn write_line(path: &Path, msg: &str, now: SystemTime) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    if fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        fs::rename(path, old)?;
    }
    let mut f = OpenOptions::new().create(true).append(true).mode(0o600).open(path)?;
    let line = msg.replace(['\n', '\r'], " ");
    writeln!(f, "{} {line}", timestamp(now))
}

/// An error line, however it is spelled: brew's "Error:", BrewShop's own "ERRORE:"/"ERROR:", "error: …".
pub fn is_error(msg: &str) -> bool {
    msg.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("error"))
}

/// One CSV field: always quoted, quotes doubled (messages hold commas, quotes and brew output).
/// A leading `'` keeps spreadsheets from reading brew's "==> …" (or anything like `=`, `+`, `-`, `@`) as a formula (OWASP).
fn csv(s: &str) -> String {
    let quote = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { "'" } else { "" };
    format!("\"{quote}{}\"", s.replace('"', "\"\""))
}

/// Writes the session log next to `notify.log` as `brewshop-<timestamp>.csv` (dir 0700, file 0600); returns the path.
/// Columns: ora, livello, messaggio. UTF-8 with BOM so Excel reads the accents.
pub fn export(lines: &[String]) -> std::io::Result<PathBuf> {
    let dir = log_path().and_then(|p| p.parent().map(Path::to_path_buf)).ok_or_else(|| std::io::Error::other(t("HOME non impostata", "HOME is not set")))?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    export_to(&dir, lines, SystemTime::now())
}

fn export_to(dir: &Path, lines: &[String], now: SystemTime) -> std::io::Result<PathBuf> {
    let stem = format!("brewshop-{}", timestamp(now).replace(':', ""));
    // create_new: an earlier export (a double click lands in the same second) is never overwritten
    let mut n = 1;
    let (path, mut f) = loop {
        let path = dir.join(if n == 1 { format!("{stem}.csv") } else { format!("{stem}-{n}.csv") });
        match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(f) => break (path, f),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(e) => return Err(e),
        }
    };
    write!(f, "\u{feff}{}\r\n", t("ora,livello,messaggio", "time,level,message"))?;
    for l in lines {
        // history lines are "<timestamp> <message>"
        let (ts, msg) = l.split_once(' ').unwrap_or(("", l));
        let level = if is_error(msg) {
            t("errore", "error")
        } else if msg.starts_with("Suggerimento") || msg.starts_with("Hint") {
            t("avviso", "warning")
        } else {
            "info"
        };
        write!(f, "{},{level},{}\r\n", csv(ts), csv(msg))?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_offsets_parse_and_local_time_has_no_zone_suffix() {
        assert_eq!((parse_offset("+0130"), parse_offset("-0500"), parse_offset("+0000")), (Some(5400), Some(-18000), Some(0)));
        assert_eq!((parse_offset(""), parse_offset("CET")), (None, None));
        let t = local_timestamp(SystemTime::now());
        assert!(t.len() == 19 && !t.ends_with('Z'), "{t}");
    }
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("brewshop-agentlog-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn timestamps_are_utc_iso() {
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(timestamp(UNIX_EPOCH + Duration::from_secs(1_709_164_800 + 86399)), "2024-02-29T23:59:59Z"); // leap day
        assert_eq!(timestamp(UNIX_EPOCH + Duration::from_secs(1_793_000_000)), "2026-10-26T07:33:20Z");
    }

    #[test]
    fn creates_private_dir_and_file_and_appends() {
        let d = tmp("create");
        let p = d.join("Logs/BrewShop/notify.log");
        log(Some(&p), "uno");
        log(Some(&p), "due\nrighe");
        let text = fs::read_to_string(&p).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("Z uno") && lines[1].ends_with("Z due righe"), "{text}");
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(p.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn export_writes_a_private_file_with_every_line() {
        let d = tmp("export");
        fs::create_dir_all(&d).unwrap();
        let lines = ["2026-01-01T00:00:00Z uno, \"due\"".to_string(), "2026-01-01T00:00:01Z ERRORE: x".to_string()];
        let p = export_to(&d, &lines, UNIX_EPOCH).unwrap();
        assert_eq!(p.file_name().unwrap(), "brewshop-1970-01-01T000000Z.csv");
        assert_eq!(
            fs::read_to_string(&p).unwrap(),
            "\u{feff}ora,livello,messaggio\r\n\"2026-01-01T00:00:00Z\",info,\"uno, \"\"due\"\"\"\r\n\"2026-01-01T00:00:01Z\",errore,\"ERRORE: x\"\r\n"
        );
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        fs::remove_dir_all(&d).unwrap();
    }

    /// A double click on "Esporta…" (two exports in the same second) must not overwrite the first file.
    #[test]
    fn two_exports_in_the_same_second_keep_both_files() {
        let d = tmp("twice");
        fs::create_dir_all(&d).unwrap();
        let a = export_to(&d, &["t uno".to_string()], UNIX_EPOCH).unwrap();
        let b = export_to(&d, &["t due".to_string()], UNIX_EPOCH).unwrap();
        let (ta, tb) = (fs::read_to_string(&a).unwrap(), fs::read_to_string(&b).unwrap());
        fs::remove_dir_all(&d).unwrap();
        assert!(a != b && ta.contains("uno") && tb.contains("due"), "overwritten: {a:?} {b:?}");
        assert_eq!(b.file_name().unwrap(), "brewshop-1970-01-01T000000Z-2.csv");
    }

    /// brew's "Error: …" and BrewShop's own "ERRORE: …" are both errors in the export.
    #[test]
    fn export_marks_every_spelling_of_error() {
        let d = tmp("level");
        fs::create_dir_all(&d).unwrap();
        let lines = ["t Error: No such keg", "t ERRORE: brew x", "t ERROR: brew x", "t Errore: y", "t Done"].map(String::from);
        let text = fs::read_to_string(export_to(&d, &lines, UNIX_EPOCH).unwrap()).unwrap();
        fs::remove_dir_all(&d).unwrap();
        let levels: Vec<_> = text.lines().skip(1).map(|l| l.split(',').nth(1).unwrap()).collect();
        assert_eq!(levels, ["errore", "errore", "errore", "errore", "info"], "level");
    }

    /// brew's "==> Downloading" lines must not open as formulas in Excel/Numbers (OWASP CSV injection).
    #[test]
    fn export_neutralizes_cells_that_look_like_formulas() {
        let d = tmp("formula");
        fs::create_dir_all(&d).unwrap();
        let lines = ["t ==> Downloading x", "t -foo", "t +1", "t @SUM(A1)", "t \tx", "t normal = text"].map(String::from);
        let text = fs::read_to_string(export_to(&d, &lines, UNIX_EPOCH).unwrap()).unwrap();
        fs::remove_dir_all(&d).unwrap();
        let cells: Vec<_> = text.lines().skip(1).map(|l| l.split_once(",info,").unwrap().1).collect();
        assert_eq!(cells, ["\"'==> Downloading x\"", "\"'-foo\"", "\"'+1\"", "\"'@SUM(A1)\"", "\"'\tx\"", "\"normal = text\""], "formula");
    }

    #[test]
    fn size_stays_bounded_and_the_previous_generation_is_kept() {
        let d = tmp("rotate");
        let p = d.join("notify.log");
        let line = "x".repeat(100);
        for i in 0..10_000 {
            log(Some(&p), &format!("{i} {line}"));
        }
        let size = |f: &Path| fs::metadata(f).map_or(0, |m| m.len());
        let old = d.join("notify.log.1");
        assert!(size(&p) <= MAX_BYTES + 200 && size(&old) <= MAX_BYTES + 200, "{} {}", size(&p), size(&old));
        assert!(size(&old) > 0, "rotation happened");
        assert!(fs::read_to_string(&p).unwrap().lines().last().unwrap().contains("9999 "), "newest line is in the live file");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2, "only notify.log and notify.log.1");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn unwritable_or_missing_path_is_silent() {
        log(None, "niente HOME");
        log(Some(Path::new("/proc/nope/notify.log")), "non scrivibile");
        let d = tmp("ro");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("blocker"), "").unwrap(); // a file where the directory should be
        log(Some(&d.join("blocker/notify.log")), "x");
        fs::remove_dir_all(&d).unwrap();
    }
}
