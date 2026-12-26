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

/// Padding between a pill's edge and its entries.
const PILL_PAD: f32 = 3.0;
const PILL_H: f32 = theme::CONTROL_H + 2.0 * PILL_PAD;
/// Gap between entries of a pill.
const GAP: f32 = 2.0;

fn hover_wash(p: &Palette) -> egui::Color32 {
    theme::tint(p.text, 0.05)
}

fn idle_icon(p: &Palette) -> egui::Color32 {
    theme::mix(p.text, p.bar, 0.25)
}

/// A bar entry: icon and, when `named`, its name; the full name and count are always in the tooltip and the accessibility label.
fn item_text(it: &Item) -> String {
    match it.badge {
        Some((n, true)) if n > 0 => format!("{} ({n})", it.label),
        _ => it.label.to_string(),
    }
}

fn item_width(ui: &egui::Ui, it: &Item, p: &Palette) -> f32 {
    10.0 + 18.0 + 6.0 + ui.painter().layout_no_wrap(item_text(it), FontId::proportional(theme::T_BODY), p.text).size().x + 10.0
}

/// The capsule behind a group of entries, and the area where they go.
fn pill(ui: &mut egui::Ui, rect: egui::Rect, p: &Palette, add: impl FnOnce(&mut egui::Ui)) {
    ui.painter().rect_filled(rect, theme::R_PILL, p.card);
    ui.painter().rect_stroke(rect, theme::R_PILL, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let inside = egui::UiBuilder::new().max_rect(rect.shrink(PILL_PAD)).layout(egui::Layout::left_to_right(Align::Center));
    let mut ui = ui.new_child(inside);
    ui.spacing_mut().item_spacing.x = GAP;
    add(&mut ui);
}

fn item(ui: &mut egui::Ui, it: &Item, named: bool, active: bool, p: &Palette) -> egui::Response {
    let g = named.then(|| ui.painter().layout_no_wrap(item_text(it), FontId::proportional(theme::T_BODY), p.text));
    let w = g.as_ref().map_or(theme::CONTROL_H, |g| 10.0 + 18.0 + 6.0 + g.size().x + 10.0);
    let (rect, r) = ui.allocate_exact_size(vec2(w, theme::CONTROL_H), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if active {
            p.accent
        } else if r.hovered() {
            hover_wash(p)
        } else {
            egui::Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, theme::R_PILL, fill);
        let x = if named { rect.left() + 19.0 } else { rect.center().x };
        let icon_rect = egui::Rect::from_center_size(egui::pos2(x, rect.center().y), vec2(18.0, 18.0));
        let on_fill = theme::on_accent(p);
        icons::paint(ui.painter(), icon_rect, it.icon, if active { on_fill } else { idle_icon(p) });
        if let Some(g) = g {
            let at = egui::pos2(rect.left() + 34.0, rect.center().y - g.size().y / 2.0);
            ui.painter().galley_with_override_text_color(at, g, if active { on_fill } else { p.text });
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
        .exact_size(theme::TITLEBAR_H + PILL_H + theme::S2)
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
            let area = ui.available_rect_before_wrap();
            let row = |x: f32, w: f32| egui::Rect::from_min_size(egui::pos2(x, area.top()), vec2(w, PILL_H));
            // Guide, Log, Settings and the catalog dot
            let util_w = 3.0 * theme::CONTROL_H + 10.0 + 3.0 * GAP + 2.0 * PILL_PAD + theme::S2;
            let util = row(area.right() - util_w, util_w);
            let main_w: f32 = items.iter().map(|it| item_width(ui, it, &p)).sum::<f32>() + GAP * (items.len() - 1) as f32 + 2.0 * PILL_PAD;
            // centred in the window; a narrow one pushes it left rather than under the other pill
            let x = (area.center().x - main_w / 2.0).min(util.left() - theme::S2 - main_w).max(area.left());
            pill(ui, row(x, main_w), &p, |ui| {
                for it in &items {
                    if item(ui, it, true, active == it.section, &p).clicked() {
                        out.push(Intent::Section(it.section));
                    }
                }
            });
            pill(ui, util, &p, |ui| {
                for (section, label, icon) in [
                    (Section::Help, t("Guida", "Guide"), Icon::Info),
                    (Section::Log, "Log", Icon::Log),
                    (Section::Settings, t("Impostazioni", "Settings"), Icon::Settings),
                ] {
                    if item(ui, &Item { section, label, icon, badge: None }, false, active == section, &p).clicked() {
                        out.push(Intent::Section(section));
                    }
                }
                status_dot(ui, app, &p);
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
    fn pill_entries_stay_readable_idle_hovered_and_active() {
        for p in [LIGHT, DARK] {
            let hover = over(p.card, hover_wash(&p));
            for fill in [p.card, hover] {
                assert!(contrast(idle_icon(&p), fill) >= 3.0, "idle icon on {fill:?}");
                assert!(contrast(p.text, fill) >= 4.5, "name on {fill:?}");
            }
            assert!(contrast(theme::on_accent(&p), p.accent) >= 4.5, "active name");
            assert!(contrast(p.accent, p.card) >= 3.0, "the active entry must differ from the pill");
        }
    }
}
