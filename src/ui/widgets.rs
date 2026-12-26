//! Reusable controls built on egui: buttons, chips, pills, cards, banners, avatars and the search field.
use super::icons::{self, Icon};
use super::theme::{self, Palette};
use crate::catalog::Level;
use crate::i18n::t;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Margin, Response, RichText, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, vec2,
};

/// How often the activity bar redraws while something is running (about 12 frames a second); never used at rest.
pub const ACTIVITY_FRAME: std::time::Duration = std::time::Duration::from_millis(80);

/// Thin indeterminate bar for "something is running". It is the only animation in the app: it asks for a repaint
/// only while it is on screen, i.e. only while a worker is busy, and it always comes with text next to it.
pub fn activity_bar(ui: &mut Ui, width: f32) {
    let p = theme::of(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(width, 3.0), Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::ProgressIndicator, true, t("Operazione in corso", "Operation in progress")));
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.painter().rect_filled(rect, 2.0, theme::tint(p.accent, 0.18));
    let phase = (ui.input(|i| i.time) * 0.9).fract() as f32;
    let len = rect.width() * 0.3;
    let start = phase * (rect.width() + len) - len;
    let (a, b) = (start.max(0.0), (start + len).min(rect.width()));
    if b > a {
        ui.painter().rect_filled(egui::Rect::from_min_max(rect.min + vec2(a, 0.0), rect.min + vec2(b, 3.0)), 2.0, p.accent);
    }
    ui.ctx().request_repaint_after(ACTIVITY_FRAME);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Btn {
    Primary,
    Secondary,
    Danger,
    /// Danger in its "are you sure?" state.
    DangerSolid,
    Ghost,
}

/// Danger buttons carry a warning sign: with a red system accent, colour alone can't tell them from the primary action.
fn shown_label(label: &str, kind: Btn) -> std::borrow::Cow<'_, str> {
    match kind {
        Btn::Danger | Btn::DangerSolid if !label.starts_with(DANGER_MARK) => format!("{DANGER_MARK}{label}").into(),
        _ => label.into(),
    }
}

pub const DANGER_MARK: &str = "⚠ ";

/// Egui's own buttons (menus) without the resting fill and outline, like `Btn::Ghost`: a column of
/// identical boxed "…" turns rows into a grid of borders. Hover and press keep their wash.
pub fn ghost(style: &mut egui::Style) {
    let w = &mut style.visuals.widgets;
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.inactive.bg_stroke = Stroke::NONE;
}

/// The one button used everywhere. Disabled state comes from the surrounding `add_enabled_ui`.
pub fn button(ui: &mut Ui, label: &str, kind: Btn) -> Response {
    let p = theme::of(ui);
    let (fill, stroke, text) = match kind {
        Btn::Primary => (p.accent, Stroke::NONE, theme::on_accent(&p)),
        Btn::Secondary => (Color32::TRANSPARENT, Stroke::new(1.0, p.border), p.text),
        Btn::Danger => (Color32::TRANSPARENT, Stroke::new(1.0, p.danger), p.danger),
        Btn::DangerSolid => (p.danger, Stroke::NONE, if p.danger.r() > 0xE0 { Color32::BLACK } else { Color32::WHITE }),
        Btn::Ghost => (Color32::TRANSPARENT, Stroke::NONE, p.text),
    };
    // state fills: resting / hovered / pressed. Hover is a neutral lift; only pressed borrows the accent
    let t = |c: Color32, a: f32| theme::tint(c, a);
    let (hover, down) = match kind {
        Btn::Primary => (theme::mix(p.accent, p.text, 0.12), theme::mix(p.accent, p.text, 0.24)),
        Btn::Secondary => (t(p.text, 0.07), t(p.accent, 0.20)),
        Btn::Danger => (t(p.danger, 0.10), t(p.danger, 0.20)),
        Btn::DangerSolid => (theme::mix(p.danger, p.text, 0.12), theme::mix(p.danger, p.text, 0.24)),
        Btn::Ghost => (t(p.text, 0.07), t(p.text, 0.12)),
    };
    let b = egui::Button::new(RichText::new(shown_label(label, kind)).color(text))
        .stroke(stroke)
        .corner_radius(CornerRadius::same(theme::R_CONTROL))
        .min_size(vec2(0.0, theme::CONTROL_H));
    let b = ui
        .scope(|ui| {
            let w = &mut ui.style_mut().visuals.widgets;
            (w.inactive.weak_bg_fill, w.hovered.weak_bg_fill, w.active.weak_bg_fill) = (fill, hover, down);
            ui.add(b)
        })
        .inner;
    let r = b.on_hover_cursor(CursorIcon::PointingHand);
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    r
}

