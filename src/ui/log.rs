use super::theme;
use super::widgets::{self, Btn};
use crate::app::{App, Intent};
use crate::i18n::t;
use eframe::egui::{self, RichText};

/// Session history of everything BrewShop logged (brew output, errors, catalog problems), with copy/export/clear.
pub fn show(ui: &mut egui::Ui, app: &App, out: &mut Vec<Intent>) {
    let p = theme::of(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Log").size(theme::T_TITLE).strong().family(crate::ui::theme::medium()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for (label, intent) in
                [(t("Svuota", "Clear"), Intent::ClearLog), (t("Esporta…", "Export…"), Intent::ExportLog), (t("Copia", "Copy"), Intent::CopyLog)]
            {
                if widgets::button(ui, label, Btn::Secondary).clicked() {
                    out.push(intent);
                }
            }
        });
    });
    ui.add_space(theme::S2);
    if app.history.is_empty() {
        ui.label(RichText::new(t("Nessuna attività in questa sessione.", "No activity in this session.")).color(p.weak));
        return;
    }
    let row_h = ui.text_style_height(&egui::TextStyle::Monospace);
    egui::ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show_rows(ui, row_h, app.history.len(), |ui, rows| {
        for line in &app.history[rows] {
            // lines are "<timestamp> <message>"
            let msg = line.split_once(' ').map_or("", |x| x.1);
            let color = if crate::agentlog::is_error(msg) {
                p.danger
            } else if msg.starts_with("Suggerimento") || msg.starts_with("Hint") {
                p.warning
            } else {
                p.text
            };
            ui.add(egui::Label::new(RichText::new(line).monospace().color(color)).selectable(true));
        }
    });
}
