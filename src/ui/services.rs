use super::icons::Icon;
use super::theme::{self, Palette};
use super::widgets::{self, Btn};
use crate::app::{App, Intent};
use crate::i18n::t;
use eframe::egui::{self, Color32, CursorIcon, FontId, RichText, Sense, WidgetInfo, WidgetType, text::LayoutJob, vec2};

fn status_color(p: &Palette, status: &str) -> Color32 {
    match status {
        "started" => p.success,
        "none" | "stopped" => p.weak,
        "error" => p.danger,
        _ => p.warning,
    }
}

/// What `brew services` reports, in the user's words; anything new passes through untouched.
fn status_label(status: &str) -> &str {
    match status.trim() {
        "started" => t("In esecuzione", "Running"),
        "stopped" | "none" => t("Fermo", "Stopped"),
        "scheduled" => t("Pianificato", "Scheduled"),
        "error" => t("Errore", "Error"),
        "unknown" | "?" | "" => t("Sconosciuto", "Unknown"),
        _ => status,
    }
}

/// The buttons that make sense for a status, the likely next step first and primary.
/// An unknown status gets every command, none promoted: we can't tell which one is right.
fn actions(status: &str) -> Vec<(&'static str, &'static str, Btn)> {
    let start = |kind| (t("Avvia", "Start"), "start", kind);
    let stop = |kind| (t("Ferma", "Stop"), "stop", kind);
    let restart = |kind| (t("Riavvia", "Restart"), "restart", kind);
    match status.trim() {
        "started" | "scheduled" | "error" => vec![restart(Btn::Primary), stop(Btn::Secondary)],
        "stopped" | "none" => vec![start(Btn::Primary)],
        _ => vec![start(Btn::Secondary), stop(Btn::Secondary), restart(Btn::Secondary)],
    }
}

/// The one command worth a button on the row: stop what runs, start what is stopped.
fn quick_action(status: &str) -> Option<(&'static str, &'static str)> {
    match status.trim() {
        "started" | "scheduled" | "error" => Some((t("Ferma", "Stop"), "stop")),
        "stopped" | "none" => Some((t("Avvia", "Start"), "start")),
        _ => None,
    }
}

pub fn list(ui: &mut egui::Ui, app: &App, out: &mut Vec<Intent>) {
    let p = theme::of(ui);
    ui.label(RichText::new(t("Servizi", "Services")).size(crate::ui::theme::T_TITLE).strong().family(crate::ui::theme::medium()));
    super::banners(ui, app, out);
    if app.services.is_empty() {
        widgets::empty_state(
            ui,
            Icon::Services,
            t("Nessun servizio", "No services"),
            t("Nessun servizio Homebrew installato (o brew services non è disponibile).", "No Homebrew service installed (or brew services is unavailable)."),
        );
        return;
    }
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (name, status, _) in &app.services {
            let selected = app.svc.as_deref() == Some(name.as_str());
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), theme::ROW_H), Sense::click());
            if ui.is_rect_visible(rect) {
                if selected {
                    ui.painter().rect_filled(rect, theme::R_CONTROL, theme::tint(p.accent, 0.14));
                } else if r.hovered() {
                    ui.painter().rect_filled(rect, theme::R_CONTROL, p.card);
                }
                widgets::paint_avatar(ui.painter(), egui::pos2(rect.left() + 26.0, rect.center().y), 15.0, name);
                let desc = app.catalog.iter().find(|c| !c.cask && c.name == *name).map_or("", |c| c.desc.as_str());
                let name_y = if desc.is_empty() { rect.center().y } else { rect.center().y - 9.0 };
                let text = |y: f32, text: &str, size: f32, color: Color32| {
                    // room on the right for the button and the status
                    let mut job = LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 52.0 - 260.0).max(10.0));
                    let g = ui.painter().layout_job(job);
                    ui.painter().galley(egui::pos2(rect.left() + 52.0, y - g.size().y / 2.0), g, color);
                };
                text(name_y, name, theme::T_BODY, p.text);
                if !desc.is_empty() {
                    text(rect.center().y + 10.0, desc, theme::T_SECONDARY, p.weak);
                }
                let color = status_color(&p, status);
                let g = ui.painter().layout_no_wrap(format!("● {}", status_label(status)), egui::FontId::proportional(crate::ui::theme::T_SECONDARY), color);
                let b = egui::Rect::from_center_size(egui::pos2(rect.right() - 14.0 - g.size().x / 2.0 - 8.0, rect.center().y), g.size() + vec2(16.0, 6.0));
                ui.painter().rect_filled(b, theme::R_PILL, theme::tint(color, 0.14));
                ui.painter().galley(b.center() - g.size() / 2.0, g, color);
                widgets::focus_ring(ui, &r, rect, &p);
                if let Some((label, verb)) = quick_action(status) {
                    let at = egui::Rect::from_min_max(rect.min, egui::pos2(b.left() - theme::S3, rect.bottom()));
                    // a detached child: the button must not move the list's cursor
                    let mut row = ui.new_child(egui::UiBuilder::new().id_salt(name).max_rect(at).layout(egui::Layout::right_to_left(egui::Align::Center)));
                    row.add_enabled_ui(!app.busy, |ui| {
                        let button = widgets::button(ui, label, Btn::Secondary);
                        let about = format!("{label} {name}");
                        button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, !app.busy, &about));
                        if button.clicked() {
                            out.push(Intent::ServiceAction(verb, name.clone()));
                        }
                    });
                }
            }
            let label = format!("{name}, {}", status_label(status));
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
            if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                out.push(Intent::SelectService(name.clone()));
            }
        }
    });
}

