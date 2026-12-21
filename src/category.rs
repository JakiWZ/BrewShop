//! Homebrew has no categories: they are guessed from the words of a package's name and description.
use crate::i18n::t;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Category {
    Internet,
    Chat,
    Dev,
    Media,
    Music,
    Games,
    Office,
    Security,
    Utilities,
    Fonts,
    #[default]
    Other,
}

impl Category {
    /// In the order the store shows them: what a family looks for first.
    pub const ALL: [Category; 11] =
        [Self::Internet, Self::Chat, Self::Office, Self::Media, Self::Music, Self::Games, Self::Security, Self::Utilities, Self::Dev, Self::Fonts, Self::Other];

    pub fn label(self) -> &'static str {
        match self {
            Self::Internet => "Internet",
            Self::Chat => t("Comunicazione", "Communication"),
            Self::Office => t("Ufficio e studio", "Work and study"),
            Self::Media => t("Foto e video", "Photo and video"),
            Self::Music => t("Musica e audio", "Music and audio"),
            Self::Games => t("Giochi", "Games"),
            Self::Security => t("Sicurezza", "Security"),
            Self::Utilities => t("Utilità del Mac", "Mac utilities"),
            Self::Dev => t("Sviluppo", "Development"),
            Self::Fonts => "Font",
            Self::Other => t("Altro", "Other"),
        }
    }
}

/// The first rule with a matching word wins, so the order settles packages that fit two ("game editor" is a game).
/// A trailing `*` matches the start of a word; otherwise the whole word, or its plural, must match.
const RULES: [(Category, &str); 9] = [
    (Category::Games, "game gaming emulator minecraft chess puzzle"),
    (Category::Security, "password vpn encrypt* security firewall antivirus authenticat* privacy malware"),
    (Category::Chat, "chat messag* email mail meeting conferenc* irc slack telegram collaboration communication team"),
    (Category::Music, "music audio podcast sound midi synthesizer dj voice"),
    (Category::Media, "photo image video screenshot recording recorder design drawing paint 3d camera media animation"),
    (Category::Internet, "browser download* ftp torrent network* proxy dns http rss sync cloud"),
    (
        Category::Office,
        "office document pdf note markdown spreadsheet presentation calendar todo task dictionary ebook writing latex math* scien* astronom* productivity wallet cryptocurrency trading tax",
    ),
    (
        Category::Dev,
        "develop* ide code editor compiler library sdk api git database sql terminal shell cli debug* programming framework container kubernetes docker json yaml server linter build* coding agent openjdk jdk eclipse python rust java javascript ruby bash zsh tui terraform postgresql ssh aws interpreter parser",
    ),
    (
        Category::Utilities,
        "utility utilities menu window keyboard mouse trackpad disk backup archiv* compress* clipboard launcher monitor* battery clean* uninstall* desktop system mac macos driver printer file screen screensaver display device controller remote installer",
    ),
];

/// Command-line packages with one of these words are for developers, whatever else they mention.
const FOR_DEVELOPERS: &str = "library libraries framework sdk compiler bindings toolkit programming container docker kubernetes registries";

pub fn of(cask: bool, name: &str, desc: &str) -> Category {
    if cask && name.starts_with("font-") {
        return Category::Fonts;
    }
    let text = format!("{name} {desc}").to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let hit = |key: &str| match key.strip_suffix('*') {
        Some(stem) => words.iter().any(|w| w.starts_with(stem)),
        None => words.iter().any(|w| *w == key || w.strip_suffix('s') == Some(key)),
    };
    // "emulator" alone would file every terminal under games
    if text.contains("terminal emulator") || !cask && (name.starts_with("lib") || FOR_DEVELOPERS.split(' ').any(hit)) {
        return Category::Dev;
    }
    RULES.iter().find(|(_, keys)| keys.split(' ').any(hit)).map_or(Category::Other, |r| r.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_decide_the_category() {
        let of_desc = |d| of(true, "x", d);
        assert_eq!(of_desc("Web browser"), Category::Internet);
        assert_eq!(of_desc("Real-time strategy game"), Category::Games);
        assert_eq!(of_desc("Password manager"), Category::Security);
        assert_eq!(of_desc("Video EDITOR"), Category::Media, "the earlier rule wins");
        assert_eq!(of_desc("Tools for developers"), Category::Dev);
        assert_eq!(of_desc("Plays GAMES"), Category::Games, "plural");
    }

    #[test]
    fn a_keyword_inside_another_word_does_not_count() {
        // "ide" in "idea", "cli" in "clipboard" and "client", "code" in "codec"
        assert_eq!(of(false, "x", "An idea for a client codec"), Category::Other);
        assert_eq!(of(true, "x", "Clipboard history"), Category::Utilities);
    }

    #[test]
    fn a_terminal_emulator_is_not_a_game() {
        assert_eq!(of(true, "ghostty", "Terminal emulator that uses platform-native UI"), Category::Dev);
        assert_eq!(of(true, "sameboy", "Game Boy emulator"), Category::Games);
    }

    #[test]
    fn command_line_libraries_are_development_whatever_they_are_about() {
        for (name, desc) in [
            ("ace", "ADAPTIVE Communication Environment: OO network programming in C++"),
            ("adns", "C/C++ resolver library and DNS resolver utilities"),
            ("libspng", "C library for reading and writing PNG format"),
            ("vdt", "Math library of fast, approximate and vectorised functions"),
            ("skopeo", "Work with remote images registries"),
        ] {
            assert_eq!(of(false, name, desc), Category::Dev, "{name}");
        }
        assert_eq!(of(true, "x", "Photo library manager"), Category::Media, "an app with a library of photos is not for developers");
    }

    #[test]
    fn words_that_used_to_end_up_in_other() {
        let of_desc = |d| of(true, "x", d);
        assert_eq!(of_desc("AI coding agent"), Category::Dev);
        assert_eq!(of_desc("OpenJDK distribution"), Category::Dev);
        assert_eq!(of_desc("Crypto wallet"), Category::Office);
        assert_eq!(of_desc("Screensaver"), Category::Utilities);
        assert_eq!(of_desc("Team collaboration"), Category::Chat);
        assert_eq!(of_desc("Screen recorder"), Category::Media);
        assert_eq!(of(false, "adr-tools", "CLI tool for working with Architecture Decision Records"), Category::Dev, "a record is not a recording");
        assert_eq!(of(false, "scummvm", "Graphic adventure game interpreter"), Category::Games);
    }

    #[test]
    fn fonts_and_empty_or_odd_input() {
        assert_eq!(of(true, "font-fira-code", ""), Category::Fonts);
        assert_eq!(of(false, "font-tool", "Converts things"), Category::Other, "a formula is not a font");
        assert_eq!(of(true, "", ""), Category::Other);
        assert_eq!(of(true, "x", "🎮 ñ — ··"), Category::Other);
        assert_eq!(of(true, "x", &"word ".repeat(10_000)), Category::Other);
    }
}
