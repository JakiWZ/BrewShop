use super::theme;
use eframe::egui::{self, RichText};

/// The user manual shown in the app: the repo's MANUALE.md (or MANUAL.en.md), so the two never drift apart.
fn manual() -> &'static str {
    if crate::i18n::en() { include_str!("../../MANUAL.en.md") } else { include_str!("../../MANUALE.md") }
}

/// Drops the inline Markdown markers (bold, italic, code); the bundled fonts have no bold/mono pairing worth the trouble.
fn plain(s: &str) -> String {
    let mut s = s.replace("**", "").replace(['*', '`'], "");
    // [text](url) -> text
    while let Some(m) = s.find("](") {
        let (Some(a), Some(e)) = (s[..m].rfind('['), s[m..].find(')')) else { break };
        s = format!("{}{}{}", &s[..a], &s[a + 1..m], &s[m + e + 1..]);
    }
    s
}

/// Renders the subset of Markdown MANUALE.md uses: headings, bullets, numbered steps, paragraphs and tables.
/// ponytail: table rows become "· first cell: rest" lines, not a grid (a wrapping grid in egui is fiddly); upgrade if tables get wide.
pub fn show(ui: &mut egui::Ui) {
    let p = theme::of(ui);
    let lines: Vec<&str> = manual().lines().collect();
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(760.0);
        for (i, line) in lines.iter().enumerate() {
            let t = line.trim_end();
            let text = |s: &str, size: f32| RichText::new(plain(s)).size(size).color(p.text);
            if let Some(h) = t.strip_prefix("# ") {
                ui.label(text(h, theme::T_TITLE).strong().family(crate::ui::theme::medium()));
            } else if let Some(h) = t.strip_prefix("## ") {
                ui.add_space(theme::S4);
                ui.label(text(h, theme::T_BODY).strong().family(crate::ui::theme::medium()));
            } else if let Some(h) = t.strip_prefix("### ") {
                ui.add_space(theme::S2);
                ui.label(text(h, theme::T_BODY).strong().family(crate::ui::theme::medium()));
            } else if t.starts_with('|') {
                let next_is_rule = lines.get(i + 1).is_some_and(|n| n.contains("---"));
                if next_is_rule || t.contains("---") {
                    continue; // header and separator rows
                }
                let cells: Vec<String> = t.trim_matches('|').split('|').map(|c| plain(c.trim())).collect();
                ui.label(text(&format!("· {}: {}", cells[0], cells[1..].join(" - ")), theme::T_BODY));
            } else if let Some(b) = t.strip_prefix("- ") {
                ui.label(text(&format!("· {b}"), theme::T_BODY));
            } else if let Some(b) = t.strip_prefix("  - ") {
                ui.label(text(&format!("      · {b}"), theme::T_BODY));
            } else if !t.is_empty() {
                ui.label(text(t, theme::T_BODY));
            } else {
                ui.add_space(theme::S1);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn markdown_markers_and_links_are_reduced_to_their_text() {
        assert_eq!(super::plain("tramite [Homebrew](https://brew.sh), **senza** `comandi` [x](y)"), "tramite Homebrew, senza comandi x");
        assert_eq!(super::plain("resta ]( così"), "resta ]( così");
        assert!(!super::plain(super::manual()).contains("]("));
        crate::i18n::set_en(true);
        assert!(super::manual().starts_with("# BrewShop: user manual") && !super::plain(super::manual()).contains("]("));
    }
}
