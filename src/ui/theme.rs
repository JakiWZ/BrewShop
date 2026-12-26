//! Design system: colour tokens (light/dark), spacing, radii and the egui style built from them.
use crate::app::ThemePref;
use eframe::egui::{self, Color32, FontFamily, FontId, TextStyle, Theme};

#[derive(Clone, Copy)]
pub struct Palette {
    /// Depth scale, lowest to highest: `bar` (the base layer) < `bg` (page) < `card` < `control`.
    pub bar: Color32,
    pub bg: Color32,
    pub card: Color32,
    pub control: Color32,
    /// Outline of controls and cards; `separator` is the softer hairline inside them.
    pub border: Color32,
    pub separator: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    /// Name of a favourite package.
    pub fav: Color32,
    pub danger: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const LIGHT: Palette = Palette {
    bar: rgb(0xED, 0xEF, 0xF3),
    bg: rgb(0xFF, 0xFF, 0xFF),
    card: rgb(0xF6, 0xF7, 0xFA),
    control: rgb(0xEE, 0xF0, 0xF4),
    border: rgb(0xD5, 0xD8, 0xE0),
    separator: rgb(0xE6, 0xE8, 0xED),
    text: rgb(0x1C, 0x1D, 0x21),
    weak: rgb(0x62, 0x64, 0x6C),
    accent: rgb(0x0A, 0x60, 0xDB),
    success: rgb(0x1B, 0x7B, 0x31),
    warning: rgb(0x9A, 0x5B, 0x00),
    fav: rgb(0x80, 0x5E, 0x00),
    danger: rgb(0xC4, 0x12, 0x2B),
};

pub const DARK: Palette = Palette {
    bar: rgb(0x1A, 0x1B, 0x1F),
    bg: rgb(0x21, 0x22, 0x26),
    card: rgb(0x28, 0x2A, 0x2F),
    control: rgb(0x2E, 0x30, 0x38),
    border: rgb(0x3C, 0x3E, 0x47),
    separator: rgb(0x2E, 0x30, 0x36),
    text: rgb(0xF1, 0xF2, 0xF6),
    weak: rgb(0xA3, 0xA6, 0xB0),
    accent: rgb(0x4C, 0x9A, 0xFF),
    success: rgb(0x4C, 0xD9, 0x6B),
    warning: rgb(0xFF, 0xB3, 0x40),
    fav: rgb(0xFF, 0xD4, 0x3B),
    danger: rgb(0xFF, 0x6B, 0x62),
};

// type scale (points): three sizes only, weight and colour do the rest
pub const T_TITLE: f32 = 22.0; // page titles and the name in a detail header
pub const T_BODY: f32 = 15.0; // body, controls, names, section titles
pub const T_SECONDARY: f32 = 13.0; // descriptions, hints, badges

// spacing scale
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
// radii
pub const R_CONTROL: u8 = 10;
pub const R_CARD: u8 = 14;
pub const R_PILL: u8 = 99;
// sizes
pub const CONTROL_H: f32 = 34.0;
pub const ROW_H: f32 = 56.0;
/// Height of the native titlebar strip (macOS draws the traffic lights there; it is also where the window is dragged).
/// Nothing clickable may sit in it, so page content starts below `TITLEBAR_H + S2`.
pub const TITLEBAR_H: f32 = 28.0;

/// macOS accent colour choice (`AppleAccentColor`), read once at start-up by `main`; unset = the blue above.
static SYSTEM_ACCENT: std::sync::OnceLock<Option<i32>> = std::sync::OnceLock::new();

pub fn set_system_accent(code: Option<i32>) {
    let _ = SYSTEM_ACCENT.set(code);
}

/// (light, dark) accent for each macOS accent choice; every pair reads as text on the app's surfaces (>= 4.5:1, tested).
/// Multicolor (the macOS default, no value stored) and any unknown code keep the blue.
fn accent_for(code: i32) -> Option<(Color32, Color32)> {
    Some(match code {
        -1 => (rgb(0x5F, 0x63, 0x68), rgb(0xA6, 0xA6, 0xAD)), // graphite
        0 => (rgb(0xC0, 0x27, 0x1D), rgb(0xFF, 0x6B, 0x62)),  // red
        1 => (rgb(0xAB, 0x4E, 0x00), rgb(0xFF, 0x9F, 0x43)),  // orange
        2 => (rgb(0x8A, 0x65, 0x00), rgb(0xF0, 0xC9, 0x3B)),  // yellow
        3 => (rgb(0x1B, 0x7B, 0x31), rgb(0x4C, 0xD9, 0x6B)),  // green
        4 => (LIGHT.accent, DARK.accent),                     // blue
        5 => (rgb(0x8E, 0x3F, 0xC4), rgb(0xBF, 0x7B, 0xF2)),  // purple
        6 => (rgb(0xC2, 0x18, 0x5B), rgb(0xFF, 0x6F, 0xA3)),  // pink
        _ => return None,
    })
}

pub fn palette(dark: bool) -> Palette {
    let mut p = if dark { DARK } else { LIGHT };
    if let Some(c) = SYSTEM_ACCENT.get().copied().flatten().and_then(accent_for) {
        p.accent = if dark { c.1 } else { c.0 };
    }
    p
}

pub fn of(ui: &egui::Ui) -> Palette {
    palette(ui.visuals().dark_mode)
}

/// Text colour on the accent fill: white or near-black, whichever reads better.
pub fn on_accent(p: &Palette) -> Color32 {
    let dark = rgb(0x0B, 0x0B, 0x0D);
    if contrast(Color32::WHITE, p.accent) >= contrast(dark, p.accent) { Color32::WHITE } else { dark }
}

/// Opaque blend of `a` towards `b` by `t` (0..=1).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// The opaque colour you see when the translucent `c` (from `tint`) is painted over `base`.
#[cfg(test)]
pub fn over(base: Color32, c: Color32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    mix(base, Color32::from_rgb(r, g, b), a as f32 / 255.0)
}

pub fn tint(c: Color32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (alpha * 255.0) as u8)
}

