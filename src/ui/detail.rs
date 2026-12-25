use super::icons::Icon;
use super::risk_label;
use super::theme::{self, Palette};
use super::widgets::{self, Btn};
use crate::app::{App, Intent};
use crate::catalog::Pkg;
use crate::i18n::t;
use eframe::egui::{self, Align, Layout, RichText, Sense, vec2};

/// Panel widths (the panel itself, not the window) at which the layout changes.
const INLINE_ACTION_W: f32 = 440.0;
const TWO_COLUMN_W: f32 = 560.0;
/// Room kept on the right of the header for a single inline action button ("Sblocca aggiornamenti" is the widest).
const ACTION_RESERVE: f32 = 190.0;

/// How many main-action buttons the package has right now (the same rule as before: Installa, Aggiorna, Blocca/Sblocca).
fn action_count(pkg: &Pkg, installed: bool, outdated: bool) -> usize {
    if !installed { 1 } else { outdated as usize + (!pkg.cask) as usize }
}

/// The main actions; every button pushes exactly the Intent it always did.
fn actions(ui: &mut egui::Ui, app: &App, pkg: &Pkg, installed: bool, outdated: bool, out: &mut Vec<Intent>) {
    ui.add_enabled_ui(!app.busy, |ui| {
        if !installed {
            let r = ui.add_enabled_ui(!app.offline() && !pkg.disabled, |ui| widgets::button(ui, t("Installa", "Install"), Btn::Primary)).inner;
            let why = if pkg.disabled {
                t("Disabilitato da Homebrew: non si può installare", "Disabled by Homebrew: it cannot be installed")
            } else {
                super::offline_tip()
            };
            if r.on_disabled_hover_text(why).clicked() {
                out.push(Intent::Action("install"));
            }
            if !pkg.homepage.is_empty() {
                ui.menu_button("…", |ui| {
                    if ui.button(t("Apri sito web", "Open website")).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&pkg.homepage));
                        ui.close();
                    }
                });
            }
        } else {
            let missing = app.missing.contains(&App::key(pkg));
            if outdated
                && ui
                    .add_enabled_ui(!app.offline() && !missing, |ui| widgets::button(ui, t("Aggiorna", "Update"), Btn::Primary))
                    .inner
                    .on_disabled_hover_text(if missing { App::missing_reason() } else { super::offline_tip() })
                    .clicked()
            {
                out.push(Intent::Action("upgrade"));
            }
            if !pkg.cask {
                let pinned = app.pinned.contains(&pkg.name);
                if widgets::button(
                    ui,
                    if pinned { t("Sblocca aggiornamenti", "Unpin updates") } else { t("Blocca aggiornamenti", "Pin (block updates)") },
                    Btn::Secondary,
                )
                .clicked()
                {
                    out.push(Intent::Action(if pinned { "unpin" } else { "pin" }));
                }
            }
            ui.menu_button("…", |ui| {
                let again = ui
                    .add_enabled(!app.offline(), egui::Button::new(t("Reinstalla", "Reinstall")))
                    .on_hover_text(t("Scarica e installa di nuovo la versione attuale", "Downloads and installs the current version again"));
                if again.on_disabled_hover_text(super::offline_tip()).clicked() {
                    out.push(Intent::Action("reinstall"));
                    ui.close();
                }
                if !pkg.homepage.is_empty() && ui.button(t("Apri sito web", "Open website")).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&pkg.homepage));
                    ui.close();
                }
            });
        }
    });
}