/// "‹ label": arrow and text are one control (one click area, one hover wash).
pub fn back_button(ui: &mut Ui, label: &str) -> Response {
    let p = theme::of(ui);
    let g = ui.painter().layout_no_wrap(label.to_string(), egui::FontId::proportional(theme::T_BODY), p.text);
    let (rect, r) = ui.allocate_exact_size(vec2(10.0 + 16.0 + 6.0 + g.size().x + 12.0, theme::CONTROL_H), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if r.is_pointer_button_down_on() {
            theme::tint(p.text, 0.12)
        } else if r.hovered() {
            theme::tint(p.text, 0.07)
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, theme::R_CONTROL, fill);
        icons::paint(ui.painter(), egui::Rect::from_min_size(rect.left_center() + vec2(10.0, -8.0), vec2(16.0, 16.0)), Icon::Back, p.text);
        ui.painter().galley(rect.left_center() + vec2(32.0, -g.size().y / 2.0), g, p.text);
        focus_ring(ui, &r, rect, &p);
    }
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// Square icon-only button with an accessible label and tooltip.
pub fn icon_button(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    let color = theme::of(ui).text;
    icon_button_in(ui, icon, label, color)
}

/// An icon button on a coloured surface: `color` is what reads on it.
pub fn icon_button_in(ui: &mut Ui, icon: Icon, label: &str, color: Color32) -> Response {
    let p = theme::of(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(theme::CONTROL_H, theme::CONTROL_H), Sense::click());
    let enabled = ui.is_enabled();
    if ui.is_rect_visible(rect) {
        let fill = if !enabled {
            Color32::TRANSPARENT
        } else if r.is_pointer_button_down_on() {
            theme::tint(p.accent, 0.20)
        } else if r.hovered() {
            theme::tint(color, 0.15)
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, theme::R_CONTROL, fill);
        icons::paint(ui.painter(), rect.shrink(6.0), icon, if enabled { color } else { theme::tint(color, 0.4) });
        focus_ring(ui, &r, rect, &p);
    }
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    r.on_hover_text(label).on_hover_cursor(CursorIcon::PointingHand)
}

pub fn focus_ring(ui: &Ui, r: &Response, rect: egui::Rect, p: &Palette) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect, theme::R_CONTROL, Stroke::new(2.0, p.accent), StrokeKind::Outside);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BoxState {
    Normal,
    Hover,
    Pressed,
    Disabled,
}

/// (fill, outline, check mark) of the checkbox square. Off: neutral wash and a `weak` outline (>= 3:1 on every
/// surface); on: accent fill with the on-accent mark. Hover is neutral, the accent only deepens when pressed.
pub fn checkbox_colors(p: &Palette, on: bool, st: BoxState) -> (Color32, Color32, Color32) {
    let mark = theme::on_accent(p);
    match (on, st) {
        (false, BoxState::Normal) => (Color32::TRANSPARENT, p.weak, mark),
        (false, BoxState::Hover) => (theme::tint(p.text, 0.07), p.weak, mark),
        (false, BoxState::Pressed) => (theme::tint(p.accent, 0.22), p.accent, mark),
        (true, BoxState::Normal) => (p.accent, p.accent, mark),
        (true, BoxState::Hover) => (theme::mix(p.accent, p.text, 0.12), p.accent, mark),
        (true, BoxState::Pressed) => (theme::mix(p.accent, p.text, 0.24), p.accent, mark),
        (false, BoxState::Disabled) => (Color32::TRANSPARENT, theme::tint(p.weak, 0.5), mark),
        (true, BoxState::Disabled) => (theme::tint(p.weak, 0.6), theme::tint(p.weak, 0.6), mark),
    }
}