fn luminance(c: Color32) -> f64 {
    let f = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
}

/// WCAG contrast ratio between two opaque colours.
pub fn contrast(a: Color32, b: Color32) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn visuals(p: Palette, dark: bool) -> egui::Visuals {
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.bg;
    v.extreme_bg_color = p.control;
    v.faint_bg_color = p.card;
    v.code_bg_color = p.card;
    v.hyperlink_color = p.text;
    v.warn_fg_color = p.warning;
    v.error_fg_color = p.danger;
    v.selection.bg_fill = tint(p.accent, 0.25);
    v.selection.stroke = egui::Stroke::new(1.5, p.accent);
    let r = egui::CornerRadius::same(R_CONTROL);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.bg;
    w.noninteractive.bg_stroke = egui::Stroke::new(1.0, p.separator);
    w.noninteractive.fg_stroke = egui::Stroke::new(1.0, p.text);
    w.inactive.bg_fill = p.control;
    w.inactive.weak_bg_fill = p.control;
    w.inactive.bg_stroke = egui::Stroke::new(1.0, p.border);
    w.inactive.fg_stroke = egui::Stroke::new(1.0, p.text);
    // hover is neutral; the accent is kept for pressed, selection and focus
    w.hovered.bg_fill = tint(p.text, 0.07);
    w.hovered.weak_bg_fill = tint(p.text, 0.07);
    w.hovered.bg_stroke = egui::Stroke::new(1.0, p.weak);
    w.hovered.fg_stroke = egui::Stroke::new(1.5, p.text);
    w.active.bg_fill = tint(p.accent, 0.20);
    w.active.weak_bg_fill = tint(p.accent, 0.20);
    w.active.bg_stroke = egui::Stroke::new(1.0, p.accent);
    w.active.fg_stroke = egui::Stroke::new(1.5, p.text);
    w.open.bg_fill = p.control;
    for s in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        s.corner_radius = r;
    }
    v
}

/// Family for titles, names and section headings. egui's `strong()` only brightens colour, so weight needs its own font.
pub fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}

/// Heavy family for the names on the category labels.
pub fn display() -> FontFamily {
    FontFamily::Name("display".into())
}