/// Details of the selected package and the actions that apply to it. Uninstall and zap keep their two-step confirmation.
pub fn show(ui: &mut egui::Ui, app: &App, out: &mut Vec<Intent>) {
    let p = theme::of(ui);
    let Some(pkg) = app.selected_pkg() else {
        widgets::empty_state(
            ui,
            Icon::Package,
            t("Seleziona un pacchetto", "Select a package"),
            t("Descrizione, dipendenze e azioni compaiono qui.", "Description, dependencies and actions appear here."),
        );
        return;
    };
    let k = App::key(pkg);
    let (installed, outdated) = (app.installed.contains(&k), app.outdated.contains(&k));
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let panel_w = ui.available_width();
        let n = action_count(pkg, installed, outdated);
        // one button fits beside the header when the panel itself is wide enough; otherwise the actions get their own row
        let inline = n == 1 && panel_w >= INLINE_ACTION_W;
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
            widgets::paint_pkg_icon(ui.painter(), rect.center(), 26.0, &pkg.name, app.icon(pkg));
            let left_w = (panel_w - 52.0 - ui.spacing().item_spacing.x * 2.0 - 36.0 - if inline { ACTION_RESERVE } else { 0.0 }).max(120.0);
            ui.allocate_ui(vec2(left_w, 0.0), |ui| {
                ui.vertical(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&pkg.name).size(theme::T_TITLE).strong().family(crate::ui::theme::medium()).color(if app.favorites.contains(&k) {
                                p.fav
                            } else {
                                p.text
                            }),
                        )
                        .wrap(),
                    );
                    ui.horizontal_wrapped(|ui| {
                        widgets::pill(ui, if pkg.cask { "App" } else { t("Strumento", "Tool") }, p.weak);
                        if app.missing.contains(&k) {
                            widgets::pill(ui, t("App non trovata", "App not found"), p.warning).on_hover_text(App::missing_reason());
                        } else if outdated {
                            widgets::pill(ui, t("Aggiornabile", "Update available"), p.warning);
                        } else if installed {
                            widgets::pill(ui, t("Installato", "Installed"), p.success);
                        }
                        if !pkg.cask && app.pinned.contains(&pkg.name) {
                            widgets::pill(ui, t("Bloccato", "Pinned"), p.weak);
                        }
                        if pkg.disabled {
                            widgets::pill(ui, t("Disabilitato", "Disabled"), p.danger)
                                .on_hover_text(t("Homebrew non lo installa più.", "Homebrew no longer installs it."));
                        } else if pkg.deprecated {
                            widgets::pill(ui, t("Deprecato", "Deprecated"), p.warning).on_hover_text(t(
                                "Homebrew prevede di rimuoverlo: valuta un'alternativa.",
                                "Homebrew plans to remove it: consider an alternative.",
                            ));
                        }
                        if !pkg.version.is_empty() {
                            ui.label(RichText::new(format!("v{}", pkg.version)).size(theme::T_SECONDARY).color(p.weak));
                        }
                    });
                });
            });
            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                if inline {
                    actions(ui, app, pkg, installed, outdated, out);
                }
                let fav = app.favorites.contains(&k);
                let (icon, tip) = if fav {
                    (Icon::StarFilled, t("Rimuovi dai preferiti", "Remove from favourites"))
                } else {
                    (Icon::Star, t("Aggiungi ai preferiti", "Add to favourites"))
                };
                if widgets::icon_button(ui, icon, tip).clicked() {
                    out.push(Intent::ToggleFavorite(app.selected.unwrap_or_default()));
                }
            });
        });
        if !inline && n > 0 {
            ui.add_space(theme::S2);
            ui.horizontal_wrapped(|ui| actions(ui, app, pkg, installed, outdated, out));
        }
        ui.add_space(theme::S3);
        risk_card(ui, &app.risks(pkg), &p);
        if pkg.unverified && !pkg.disabled {
            unverified_note(ui, &p);
        }
        if panel_w >= TWO_COLUMN_W {
            ui.columns(2, |cols| {
                info_card(&mut cols[0], pkg, &p);
                about_cards(&mut cols[1], pkg, &p);
                if !pkg.deps.is_empty() {
                    cols[1].add_space(theme::S3);
                    deps_card(&mut cols[1], app, pkg, &p, out);
                }
            });
        } else {
            info_card(ui, pkg, &p);
            ui.add_space(theme::S3);
            about_cards(ui, pkg, &p);
            if !pkg.deps.is_empty() {
                ui.add_space(theme::S3);
                deps_card(ui, app, pkg, &p, out);
            }
        }
        if let Some(users) = app.uses.as_ref().filter(|u| u.0 == pkg.name).map(|u| &u.1) {
            ui.add_space(theme::S3);
            if users.is_empty() {
                ui.label(RichText::new(t("Nessun pacchetto installato lo usa.", "No installed package uses it.")).color(p.weak));
            } else {
                widgets::banner(ui, crate::catalog::Level::Warn, t("Usato da altri pacchetti", "Used by other packages"), Some(&users.join(", ")), &[]);
            }
        }
        if installed {
            ui.add_space(theme::S4);
            let armed = app.confirm.as_ref().is_some_and(|c| c.0 == k);
            danger_frame(&p, armed).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_enabled_ui(!app.busy, |ui| danger_zone(ui, app, pkg.cask, &k, out));
            });
        }
    });
}