/// Square checkbox with a label; the whole row is the click target. Same contract as `Ui::checkbox`.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
    let p = theme::of(ui);
    let enabled = ui.is_enabled();
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(theme::T_BODY), if enabled { p.text } else { p.weak });
    let size = vec2(18.0 + 8.0 + galley.size().x, 28.0);
    let (rect, mut r) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    if r.clicked() {
        *checked = !*checked;
        r.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let st = if !enabled {
            BoxState::Disabled
        } else if r.is_pointer_button_down_on() {
            BoxState::Pressed
        } else if r.hovered() {
            BoxState::Hover
        } else {
            BoxState::Normal
        };
        let (fill, outline, mark) = checkbox_colors(&p, *checked, st);
        let b = egui::Rect::from_center_size(egui::pos2(rect.left() + 9.0, rect.center().y), vec2(18.0, 18.0));
        ui.painter().rect_filled(b, 5.0, fill);
        ui.painter().rect_stroke(b, 5.0, Stroke::new(1.5, outline), StrokeKind::Inside);
        if *checked {
            let c = b.center();
            let pts = [c + vec2(-4.5, 0.5), c + vec2(-1.5, 3.5), c + vec2(4.5, -3.5)];
            ui.painter().line_segment([pts[0], pts[1]], Stroke::new(2.0, mark));
            ui.painter().line_segment([pts[1], pts[2]], Stroke::new(2.0, mark));
        }
        ui.painter().galley(egui::pos2(rect.left() + 26.0, rect.center().y - galley.size().y / 2.0), galley, if enabled { p.text } else { p.weak });
        focus_ring(ui, &r, b, &p);
    }
    let on = *checked;
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, label));
    if enabled { r.on_hover_cursor(CursorIcon::PointingHand) } else { r }
}

/// Small rounded label ("Installato", "Aggiornabile"...). Meaning is in the text, colour only reinforces it.
pub fn pill(ui: &mut Ui, text: &str, color: Color32) -> Response {
    egui::Frame::new()
        .fill(theme::tint(color, 0.14))
        .corner_radius(CornerRadius::same(theme::R_PILL))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| ui.label(RichText::new(text).small().strong().family(crate::ui::theme::medium()).color(color)))
        .response
}

/// Selectable filter chip.
/// Joined segmented control: returns the index clicked, if any.
pub fn segmented(ui: &mut Ui, options: &[&str], selected: usize) -> Option<usize> {
    let p = theme::of(ui);
    let font = FontId::proportional(theme::T_BODY);
    let mut hit = None;
    ui.spacing_mut().item_spacing.x = 0.0;
    // explicit direction: `horizontal` would mirror inside a right-to-left row and swap the rounded ends
    // only its own width: `with_layout` would take the whole row and push the control away from the right edge
    let width = options.iter().map(|l| ui.painter().layout_no_wrap(l.to_string(), font.clone(), p.text).size().x + 28.0).sum();
    ui.allocate_ui_with_layout(vec2(width, 28.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        for (i, label) in options.iter().enumerate() {
            let g = ui.painter().layout_no_wrap(label.to_string(), font.clone(), p.text);
            let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 28.0, 28.0), Sense::click());
            let r = r.on_hover_cursor(CursorIcon::PointingHand);
            r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, i == selected, label));
            let (fill, text) =
                if i == selected { (p.accent, theme::on_accent(&p)) } else { (if r.hovered() { theme::tint(p.text, 0.07) } else { p.control }, p.text) };
            let n = options.len();
            let rad = |on: bool| if on { theme::R_CONTROL } else { 0 };
            let cr = CornerRadius { nw: rad(i == 0), sw: rad(i == 0), ne: rad(i + 1 == n), se: rad(i + 1 == n) };
            ui.painter().rect_filled(rect, cr, fill);
            ui.painter().rect_stroke(rect, cr, Stroke::new(1.0, p.border), StrokeKind::Inside);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font.clone(), text);
            if r.clicked() {
                hit = Some(i);
            }
        }
    });
    hit
}

/// Pill-shaped on/off switch with a label to its left.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let p = theme::of(ui);
    let mut resp = ui
        .horizontal(|ui| {
            ui.label(label);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (rect, r) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
                let r = r.on_hover_cursor(CursorIcon::PointingHand);
                r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *on, label));
                ui.painter().rect_filled(rect, theme::R_PILL, if *on { p.accent } else { p.control });
                ui.painter().rect_stroke(rect, theme::R_PILL, Stroke::new(1.0, if *on { p.accent } else { p.border }), StrokeKind::Inside);
                let x = if *on { rect.right() - 11.0 } else { rect.left() + 11.0 };
                ui.painter().circle_filled(egui::pos2(x, rect.center().y), 8.0, if *on { theme::on_accent(&p) } else { p.weak });
                r
            })
            .inner
        })
        .inner;
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp
}