/// Bricolage Grotesque (OFL, assets/fonts), one variable file at three weights, in front of Inter and egui's
/// defaults, which stay as fallback for emoji and symbols.
pub fn fonts() -> egui::FontDefinitions {
    const BYTES: &[u8] = include_bytes!("../../assets/fonts/BricolageGrotesque.ttf");
    let mut f = egui::FontDefinitions::default();
    // Inter stays behind it for the symbols it lacks (⚠, the chevrons)
    f.font_data.insert("inter".into(), egui::FontData::from_static(include_bytes!("../../assets/fonts/Inter-Regular.ttf")).into());
    let mut fallback = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fallback.insert(0, "inter".to_string());
    for (name, family, weight, size) in
        [("text", FontFamily::Proportional, 400.0, 14.0), ("medium", medium(), 650.0, 14.0), ("display", display(), 800.0, 24.0)]
    {
        let coords = egui::epaint::text::VariationCoords::new([(b"wght", weight), (b"opsz", size)]);
        let data = egui::FontData::from_static(BYTES).tweak(egui::FontTweak { coords, ..Default::default() });
        f.font_data.insert(name.into(), data.into());
        f.families.insert(family, std::iter::once(name.to_string()).chain(fallback.clone()).collect());
    }
    f
}

/// Installs fonts sizes, spacing and both colour schemes; `pref` picks light, dark or the system's.
pub fn install(ctx: &egui::Context, pref: ThemePref) {
    ctx.set_fonts(fonts());
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(S2, S2);
        s.spacing.button_padding = egui::vec2(S3, 6.0);
        s.spacing.interact_size.y = CONTROL_H;
        s.spacing.scroll.bar_width = 8.0;
        s.text_styles = [
            (TextStyle::Heading, FontId::new(T_TITLE, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(T_BODY, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(T_BODY, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(T_SECONDARY, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(T_SECONDARY, FontFamily::Monospace)),
        ]
        .into();
    });
    ctx.set_visuals_of(Theme::Light, visuals(palette(false), false));
    ctx.set_visuals_of(Theme::Dark, visuals(palette(true), true));
    set_pref(ctx, pref);
}

pub fn set_pref(ctx: &egui::Context, pref: ThemePref) {
    ctx.set_theme(match pref {
        ThemePref::System => egui::ThemePreference::System,
        ThemePref::Light => egui::ThemePreference::Light,
        ThemePref::Dark => egui::ThemePreference::Dark,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surfaces(p: &Palette) -> [(&'static str, Color32); 4] {
        [("bar", p.bar), ("bg", p.bg), ("card", p.card), ("control", p.control)]
    }

    #[test]
    fn text_colours_have_enough_contrast_on_every_surface() {
        for (name, p) in [("light", LIGHT), ("dark", DARK)] {
            for (bg_name, bg) in surfaces(&p) {
                for (fg_name, fg) in [
                    ("text", p.text),
                    ("weak", p.weak),
                    ("accent", p.accent),
                    ("success", p.success),
                    ("warning", p.warning),
                    ("fav", p.fav),
                    ("danger", p.danger),
                ] {
                    let c = contrast(fg, bg);
                    assert!(c >= 4.5, "{name}: {fg_name} on {bg_name} = {c:.2}");
                }
            }
        }
    }

    #[test]
    fn accent_and_borders_are_visible_enough_as_interface_parts() {
        for p in [LIGHT, DARK] {
            for (_, bg) in surfaces(&p) {
                assert!(contrast(p.accent, bg) >= 3.0, "focus ring / selection bar");
                assert!(contrast(p.weak, bg) >= 3.0, "hovered control outline");
            }
        }
    }

    #[test]
    fn label_text_stays_readable_on_every_interactive_wash() {
        for p in [LIGHT, DARK] {
            for (_, bg) in surfaces(&p) {
                for wash in [(p.accent, 0.12), (p.accent, 0.16), (p.accent, 0.22), (p.text, 0.07)] {
                    let fill = mix(bg, wash.0, wash.1);
                    assert!(contrast(p.text, fill) >= 4.5, "text on {fill:?}");
                    assert!(contrast(p.weak, fill) >= 3.0, "secondary text on {fill:?}");
                }
            }
        }
    }

    #[test]
    fn the_depth_scale_is_distinguishable_and_never_repeats_a_value() {
        for p in [LIGHT, DARK] {
            let s = surfaces(&p);
            for (i, (a, ca)) in s.iter().enumerate() {
                for (b, cb) in &s[i + 1..] {
                    assert_ne!(ca, cb, "{a} and {b} are the same colour");
                }
            }
            // the page sits one step above the top bar, cards and controls one step above the page
            assert!(contrast(p.bg, p.bar) >= 1.03, "page vs top bar");
            assert!(contrast(p.card, p.bg) >= 1.03, "card vs page");
            for (name, c) in s {
                assert!(contrast(p.border, c) >= 1.2, "border on {name}");
            }
            for c in [p.bg, p.card] {
                let sep = contrast(p.separator, c);
                assert!((1.08..contrast(p.border, c)).contains(&sep), "separator on {c:?}: {sep:.2}");
            }
        }
    }

    fn width(ctx: &egui::Context, text: &str, family: FontFamily) -> f32 {
        ctx.fonts_mut(|f| f.layout_no_wrap(text.into(), FontId::new(T_BODY, family), Color32::WHITE).size().x)
    }

    fn fonts_ctx() -> egui::Context {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts());
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear(); // fonts load on the first frame
        ctx
    }

    #[test]
    fn bricolage_leads_every_family_and_keeps_egui_fallbacks() {
        let f = fonts();
        let prop = &f.families[&FontFamily::Proportional];
        for (family, lead) in [(FontFamily::Proportional, "text"), (medium(), "medium"), (display(), "display")] {
            let names = &f.families[&family];
            assert_eq!(names[0], lead);
            assert!(names.len() > 1 && names[1..] == prop[1..], "same fallbacks: {names:?}");
            assert!(names.iter().all(|n| f.font_data.contains_key(n)), "every family entry has its data");
        }
    }

    #[test]
    fn medium_is_really_heavier_than_regular() {
        let ctx = fonts_ctx();
        for text in ["tailscale", "Impostazioni", "Zona pericolosa"] {
            let (r, s) = (width(&ctx, text, FontFamily::Proportional), width(&ctx, text, medium()));
            assert!(s > r, "{text}: medium {s} vs regular {r}");
        }
    }

    #[test]
    fn accents_emoji_and_odd_input_still_lay_out() {
        let ctx = fonts_ctx();
        for text in ["È già aggiornato", "🍺 brew", "  spazi  ", "", &"x".repeat(5000), "名前"] {
            for fam in [FontFamily::Proportional, medium()] {
                let g = ctx.fonts_mut(|f| f.layout_no_wrap(text.into(), FontId::new(T_BODY, fam), Color32::WHITE));
                assert!(g.size().x.is_finite(), "{text:?}");
            }
        }
        // an accented capital lays out too
        assert!(width(&ctx, "È", FontFamily::Proportional) > 0.0);
    }

    #[test]
    fn links_never_take_the_accent_whatever_the_system_colour() {
        for code in -1..=6 {
            let (l, d) = accent_for(code).expect("known accent");
            for (base, accent, dark) in [(LIGHT, l, false), (DARK, d, true)] {
                let p = Palette { accent, ..base };
                assert_eq!(visuals(p, dark).hyperlink_color, p.text, "accent {code}");
            }
        }
    }

    #[test]
    fn primary_button_text_is_readable_in_every_state() {
        for p in [LIGHT, DARK] {
            for t in [0.0, 0.12, 0.24] {
                assert!(contrast(on_accent(&p), mix(p.accent, p.text, t)) >= 4.5, "state {t}");
            }
        }
    }

    #[test]
    fn text_on_the_accent_fill_is_readable() {
        for p in [LIGHT, DARK] {
            assert!(contrast(on_accent(&p), p.accent) >= 4.5);
        }
    }

    #[test]
    fn every_system_accent_works_as_text_fill_and_outline_in_both_themes() {
        for code in -1..=6 {
            let (l, d) = accent_for(code).expect("known accent");
            for (name, base, accent) in [("light", LIGHT, l), ("dark", DARK, d)] {
                let p = Palette { accent, ..base };
                for (_, bg) in surfaces(&p) {
                    assert!(contrast(accent, bg) >= 4.5, "{name} accent {code} as text on {bg:?}");
                }
                assert!(contrast(on_accent(&p), accent) >= 4.5, "{name} accent {code}: label on its fill");
            }
        }
        assert!(accent_for(7).is_none() && accent_for(99).is_none());
    }
}
