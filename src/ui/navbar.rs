use super::icons::{self, Icon};
use super::theme::{self, Palette};
use super::widgets;
use crate::app::{App, Intent, Section};
use crate::catalog::{CatalogStatus, Level, status_label};
use crate::i18n::t;
use eframe::egui::{self, Align, CursorIcon, FontId, Margin, Sense, Stroke, WidgetInfo, WidgetType, vec2};

struct Item {
    section: Section,
    label: &'static str,
    icon: Icon,
    badge: Option<(usize, bool)>, // (count, shown next to the name; otherwise only in the tooltip)
}

/// Fills and icon colour of a bar entry: neutral greys only, the accent stays for focus.
fn active_wash(p: &Palette) -> egui::Color32 {
    theme::tint(p.text, 0.09)
}

fn hover_wash(p: &Palette) -> egui::Color32 {
    theme::tint(p.text, 0.05)
}

fn idle_icon(p: &Palette) -> egui::Color32 {
    theme::mix(p.text, p.bar, 0.25)
}

/// A bar entry: icon and, when `named`, its name; the full name and count are always in the tooltip and the accessibility label.
fn item(ui: &mut egui::Ui, it: &Item, named: bool, active: bool, p: &Palette) -> egui::Response {
    let text = match it.badge {
        Some((n, true)) if n > 0 => format!("{} ({n})", it.label),
        _ => it.label.to_string(),
    };
    let g = named.then(|| ui.painter().layout_no_wrap(text, FontId::proportional(theme::T_BODY), p.text));
    let w = g.as_ref().map_or(theme::CONTROL_H, |g| 10.0 + 18.0 + 6.0 + g.size().x + 10.0);
    let (rect, r) = ui.allocate_exact_size(vec2(w, theme::CONTROL_H), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if active {
            active_wash(p)
        } else if r.hovered() {
            hover_wash(p)
        } else {
            egui::Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, theme::R_CONTROL, fill);
        let x = if named { rect.left() + 19.0 } else { rect.center().x };
        let icon_rect = egui::Rect::from_center_size(egui::pos2(x, rect.center().y), vec2(18.0, 18.0));
        icons::paint(ui.painter(), icon_rect, it.icon, if active { p.text } else { idle_icon(p) });
        if let Some(g) = g {
            ui.painter().galley(egui::pos2(rect.left() + 34.0, rect.center().y - g.size().y / 2.0), g, p.text);
        }
        widgets::focus_ring(ui, &r, rect, p);
    }
    let label = match it.badge.filter(|b| b.0 > 0) {
        Some((n, _)) => format!("{}, {n}", it.label),
        None => it.label.to_string(),
    };
    r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, active, &label));
    r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(label)
}

pub fn show(ui: &mut egui::Ui, app: &App, out: &mut Vec<Intent>) {
    let p = theme::of(ui);
    // the native traffic lights and window drag live in the top strip: the entries start below it
    let margin = Margin { left: theme::S3 as i8, right: theme::S3 as i8, top: theme::TITLEBAR_H as i8, bottom: theme::S2 as i8 };
    let panel = egui::Panel::top("navbar")
        .exact_size(theme::TITLEBAR_H + theme::CONTROL_H + theme::S2)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(p.bar).inner_margin(margin).stroke(Stroke::NONE))
        .show(ui, |ui| {
            let active = app.section();
            let mut items = vec![
                Item { section: Section::Browse, label: t("Scopri", "Discover"), icon: Icon::Browse, badge: None },
                Item {
                    section: Section::Installed,
                    label: t("Le mie app", "My apps"),
                    icon: Icon::Installed,
                    badge: Some((app.vis_cache.as_ref().map_or(0, |c| c.mine), false)),
                },
                Item { section: Section::Updates, label: t("Aggiornamenti", "Updates"), icon: Icon::Updates, badge: Some((app.count(&app.outdated), true)) },
            ];
            if app.show_formulae || !app.services.is_empty() {
                items.push(Item {
                    section: Section::Services,
                    label: t("Servizi", "Services"),
                    icon: Icon::Services,
                    badge: Some((app.services.len(), false)),
                });
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                icons::show(ui, Icon::Package, 20.0, p.text);
                ui.add_space(theme::S2);
                for it in &items {
                    if item(ui, it, true, active == it.section, &p).clicked() {
                        out.push(Intent::Section(it.section));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    // right to left: each entry sits before the previous one
                    for (section, label, icon) in [
                        (Section::Settings, t("Impostazioni", "Settings"), Icon::Settings),
                        (Section::Log, "Log", Icon::Log),
                        (Section::Help, t("Guida", "Guide"), Icon::Info),
                    ] {
                        if item(ui, &Item { section, label, icon, badge: None }, false, active == section, &p).clicked() {
                            out.push(Intent::Section(section));
                        }
                    }
                    status_dot(ui, app, &p);
                });
            });
        });
    // a hairline between the bar and the page
    let r = panel.response.rect;
    ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, p.border));
}

/// Catalog status: a dot whose tooltip carries the full text.
fn status_dot(ui: &mut egui::Ui, app: &App, p: &Palette) {
    let (text, level, detail) = match &app.catalog_status {
        None => (t("Caricamento catalogo…", "Loading the catalog…").to_string(), None, None),
        Some(s) => {
            let (mut t, l, d) = status_label(s);
            if let (CatalogStatus::Fresh, Some(at)) = (s, app.catalog_at) {
                t = format!("{t} ({})", crate::catalog::age_text(at.elapsed()));
            }
            (t, Some(l), d)
        }
    };
    // loading is neutral (not "ok"): the dot only turns green once a catalog is really there
    let color = match level {
        None => p.weak,
        Some(Level::Ok) => p.success,
        Some(Level::Warn) => p.warning,
        Some(Level::Error) => p.danger,
    };
    let tip = match &detail {
        Some(d) => format!("{text}\n{d}"),
        None => text,
    };
    let (rect, dot) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
    dot.on_hover_text(tip);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{DARK, LIGHT, contrast, over};

    #[test]
    fn bar_entries_stay_readable_on_their_neutral_fills() {
        for p in [LIGHT, DARK] {
            let (active, hover) = (over(p.bar, active_wash(&p)), over(p.bar, hover_wash(&p)));
            for fill in [active, hover] {
                assert!(contrast(p.text, fill) >= 3.0, "active icon on {fill:?}");
                assert!(contrast(idle_icon(&p), fill) >= 3.0, "idle icon on {fill:?}");
            }
            assert!(contrast(idle_icon(&p), p.bar) >= 3.0, "idle icon");
            assert!(contrast(p.text, p.bar) >= 3.0, "updates mark");
            assert!(contrast(active, p.bar) >= 1.1, "the active entry must differ from the bar: {active:?}");
        }
    }
}
