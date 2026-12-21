use super::theme;
use super::widgets::{self, Btn};
use crate::app::{App, Intent};
use crate::i18n::t;
use eframe::egui::{self, Margin, RichText};

/// Collapsible log of the running/last Homebrew operation. Shown only when there is something to say.
pub fn show(ui: &mut egui::Ui, app: &App, out: &mut Vec<Intent>) {
    if app.log.is_empty() && !app.busy {
        return;
    }
    let p = theme::of(ui);
    let height = if app.activity_open { 170.0 } else { 40.0 };
    egui::Panel::bottom("activity").exact_size(height).resizable(false).frame(egui::Frame::new().fill(p.card).inner_margin(Margin::symmetric(12, 6))).show(
        ui,
        |ui| {
            // one separation only: the surface step plus a top hairline, no box around the panel
            let top = ui.max_rect().expand2(egui::vec2(12.0, 6.0));
            ui.painter().hline(top.x_range(), top.top() + 0.5, egui::Stroke::new(1.0, p.separator));
            if app.busy {
                widgets::activity_bar(ui, ui.available_width());
                ui.add_space(theme::S1);
            }
            ui.horizontal(|ui| {
                let toggle = if app.activity_open { t("⌄  Nascondi attività", "⌄  Hide activity") } else { t("⌃  Attività", "⌃  Activity") };
                if widgets::button(ui, toggle, Btn::Ghost).clicked() {
                    out.push(Intent::ToggleActivity);
                }
                if app.confirm_quit {
                    ui.label(
                        RichText::new(t("Operazione in corso: chiudendo ora viene interrotta.", "Operation in progress: closing now interrupts it."))
                            .color(p.warning),
                    );
                    if widgets::button(ui, t("Chiudi comunque", "Close anyway"), Btn::Danger).clicked() {
                        out.push(Intent::QuitAnyway);
                    }
                    if widgets::button(ui, t("Resta", "Stay"), Btn::Secondary).clicked() {
                        out.push(Intent::StayOpen);
                    }
                } else if app.busy {
                    ui.label(RichText::new(t("Operazione in corso…", "Operation in progress…")).color(p.weak));
                    let tip = t(
                        "Interrompe il comando in corso. Un'installazione fermata a metà può dover essere rilanciata.",
                        "Stops the running command. An install stopped halfway may have to be run again.",
                    );
                    if widgets::button(ui, t("Annulla", "Cancel"), Btn::Secondary).on_hover_text(tip).clicked() {
                        out.push(Intent::Cancel);
                    }
                } else if !app.activity_open
                    && let Some(last) = app.log.last()
                {
                    ui.add(egui::Label::new(RichText::new(last).small().color(p.weak)).truncate());
                }
            });
            if app.activity_open {
                // only the visible rows are laid out: an upgrade can print thousands of lines
                let row_h = ui.text_style_height(&egui::TextStyle::Monospace);
                egui::ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show_rows(ui, row_h, app.log.len(), |ui, rows| {
                    for line in &app.log[rows] {
                        ui.add(egui::Label::new(RichText::new(line).monospace().color(line_color(&p, line))).selectable(true));
                    }
                });
            }
        },
    );
}

/// Commands and outcomes stand out; brew's chatter stays secondary.
fn line_color(p: &theme::Palette, line: &str) -> egui::Color32 {
    let l = line.trim_start();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|x| l.starts_with(x));
    if crate::agentlog::is_error(l) || starts(&["Non riuscito", "Failed"]) {
        p.danger
    } else if starts(&["Warning", "warning", "Attenzione"]) {
        p.warning
    } else if l == "Completato" || l == "Done" {
        p.success
    } else if l.starts_with("$ ") {
        p.text
    } else {
        p.weak
    }
}

#[cfg(test)]
mod tests {
    use super::line_color;
    use crate::ui::theme::{self, DARK, LIGHT};
    use eframe::egui::{self, FontFamily, FontId};

    #[test]
    fn outcomes_and_commands_get_their_colour() {
        for p in [LIGHT, DARK] {
            assert_eq!(line_color(&p, "$ brew services start tailscale"), p.text);
            assert_eq!(line_color(&p, "$ sudo brew upgrade"), p.text);
            assert_eq!(line_color(&p, "Completato"), p.success);
            assert_eq!(line_color(&p, "Done"), p.success);
            assert_eq!(line_color(&p, "Non riuscito"), p.danger);
            assert_eq!(line_color(&p, "Error: No such keg"), p.danger);
            assert_eq!(line_color(&p, "Warning: `tailscale` must be run as root"), p.warning);
            assert_eq!(line_color(&p, "Attenzione: tailscale va gestito come root."), p.warning);
            assert_eq!(line_color(&p, "==> Successfully started `tailscale`"), p.weak);
        }
    }

    /// BrewShop's own failure summary ("ERRORE: brew … non è terminato correttamente") is an error too.
    #[test]
    fn the_uppercase_failure_summary_is_red() {
        for p in [LIGHT, DARK] {
            assert_eq!(line_color(&p, "ERRORE: brew upgrade x non è terminato correttamente"), p.danger);
            assert_eq!(line_color(&p, "ERROR: brew upgrade x did not finish successfully"), p.danger);
        }
    }

    #[test]
    fn padded_empty_and_odd_lines_never_panic() {
        let p = DARK;
        assert_eq!(line_color(&p, "   Warning: indented"), p.warning);
        assert_eq!(line_color(&p, "  Completato  "), p.weak, "only an exact outcome line is green");
        assert_eq!(line_color(&p, ""), p.weak);
        assert_eq!(line_color(&p, "🍺 Pouring"), p.weak);
        assert_eq!(line_color(&p, "$"), p.weak);
        assert_eq!(line_color(&p, &"x".repeat(100_000)), p.weak);
        assert_eq!(line_color(&p, "Errorless output"), p.danger, "prefix match is deliberate: brew's errors start this way");
    }

    #[test]
    fn the_toggle_chevrons_exist_in_the_bundled_fonts() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        assert!(ctx.fonts_mut(|f| f.has_glyphs(&FontId::new(theme::T_BODY, FontFamily::Proportional), "⌃⌄")));
    }
}