/// At rest the danger zone is one red line of text, never the loudest thing on the page;
/// the red-edged card appears only while a removal waits for its second click. Same margins, so nothing jumps.
fn danger_frame(p: &Palette, armed: bool) -> egui::Frame {
    let (fill, stroke) = if armed {
        (theme::tint(p.danger, 0.05), egui::Stroke::new(1.0, theme::tint(p.danger, 0.30)))
    } else {
        (egui::Color32::TRANSPARENT, egui::Stroke::NONE)
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(egui::CornerRadius::same(theme::R_CARD))
        .inner_margin(egui::Margin::symmetric(theme::S3 as i8, theme::S2 as i8))
}

/// One label/value line of the information card.
fn info_row(ui: &mut egui::Ui, p: &Palette, first: bool, label: &str, value: impl FnOnce(&mut egui::Ui)) {
    if !first {
        ui.add(egui::Separator::default().spacing(theme::S2));
    }
    ui.horizontal_wrapped(|ui| {
        ui.allocate_ui_with_layout(vec2(84.0, 18.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(84.0);
            ui.label(RichText::new(label).size(theme::T_SECONDARY).color(p.weak));
        });
        value(ui);
    });
}

/// Version, type and website: only what the catalogue really has (a missing field is left out, never replaced by a dash).
fn info_card(ui: &mut egui::Ui, pkg: &Pkg, p: &Palette) {
    widgets::card(ui, |ui| {
        ui.label(RichText::new(t("Informazioni", "About")).size(theme::T_BODY).strong().family(crate::ui::theme::medium()));
        ui.add_space(theme::S2);
        let mut first = true;
        if !pkg.version.is_empty() {
            info_row(ui, p, first, t("Versione", "Version"), |ui| {
                ui.label(pkg.version.as_str());
            });
            first = false;
        }
        info_row(ui, p, first, t("Tipo", "Type"), |ui| {
            ui.label(if pkg.cask { "App" } else { t("Strumento", "Tool") });
        });
        if !pkg.license.is_empty() {
            info_row(ui, p, false, t("Licenza", "License"), |ui| {
                ui.label(pkg.license.as_str());
            });
        }
        if !pkg.homepage.is_empty() {
            info_row(ui, p, false, t("Sito web", "Website"), |ui| {
                // underlined text, not accent: with a red system accent a coloured link reads as an error
                ui.add(egui::Hyperlink::from_label_and_url(
                    RichText::new(pkg.homepage.trim_start_matches("https://").trim_end_matches('/')).underline(),
                    &pkg.homepage,
                ));
            });
        }
    });
}

/// Why the package is flagged, said before the download.
fn risk_card(ui: &mut egui::Ui, risks: &[crate::catalog::Risk], p: &Palette) {
    let Some((text, color)) = risk_label(risks, p) else { return };
    widgets::card(ui, |ui| {
        ui.label(RichText::new(text).size(theme::T_BODY).strong().family(crate::ui::theme::medium()).color(color));
        ui.add_space(theme::S1);
        for r in risks {
            ui.label(RichText::new(r.describe()).size(theme::T_SECONDARY));
        }
        ui.label(
            RichText::new(t("Per scaricarlo ti verrà chiesta la password di amministratore.", "Downloading it asks for the administrator password."))
                .size(theme::T_SECONDARY)
                .color(p.weak),
        );
    });
    ui.add_space(theme::S3);
}

/// Not a warning: the publisher replaces the file at the same address, so brew has nothing to compare.
fn unverified_note(ui: &mut egui::Ui, p: &Palette) {
    let text = t("Download non verificabile: Homebrew non ha un checksum per questo file.", "Unverifiable download: Homebrew has no checksum for this file.");
    ui.label(RichText::new(text).size(theme::T_SECONDARY).color(p.weak));
    ui.add_space(theme::S3);
}

/// Description and Homebrew's caveats (the website is in the info card).
fn about_cards(ui: &mut egui::Ui, pkg: &Pkg, p: &Palette) {
    if !pkg.desc.is_empty() {
        widgets::card(ui, |ui| {
            ui.label(RichText::new(t("Descrizione", "Description")).size(theme::T_BODY).strong().family(crate::ui::theme::medium()));
            ui.add_space(theme::S1);
            ui.label(RichText::new(&pkg.desc).size(theme::T_SECONDARY).color(p.weak));
        });
    }
    if !pkg.caveats.is_empty() {
        ui.add_space(theme::S3);
        widgets::card(ui, |ui| {
            ui.label(RichText::new(t("Note di Homebrew", "Notes from Homebrew")).size(theme::T_BODY).strong().family(crate::ui::theme::medium()));
            ui.add_space(theme::S1);
            // Homebrew writes these in English, for whoever installs the package: shown as they are
            ui.add(egui::Label::new(RichText::new(&pkg.caveats).size(theme::T_SECONDARY).color(p.weak)).selectable(true));
        });
    }
}

/// Dependencies as chips; a known formula selects it on click (same Intent as before).
fn deps_card(ui: &mut egui::Ui, app: &App, pkg: &Pkg, p: &Palette, out: &mut Vec<Intent>) {
    widgets::card(ui, |ui| {
        ui.label(
            RichText::new(crate::tf!("Dipendenze ({})", "Dependencies ({})", pkg.deps.len())).size(theme::T_BODY).strong().family(crate::ui::theme::medium()),
        );
        ui.add_space(theme::S2);
        ui.horizontal_wrapped(|ui| {
            for d in &pkg.deps {
                let known = app.catalog.iter().any(|c| !c.cask && &c.name == d);
                if known {
                    if widgets::chip(ui, d, false).clicked() {
                        out.push(Intent::SelectDep(d.clone()));
                    }
                } else {
                    ui.label(RichText::new(d).color(p.weak));
                }
            }
        });
    });
}

fn danger_zone(ui: &mut egui::Ui, app: &App, cask: bool, k: &crate::brew::Key, out: &mut Vec<Intent>) {
    let p = theme::of(ui);
    let armed = |zap: bool| app.confirm.as_ref() == Some(&(k.clone(), zap));
    let any_armed = armed(false) || armed(true);
    // closed until opened, but always listed in red; it stays open while a confirmation is pending
    let header = egui::CollapsingHeader::new(
        RichText::new(format!("{}{}", widgets::DANGER_MARK, t("Zona pericolosa", "Danger zone"))).strong().family(crate::ui::theme::medium()).color(p.danger),
    )
    .id_salt(("danger", &k.1))
    .default_open(false);
    let header = if any_armed { header.open(Some(true)) } else { header };
    header.show(ui, |ui| {
        ui.label(
            RichText::new(t(
                "Queste azioni rimuovono il pacchetto. Richiedono una seconda conferma.",
                "These actions remove the package. They need a second confirmation.",
            ))
            .size(theme::T_SECONDARY)
            .color(p.weak),
        );
        if let Some(s) = app.loaded_service(k) {
            ui.label(
                RichText::new(crate::tf!(
                    "Il servizio {} è attivo: Disinstalla lo ferma prima di rimuovere lo strumento.",
                    "The {} service is running: Uninstall stops it before removing the tool.",
                    s.0
                ))
                .size(theme::T_SECONDARY)
                .color(p.warning),
            );
        }
        let blocked = app.fda_blocks(cask);
        if blocked {
            ui.label(RichText::new(App::fda_reason()).size(theme::T_SECONDARY).color(p.warning));
        }
        ui.add_space(theme::S1);
        ui.add_enabled_ui(!blocked, |ui| danger_buttons(ui, cask, k, armed(false), armed(true), out));
    });
    if any_armed {
        ui.scroll_to_cursor(None); // the pending confirmation must never sit below the fold
    }
}

/// A confirming click, not the end of a double or triple click: the confirm button appears under the pointer
/// that has just armed it.
fn confirmed(r: &egui::Response) -> bool {
    r.clicked() && !r.double_clicked() && !r.triple_clicked()
}

fn danger_buttons(ui: &mut egui::Ui, cask: bool, k: &crate::brew::Key, armed: bool, armed_zap: bool, out: &mut Vec<Intent>) {
    ui.horizontal_wrapped(|ui| {
        if armed {
            if confirmed(&widgets::button(ui, t("Confermi? Clicca di nuovo", "Sure? Click again"), Btn::DangerSolid)) {
                out.push(Intent::Action("uninstall"));
            }
            if widgets::button(ui, t("Annulla", "Cancel"), Btn::Ghost).clicked() {
                out.push(Intent::Disarm);
            }
        } else if widgets::button(ui, t("Disinstalla", "Uninstall"), Btn::Danger).clicked() {
            out.push(Intent::Arm(k.clone(), false));
        }
    });
    if cask {
        ui.horizontal_wrapped(|ui| {
            // --zap also deletes the app's preferences and data: irreversible, so it has its own confirmation
            if armed_zap {
                if confirmed(&widgets::button(ui, t("Sicuro? Sposta anche i dati nel Cestino", "Sure? Move the data to the Trash too"), Btn::DangerSolid)) {
                    out.push(Intent::Action("zap"));
                }
                if widgets::button(ui, t("Annulla", "Cancel"), Btn::Ghost).clicked() {
                    out.push(Intent::Disarm);
                }
            } else if widgets::button(ui, t("Disinstalla e sposta i dati nel Cestino", "Uninstall and move data to the Trash"), Btn::Danger).clicked() {
                out.push(Intent::Arm(k.clone(), true));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{DARK, LIGHT, contrast, over};

    /// Clicks on the first removal button at these times (s) and returns what the danger zone asked for,
    /// arming it as `App::apply` would.
    fn click_removal(cask: bool, zap: bool, times: &[f64]) -> Vec<&'static str> {
        let ctx = egui::Context::default();
        theme::install(&ctx, crate::app::ThemePref::Light);
        let k = (cask, "firefox".to_string());
        let (mut armed, mut armed_zap, mut done) = (false, false, vec![]);
        // a cask's zap row is under the uninstall row
        let at = egui::pos2(20.0, if zap { 48.0 } else { 12.0 });
        let ev = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let mut frames = vec![(0.0, vec![egui::Event::PointerMoved(at)])];
        for &t in times {
            frames.extend([(t, vec![ev(true)]), (t + 0.02, vec![ev(false)])]);
        }
        for (time, events) in frames {
            let raw = egui::RawInput {
                time: Some(time),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 200.0))),
                events,
                ..Default::default()
            };
            let mut out = vec![];
            let mut o = ctx.run_ui(raw, |ui| danger_buttons(ui, cask, &k, armed, armed_zap, &mut out));
            o.textures_delta.clear();
            for i in out {
                match i {
                    Intent::Arm(_, z) => (armed, armed_zap) = (!z, z),
                    Intent::Action(v) => done.push(v),
                    _ => {}
                }
            }
        }
        done
    }

    /// A double click on "Disinstalla" must not also press "Confermi?", which appears under the pointer.
    #[test]
    fn a_double_click_arms_a_removal_but_does_not_confirm_it() {
        for (cask, zap, verb) in [(false, false, "uninstall"), (true, false, "uninstall"), (true, true, "zap")] {
            assert_eq!(click_removal(cask, zap, &[0.5, 1.5]), [verb], "two separate clicks still remove: {cask} {zap}");
            assert!(click_removal(cask, zap, &[0.5, 0.65]).is_empty(), "double click: {cask} {zap}");
            assert!(click_removal(cask, zap, &[0.5, 0.65, 0.8]).is_empty(), "triple click: {cask} {zap}");
            assert_eq!(click_removal(cask, zap, &[0.5, 0.65, 1.5]), [verb], "a click after the double click confirms");
        }
    }

    #[test]
    fn the_danger_card_shows_only_while_a_removal_is_armed() {
        for p in [LIGHT, DARK] {
            let rest = danger_frame(&p, false);
            assert_eq!(rest.stroke, egui::Stroke::NONE, "no red edge at rest");
            assert_eq!(rest.fill, egui::Color32::TRANSPARENT, "no red wash at rest");
            let armed = danger_frame(&p, true);
            assert_ne!(armed.stroke, egui::Stroke::NONE);
            assert_ne!(armed.fill, egui::Color32::TRANSPARENT);
            assert_eq!(rest.inner_margin, armed.inner_margin, "arming must not shift the layout");
        }
    }

    #[test]
    fn the_danger_card_keeps_its_title_and_buttons_readable() {
        for p in [LIGHT, DARK] {
            let card = over(p.bg, theme::tint(p.danger, 0.05));
            assert!(contrast(p.danger, card) >= 4.5, "title on the danger card");
            assert!(contrast(p.weak, card) >= 4.5, "hint on the danger card");
            assert!(contrast(p.danger, over(card, theme::tint(p.danger, 0.14))) >= 3.0, "danger button wash");
        }
    }

    #[test]
    fn the_action_count_follows_the_old_rule() {
        let formula = Pkg { name: "wget".into(), ..Default::default() };
        let cask = Pkg { name: "firefox".into(), cask: true, ..Default::default() };
        assert_eq!(action_count(&formula, false, false), 1);
        assert_eq!(action_count(&cask, false, false), 1);
        assert_eq!(action_count(&formula, true, false), 1, "pin only");
        assert_eq!(action_count(&formula, true, true), 2, "upgrade + pin");
        assert_eq!(action_count(&cask, true, true), 1, "upgrade only");
        assert_eq!(action_count(&cask, true, false), 0, "an installed, current cask has no main action");
    }
}