pub fn chip(ui: &mut Ui, text: &str, selected: bool) -> Response {
    chip_with(ui, text, selected, None)
}

/// A chip that may carry the colour of what it filters, so the chips double as the legend of the labels.
pub fn chip_with(ui: &mut Ui, text: &str, selected: bool, swatch: Option<Color32>) -> Response {
    let p = theme::of(ui);
    let font = FontId::proportional(crate::ui::theme::T_BODY);
    let color = p.text;
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let lead = if swatch.is_some() { 18.0 } else { 0.0 };
    let size = galley.size() + vec2(20.0 + lead, 10.0);
    let (rect, r) = ui.allocate_exact_size(size.max(vec2(0.0, 26.0)), Sense::click());
    if ui.is_rect_visible(rect) {
        // selected = filled with ink; hover = neutral lift
        let fill = if selected {
            p.accent
        } else if r.is_pointer_button_down_on() {
            theme::tint(p.accent, 0.16)
        } else if r.hovered() {
            theme::tint(p.text, 0.07)
        } else {
            p.control
        };
        ui.painter().rect_filled(rect, theme::R_PILL, fill);
        ui.painter().rect_stroke(rect, theme::R_PILL, Stroke::new(1.0, if selected { p.accent } else { p.border }), StrokeKind::Inside);
        let ink = if selected { theme::on_accent(&p) } else { color };
        if let Some(c) = swatch {
            let square = egui::Rect::from_center_size(egui::pos2(rect.left() + 16.0, rect.center().y), vec2(12.0, 12.0));
            ui.painter().rect_filled(square, 3, c);
            // the darkest categories would vanish into a dark chip
            ui.painter().rect_stroke(square, 3, Stroke::new(1.0, p.weak), StrokeKind::Outside);
        }
        ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0 + vec2(lead / 2.0, 0.0), galley, ink);
        focus_ring(ui, &r, rect, &p);
    }
    r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, selected, text));
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// A rounded surface that groups related content.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = theme::of(ui);
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(theme::R_CARD))
        .inner_margin(Margin::same(theme::S4 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn level_color(p: &Palette, level: &Level) -> Color32 {
    match level {
        Level::Ok => p.weak,
        Level::Warn => p.warning,
        Level::Error => p.danger,
    }
}

/// Full-width message strip. Returns the index of the action button that was clicked.
pub fn banner(ui: &mut Ui, level: Level, title: &str, detail: Option<&str>, actions: &[&str]) -> Option<usize> {
    let p = theme::of(ui);
    let color = level_color(&p, &level);
    let is_error = matches!(level, Level::Error);
    let mut clicked = None;
    egui::Frame::new()
        .fill(theme::tint(color, 0.10))
        .stroke(Stroke::new(1.0, theme::tint(color, 0.45)))
        .corner_radius(CornerRadius::same(theme::R_CONTROL))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icons::show(ui, if is_error { Icon::Warning } else { Icon::Info }, 18.0, color);
                // the text wraps before a width reserved for the buttons; they then fill the text's height, so they stay vertically centred
                let font = FontId::proportional(theme::T_BODY);
                let width = |a: &&str| ui.painter().layout_no_wrap(a.to_string(), font.clone(), p.text).size().x;
                let reserve: f32 = actions.iter().map(|a| width(a) + theme::S3 * 2.0 + theme::S2).sum();
                ui.vertical(|ui| {
                    ui.set_max_width((ui.available_width() - reserve).max(120.0));
                    if detail.is_none() {
                        // a lone title sits on the buttons' centre line
                        ui.add_space((theme::CONTROL_H - ui.text_style_height(&egui::TextStyle::Body)) / 2.0);
                    }
                    ui.label(RichText::new(title).strong().family(crate::ui::theme::medium()).color(color));
                    if let Some(d) = detail {
                        ui.label(RichText::new(d).small().color(p.weak));
                    }
                });
                let h = ui.min_rect().height();
                // right-to-left: the first action ends up rightmost
                ui.allocate_ui_with_layout(vec2(ui.available_width(), h), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for (i, a) in actions.iter().enumerate() {
                        if button(ui, a, if i == 0 { Btn::Primary } else { Btn::Ghost }).clicked() {
                            clicked = Some(i);
                        }
                    }
                });
            });
        });
    clicked
}

