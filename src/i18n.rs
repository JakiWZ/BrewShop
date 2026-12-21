//! Italian and English, side by side at the point of use: `t("Installa", "Install")`, or `tf!` when the sentence
//! has values in it. No key table and no dependency: a missing translation cannot compile.
#[cfg(not(test))]
static EN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// tests: per thread (each test runs on its own), so one test switching language cannot change what another asserts
#[cfg(test)]
thread_local! { static EN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) } }

/// Whether the interface is in English (otherwise Italian).
pub fn en() -> bool {
    #[cfg(not(test))]
    return EN.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    EN.with(|e| e.get())
}

pub fn set_en(on: bool) {
    #[cfg(not(test))]
    EN.store(on, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    EN.with(|e| e.set(on));
}

pub fn t(it: &'static str, en_text: &'static str) -> &'static str {
    if en() { en_text } else { it }
}

/// `format!` in the current language: `tf!("Ancora {n} in attesa", "{n} still pending")`.
#[macro_export]
macro_rules! tf {
    ($it:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::en() { format!($en $(, $arg)*) } else { format!($it $(, $arg)*) }
    };
}

/// English or not: the saved choice (`it`/`en`) wins; without one, Italian only on a Mac whose first language is
/// Italian, English for everybody else.
pub fn is_en(saved: Option<&str>, system: Option<&str>) -> bool {
    match saved.map(str::trim) {
        Some("en") => true,
        Some("it") => false,
        _ => !system.is_some_and(|s| s.to_lowercase().starts_with("it")),
    }
}

/// Reads the choice once at startup (GUI and `--notify` alike).
pub fn init() {
    let saved = std::fs::read_to_string(crate::app::flag_path("lang")).ok();
    // `defaults read -g AppleLanguages` prints `(\n    "it-IT",\n    "en-IT"\n)`: the first quoted item is the main language
    let out = std::process::Command::new("/usr/bin/defaults").args(["read", "-g", "AppleLanguages"]).output().ok();
    let system = out.and_then(|o| String::from_utf8_lossy(&o.stdout).split('"').nth(1).map(str::to_string));
    set_en(is_en(saved.as_deref(), system.as_deref()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saved_choice_wins_then_the_system_language() {
        assert!(is_en(Some("en\n"), Some("it-IT")) && !is_en(Some("it"), Some("en-US")));
        assert!(!is_en(None, Some("it-IT")) && is_en(None, Some("en-GB")) && is_en(None, Some("fr-FR")) && is_en(Some("junk"), None));
        let n = 2;
        assert_eq!((t("ciao", "hello"), tf!("{} di {n}", "{} of {n}", 1)), ("ciao", "1 di 2".to_string()));
        set_en(true);
        assert_eq!((t("ciao", "hello"), tf!("{} di {n}", "{} of {n}", 1)), ("hello", "1 of 2".to_string()));
    }
}