pub fn detail(ui: &mut egui::Ui, app: &App, out: &mut Vec<Intent>) {
    let p = theme::of(ui);
    // a reading width, not the whole window: three buttons don't need 900px of card
    ui.set_max_width(640.0);
    let Some(name) = app.svc.clone() else {
        widgets::empty_state(
            ui,
            Icon::Services,
            t("Seleziona un servizio", "Select a service"),
            t("Qui trovi stato e comandi.", "Status and controls appear here."),
        );
        return;
    };
    let (status, root) = app.services.iter().find(|s| s.0 == name).map_or(("?", false), |s| (s.1.as_str(), s.2));
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        widgets::paint_avatar(ui.painter(), rect.center(), 22.0, &name);
        ui.vertical(|ui| {
            ui.label(RichText::new(&name).size(crate::ui::theme::T_TITLE).strong().family(crate::ui::theme::medium()));
            widgets::pill(ui, &format!("● {}", status_label(status)), status_color(&p, status));
        });
    });
    ui.add_space(theme::S3);
    widgets::card(ui, |ui| {
        ui.label(RichText::new(t("Controlli", "Controls")).strong().family(crate::ui::theme::medium()));
        ui.label(
            RichText::new(t("Questi comandi avviano o fermano il servizio subito.", "These commands start or stop the service right away."))
                .small()
                .color(p.weak),
        );
        if root {
            ui.label(
                RichText::new(t(
                    "Servizio di sistema (root): ti verrà chiesta la password di amministratore.",
                    "System service (root): you will be asked for the administrator password.",
                ))
                .small()
                .color(p.warning),
            );
        }
        ui.add_enabled_ui(!app.busy, |ui| {
            ui.horizontal(|ui| {
                for (label, verb, kind) in actions(status) {
                    if widgets::button(ui, label, kind).clicked() {
                        out.push(Intent::ServiceAction(verb, name.clone()));
                    }
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::{Btn, actions, status_label};
    use crate::i18n::set_en;

    #[test]
    fn known_statuses_are_words_in_both_languages() {
        set_en(false);
        assert_eq!(status_label("started"), "In esecuzione");
        assert_eq!(status_label("stopped"), "Fermo");
        assert_eq!(status_label("none"), "Fermo");
        assert_eq!(status_label("error"), "Errore");
        assert_eq!(status_label("scheduled"), "Pianificato");
        set_en(true);
        assert_eq!(status_label("started"), "Running");
        assert_eq!(status_label("error"), "Error");
        assert_eq!(status_label("none"), "Stopped");
        set_en(false);
    }

    #[test]
    fn missing_or_padded_status_still_reads() {
        set_en(false);
        assert_eq!(status_label("?"), "Sconosciuto"); // what parse_services stores when brew omits it
        assert_eq!(status_label(""), "Sconosciuto");
        assert_eq!(status_label("unknown"), "Sconosciuto");
        assert_eq!(status_label("  started \n"), "In esecuzione");
    }

    #[test]
    fn a_status_brew_adds_later_passes_through() {
        for s in ["other", "🍺", "x".repeat(10_000).as_str(), "STARTED"] {
            assert_eq!(status_label(s), s);
        }
    }

    fn verbs(status: &str) -> Vec<(&'static str, Btn)> {
        actions(status).into_iter().map(|a| (a.1, a.2)).collect()
    }

    #[test]
    fn buttons_follow_the_service_state() {
        let running = vec![("restart", Btn::Primary), ("stop", Btn::Secondary)];
        assert_eq!(verbs("started"), running);
        assert_eq!(verbs("scheduled"), running);
        assert_eq!(verbs("error"), running, "a failed service is restarted, not started twice");
        assert_eq!(verbs("stopped"), vec![("start", Btn::Primary)]);
        assert_eq!(verbs("none"), vec![("start", Btn::Primary)]);
        assert_eq!(verbs(" started\n"), running);
    }

    #[test]
    fn an_unknown_state_offers_everything_and_promotes_nothing() {
        for s in ["?", "", "unknown", "🍺", "STARTED", &"x".repeat(10_000)] {
            let v = verbs(s);
            assert_eq!(v.iter().map(|a| a.0).collect::<Vec<_>>(), ["start", "stop", "restart"], "{s:?}");
            assert!(v.iter().all(|a| a.1 == Btn::Secondary), "{s:?}");
        }
    }

    #[test]
    fn button_labels_are_translated() {
        set_en(false);
        assert_eq!(actions("started")[0].0, "Riavvia");
        set_en(true);
        assert_eq!(actions("started")[0].0, "Restart");
        assert_eq!(actions("none")[0].0, "Start");
        set_en(false);
    }
}