/// Centered placeholder for lists with nothing to show.
pub fn empty_state(ui: &mut Ui, icon: Icon, title: &str, body: &str) {
    let p = theme::of(ui);
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height().min(320.0) * 0.25);
        let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        icons::paint(ui.painter(), rect, icon, p.weak);
        ui.add_space(theme::S2);
        ui.label(RichText::new(title).size(crate::ui::theme::T_BODY).strong().family(crate::ui::theme::medium()));
        ui.label(RichText::new(body).color(p.weak));
    });
}

/// The avatar palette: eight muted tints that sit well next to any accent; all take white text (≥ 4.5:1).
const AVATAR_TINTS: [Color32; 8] = [
    Color32::from_rgb(0x8A, 0x4B, 0x1F), // copper
    Color32::from_rgb(0x3F, 0x6B, 0x4F), // green
    Color32::from_rgb(0x36, 0x5F, 0x8D), // blue
    Color32::from_rgb(0x6B, 0x4C, 0x8F), // violet
    Color32::from_rgb(0x8C, 0x3F, 0x5A), // rose
    Color32::from_rgb(0x3F, 0x66, 0x70), // teal
    Color32::from_rgb(0x72, 0x61, 0x1B), // olive
    Color32::from_rgb(0x5A, 0x5A, 0x6C), // graphite
];

