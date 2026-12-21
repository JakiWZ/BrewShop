//! The LaunchAgent that runs `brewshop --notify` in the background, managed from the settings (install.sh writes
//! the same file; a test keeps the two identical). Works wherever the app was installed from, DMG included.
use std::path::{Path, PathBuf};
use std::process::Command;

pub const LABEL: &str = "com.jaki.brewshop.notify";
/// Seconds between checks offered in the settings.
pub const INTERVALS: [u32; 4] = [900, 3600, DEFAULT_INTERVAL, 86400];
/// What the switch in the settings turns on, and what install.sh writes on a first install.
pub const DEFAULT_INTERVAL: u32 = 21600;

pub fn plist_path() -> PathBuf {
    crate::brew::home().join("Library/LaunchAgents").join(format!("{LABEL}.plist"))
}

pub fn plist(exe: &str, interval: u32) -> String {
    let exe = exe.replace('&', "&amp;").replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{LABEL}</string>
<key>ProgramArguments</key><array><string>{exe}</string><string>--notify</string></array>
<key>RunAtLoad</key><true/>
<key>StartInterval</key><integer>{interval}</integer>
</dict></plist>
"#
    )
}

/// The interval of the installed agent; `None`: no agent (background check off).
pub fn interval(path: &Path) -> Option<u32> {
    // plutil reads any layout and the binary format, which a plist editor or `plutil -convert` may leave behind
    let out = Command::new("/usr/bin/plutil").args(["-extract", "StartInterval", "raw", "-o", "-"]).arg(path).output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

fn write(path: &Path, exe: &str, interval: u32) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, plist(exe, interval))
}

/// The agent runs `exe` for months: it must stay where it is.
/// shortcut: any app under /Volumes is refused, an external drive too; check for a disk image if someone needs that.
fn lasting(exe: &Path) -> Result<(), String> {
    let s = exe.to_string_lossy();
    if s.starts_with("/Volumes/") || s.contains("/AppTranslocation/") {
        return Err(crate::i18n::t(
            "BrewShop è aperto da un posto temporaneo (il DMG o una copia di Gatekeeper): spostalo in Applicazioni e riaprilo",
            "BrewShop runs from a temporary place (the DMG or a Gatekeeper copy): move it to Applications and open it again",
        )
        .into());
    }
    Ok(())
}

/// Turn the background check on (with this interval) or off, and tell launchd.
pub fn set(interval: Option<u32>) -> Result<(), String> {
    let (path, domain) = (plist_path(), format!("gui/{}", crate::brew::current_uid()));
    // checked before bootout: a refusal leaves the running agent alone
    let exe = match interval {
        Some(_) => {
            let e = std::env::current_exe().map_err(|e| e.to_string())?;
            lasting(&e)?;
            Some(e)
        }
        None => None,
    };
    // unload first in both cases: bootstrap refuses a label that is already loaded
    let _ = Command::new("/bin/launchctl").arg("bootout").arg(format!("{domain}/{LABEL}")).output();
    let (Some(secs), Some(exe)) = (interval, exe) else {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    };
    load(&path, &exe.to_string_lossy(), secs, &|p| {
        let out = Command::new("/bin/launchctl").arg("bootstrap").arg(&domain).arg(p).output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
    })
}

/// Writes the plist and hands it to `bootstrap`; on failure the plist goes too, since the settings read "on" from it.
fn load(path: &Path, exe: &str, secs: u32, bootstrap: &dyn Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    let r = write(path, exe, secs).map_err(|e| e.to_string()).and_then(|()| bootstrap(path));
    if r.is_err() {
        let _ = std::fs::remove_file(path);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opened straight from the DMG, or from a quarantined copy that Gatekeeper runs from a random path
    /// (App Translocation), the app lives in a place that is gone after eject or reboot.
    #[test]
    fn the_agent_is_not_pointed_at_a_temporary_copy() {
        let exe = "BrewShop.app/Contents/MacOS/brewshop";
        assert!(lasting(Path::new(&format!("/Applications/{exe}"))).is_ok());
        assert!(lasting(Path::new(&format!("/Users/me/Applications/{exe}"))).is_ok());
        for temp in ["/Volumes/BrewShop", "/private/var/folders/x4/abc/T/AppTranslocation/1234-ABCD/d"] {
            assert!(lasting(Path::new(&format!("{temp}/{exe}"))).is_err(), "temporary place: {temp}");
        }
    }

    /// The switch reads "on" from the plist: an agent that did not start must not leave one behind.
    #[test]
    fn a_failed_start_leaves_no_plist() {
        let d = std::env::temp_dir().join(format!("brewshop-agent-load-{}", std::process::id()));
        let f = d.join("agents/agent.plist");
        assert_eq!(load(&f, "/A/brewshop", 900, &|_| Err("Bootstrap failed: 5".into())), Err("Bootstrap failed: 5".into()));
        assert!(!f.exists() && interval(&f).is_none());
        assert_eq!(load(&f, "/A/brewshop", 900, &|_| Ok(())), Ok(()));
        assert_eq!(interval(&f), Some(900));
        // a file where the folder should be: the write fails, nothing is started
        let blocked = d.join("blocker/agent.plist");
        std::fs::write(d.join("blocker"), "").unwrap();
        assert!(load(&blocked, "/A/brewshop", 900, &|_| panic!("not started after a failed write")).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_check_every_15_minutes_is_offered_and_the_default_stays_6_hours() {
        assert!(INTERVALS.contains(&900));
        assert_eq!(DEFAULT_INTERVAL, 21600);
        assert!(INTERVALS.is_sorted(), "the settings show them in this order");
    }

    /// launchctl, plutil or a plist editor may rewrite the file (indented, or binary): the switch must still read it.
    #[test]
    fn the_interval_reads_back_from_a_reformatted_plist() {
        let d = std::env::temp_dir().join(format!("brewshop-agent-fmt-{}", std::process::id()));
        let f = d.join("agent.plist");
        for format in ["xml1", "binary1"] {
            write(&f, "/A/brewshop", 900).unwrap();
            assert!(Command::new("plutil").args(["-convert", format]).arg(&f).status().unwrap().success());
            assert_eq!(interval(&f), Some(900), "reformatted as {format}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_plist_is_the_one_install_sh_writes_and_its_interval_reads_back() {
        let sh = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh")).unwrap();
        let start = sh.find("cat > \"$STAGE/agent.plist\" <<PLIST\n").unwrap();
        let body = &sh[start..][sh[start..].find('\n').unwrap() + 1..];
        let from_sh = body[..body.find("\nPLIST").unwrap()]
            .replace("$APP/Contents/MacOS/brewshop", "/A & B/brewshop")
            .replace("$LABEL", LABEL)
            .replace("$INTERVAL", "21600");
        assert_eq!(plist("/A & B/brewshop", 21600), format!("{}\n", from_sh.replace("A & B", "A &amp; B")));
        let d = std::env::temp_dir().join(format!("brewshop-agent-{}", std::process::id()));
        let f = d.join("sub/agent.plist");
        assert_eq!(interval(&f), None);
        for secs in INTERVALS {
            write(&f, "/A & B/brewshop", secs).unwrap();
            assert_eq!(interval(&f), Some(secs));
        }
        assert!(Command::new("plutil").arg("-lint").arg(&f).output().unwrap().status.success());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