/// Deterministic tint for a package's avatar (FNV-1a over the name, no allocation).
pub fn avatar_color(name: &str) -> Color32 {
    let h = name.bytes().fold(0x811C_9DC5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    AVATAR_TINTS[(h % AVATAR_TINTS.len() as u32) as usize]
}

/// The monogram letter: the first alphabetic character (so `7zip` is "Z" and `1password` is "P", never a lone digit);
/// `None` when the name has no letter at all (the avatar then shows a neutral package glyph).
pub fn initial(name: &str) -> Option<char> {
    name.chars().find(|c| c.is_alphabetic()).and_then(|c| c.to_uppercase().next())
}

/// (fill, letter) of an avatar on `p`: the deterministic tint is only a soft wash over the background, and the letter
/// is the same hue pulled towards the text colour so it stays readable (>= 4.5:1, tested) without a loud disc.
pub fn avatar_colors(p: &Palette, tint: Color32) -> (Color32, Color32) {
    (theme::mix(p.bg, tint, 0.30), theme::mix(tint, p.text, 0.55))
}

/// The package's favicon in a rounded square, or the letter avatar while there is none.
pub fn paint_pkg_icon(painter: &egui::Painter, center: egui::Pos2, radius: f32, name: &str, icon: Option<&egui::TextureHandle>) {
    match icon {
        Some(t) => {
            let r = egui::Rect::from_center_size(center, vec2(radius * 2.0, radius * 2.0));
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.add(egui::epaint::RectShape::filled(r, radius * 0.45, Color32::WHITE).with_texture(t.id(), uv));
        }
        None => paint_avatar(painter, center, radius, name),
    }
}

pub fn paint_avatar(painter: &egui::Painter, center: egui::Pos2, radius: f32, name: &str) {
    let p = theme::palette(painter.ctx().global_style().visuals.dark_mode);
    let letter = initial(name);
    // letterless names get the neutral graphite tint, not a hash-picked colour that suggests a meaning
    let tint = if letter.is_some() { avatar_color(name) } else { AVATAR_TINTS[7] };
    let (fill, ink) = avatar_colors(&p, tint);
    painter.circle_filled(center, radius, fill);
    match letter {
        Some(c) => {
            let mut buf = [0u8; 4];
            painter.text(center, Align2::CENTER_CENTER, &*c.encode_utf8(&mut buf), FontId::proportional(radius * 1.05), ink);
        }
        None => {
            let half = radius * 0.42;
            painter.rect_stroke(
                egui::Rect::from_center_size(center, egui::vec2(half * 2.0, half * 2.0)),
                CornerRadius::same((radius * 0.18) as u8),
                Stroke::new((radius * 0.1).max(1.2), ink),
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// Rounded search box with icon and clear button. Returns the new text when it changed.
pub fn search_field(ui: &mut Ui, text: &str, id: egui::Id) -> Option<String> {
    let p = theme::of(ui);
    let mut value = text.to_string();
    let mut cleared = false;
    let focused = ui.memory(|m| m.has_focus(id));
    egui::Frame::new()
        .fill(p.control)
        .stroke(Stroke::new(if focused { 2.0 } else { 1.0 }, if focused { p.accent } else { p.border }))
        .corner_radius(CornerRadius::same(theme::R_CONTROL))
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                icons::show(ui, Icon::Search, 16.0, p.weak);
                let clear_w = if value.is_empty() { 0.0 } else { 24.0 };
                let edit = egui::TextEdit::singleline(&mut value)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .hint_text(t("Cerca per nome o descrizione…", "Search by name or description…"))
                    .desired_width((ui.available_width() - clear_w - 8.0).max(60.0));
                let r = ui.add(edit);
                r.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, t("Cerca pacchetti", "Search packages")));
                if !value.is_empty() && icon_button(ui, Icon::Close, t("Cancella ricerca", "Clear search")).clicked() {
                    cleared = true;
                }
            });
        });
    if cleared {
        return Some(String::new());
    }
    (value != text).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_segmented_control_sits_at_the_end_of_a_right_to_left_row() {
        let ctx = egui::Context::default();
        let mut gap = f32::NAN;
        let mut o = ctx.run_ui(Default::default(), |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let right = ui.max_rect().right();
                    segmented(ui, &["a", "b"], 0);
                    gap = right - ui.min_rect().right();
                    let width = ui.min_rect().width();
                    assert!(width < 200.0, "takes only its own width: {width}");
                });
            });
        });
        o.textures_delta.clear();
        assert!(gap.abs() < 0.5, "{gap}");
    }

    #[test]
    fn ghost_drops_only_the_resting_box() {
        let mut s = egui::Style::default();
        let (hover, active) = (s.visuals.widgets.hovered, s.visuals.widgets.active);
        ghost(&mut s);
        assert_eq!(s.visuals.widgets.inactive.weak_bg_fill, Color32::TRANSPARENT);
        assert_eq!(s.visuals.widgets.inactive.bg_stroke, Stroke::NONE);
        assert_eq!(s.visuals.widgets.hovered.weak_bg_fill, hover.weak_bg_fill, "hover still answers");
        assert_eq!(s.visuals.widgets.active.weak_bg_fill, active.weak_bg_fill, "press still answers");
        ghost(&mut s); // applying it twice changes nothing
        assert_eq!(s.visuals.widgets.inactive.bg_stroke, Stroke::NONE);
    }

    #[test]
    fn danger_buttons_carry_the_warning_mark_once() {
        assert_eq!(shown_label("Disinstalla", Btn::Danger), "⚠ Disinstalla");
        assert_eq!(shown_label("Sure? Click again", Btn::DangerSolid), "⚠ Sure? Click again");
        assert_eq!(shown_label("⚠ Già marcato", Btn::Danger), "⚠ Già marcato", "never doubled");
        assert_eq!(shown_label("", Btn::Danger), "⚠ ");
        for kind in [Btn::Primary, Btn::Secondary, Btn::Ghost] {
            assert_eq!(shown_label("Avvia", kind), "Avvia", "{kind:?} stays plain");
            assert_eq!(shown_label("⚠ x", kind), "⚠ x");
        }
    }

    #[test]
    fn the_warning_mark_exists_in_the_bundled_fonts() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        for fam in [egui::FontFamily::Proportional, theme::medium()] {
            assert!(ctx.fonts_mut(|f| f.has_glyphs(&FontId::new(theme::T_BODY, fam.clone()), DANGER_MARK.trim())), "{fam:?}");
        }
    }

    #[test]
    fn avatar_tints_are_deterministic_limited_and_readable_with_white_text() {
        assert_eq!(avatar_color("wget"), avatar_color("wget"));
        for c in AVATAR_TINTS {
            assert!(theme::contrast(Color32::WHITE, c) >= 4.5, "{c:?}");
        }
        let used: std::collections::HashSet<_> = (0..2000).map(|n| avatar_color(&format!("pkg-{n}"))).collect();
        assert!(used.len() > 5 && used.len() <= 8, "{} tints", used.len());
    }

    #[test]
    fn the_monogram_is_always_a_letter_never_a_lone_digit_or_symbol() {
        assert_eq!(initial("wget"), Some('W'));
        assert_eq!(initial("7zip"), Some('Z'));
        assert_eq!(initial("1password"), Some('P'));
        assert_eq!(initial("@scope/x"), Some('S'));
        assert_eq!(initial("éclair"), Some('É'));
        assert_eq!(initial("ß-tool"), Some('S'));
        assert_eq!(initial("###"), None);
        assert_eq!(initial("123"), None);
        assert_eq!(initial("🍺"), None);
        assert_eq!(initial(""), None);
    }

    #[test]
    fn painting_an_avatar_never_panics_for_odd_names() {
        let ctx = egui::Context::default();
        let mut o = ctx.run_ui(egui::RawInput::default(), |ui| {
            for n in ["wget", "7zip", "###", "", "🍺", "éclair"] {
                paint_avatar(ui.painter(), egui::pos2(20.0, 20.0), 16.0, n);
            }
        });
        o.textures_delta.clear();
    }

    #[test]
    fn the_checkbox_square_is_visible_and_its_mark_readable_in_every_state() {
        use super::BoxState::*;
        use crate::ui::theme::{DARK, LIGHT, contrast, over};
        for p in [LIGHT, DARK] {
            for bg in [p.bar, p.bg, p.card, p.control] {
                let (_, outline, _) = checkbox_colors(&p, false, Normal);
                assert!(contrast(outline, bg) >= 3.0, "off outline on {bg:?}");
                let (fill, _, _) = checkbox_colors(&p, true, Normal);
                assert!(contrast(fill, bg) >= 3.0, "on fill on {bg:?}");
            }
            for st in [Normal, Hover, Pressed] {
                let (fill, _, mark) = checkbox_colors(&p, true, st);
                assert!(contrast(mark, fill) >= 4.5, "mark on {st:?}");
                let (fill, outline, _) = checkbox_colors(&p, false, st);
                // the neutral washes sit on the card surface; the outline must still read against them
                assert!(contrast(outline, over(p.card, fill)) >= 3.0, "off {st:?}");
            }
        }
    }

    fn click_checkbox(enabled: bool) -> (bool, bool, std::time::Duration) {
        let ctx = egui::Context::default();
        theme::install(&ctx, crate::app::ThemePref::Light);
        let (mut on, mut changed, mut delay) = (false, false, std::time::Duration::MAX);
        let at = egui::pos2(20.0, 20.0);
        let ev = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        for (i, events) in [vec![egui::Event::PointerMoved(at)], vec![ev(true)], vec![ev(false)], vec![], vec![], vec![]].into_iter().enumerate() {
            let raw = egui::RawInput {
                time: Some(i as f64 * 0.1),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 200.0))),
                events,
                ..Default::default()
            };
            let mut o = ctx.run_ui(raw, |ui| {
                ui.add_enabled_ui(enabled, |ui| changed |= checkbox(ui, &mut on, "Mostra anche le formule").changed());
            });
            o.textures_delta.clear();
            // only the last frame (no input left) says whether anything keeps repainting
            delay = o.viewport_output.values().map(|v| v.repaint_delay).min().unwrap_or(delay);
        }
        (on, changed, delay)
    }

    #[test]
    fn the_checkbox_toggles_on_click_only_when_enabled_and_never_animates() {
        let (on, changed, delay) = click_checkbox(true);
        assert!(on && changed);
        assert!(delay > std::time::Duration::from_secs(1), "{delay:?}");
        let (on, changed, _) = click_checkbox(false);
        assert!(!on && !changed);
    }

    #[test]
    fn avatars_are_a_soft_wash_with_a_readable_letter_in_both_themes() {
        use crate::ui::theme::{DARK, LIGHT, contrast};
        for p in [LIGHT, DARK] {
            for t in AVATAR_TINTS {
                let (fill, ink) = avatar_colors(&p, t);
                assert!(contrast(ink, fill) >= 4.5, "letter on {fill:?}");
                assert!(contrast(fill, p.bg) >= 1.1, "the disc must still be seen on {:?}", p.bg);
                assert!(contrast(ink, theme::mix(p.bg, p.text, 0.09)) >= 3.0, "letter on a selected row");
            }
        }
    }
}
