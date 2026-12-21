use super::theme;
use super::widgets::{self, Btn};
use crate::app::{App, Intent, ThemePref};
use crate::i18n::t;
use eframe::egui::{self, RichText};

/// The maintenance commands, unchanged from the old settings window.
pub fn maintenance_commands(home: &str) -> [(&'static str, &'static str, Vec<String>); 5] {
    [
        (
            t("Controlla (brew doctor)", "Check (brew doctor)"),
            t("Segnala problemi nell'installazione di Homebrew. Non modifica nulla.", "Reports problems in the Homebrew installation. It changes nothing."),
            vec!["doctor".to_string()],
        ),
        (
            t("Pulisci (brew cleanup)", "Clean up (brew cleanup)"),
            t(
                "Elimina vecchie versioni e cache scaricate. Libera spazio, non si può annullare.",
                "Deletes old versions and downloaded caches. Frees space; it cannot be undone.",
            ),
            vec!["cleanup".to_string()],
        ),
        // uninstalls run with HOMEBREW_NO_AUTOREMOVE: orphaned dependencies go only when the user asks
        (
            t("Rimuovi dipendenze inutilizzate (brew autoremove)", "Remove unused dependencies (brew autoremove)"),
            t(
                "Disinstalla gli strumenti installati solo come dipendenza di pacchetti che non ci sono più.",
                "Uninstalls tools that were installed only as a dependency of packages that are gone.",
            ),
            vec!["autoremove".to_string()],
        ),
        // no --force: an existing Brewfile is reported in the log, never overwritten
        (
            t("Esporta Brewfile sulla Scrivania", "Export a Brewfile to the Desktop"),
            t(
                "Salva l'elenco dei pacchetti in Brewfile; se esiste già non viene sovrascritto.",
                "Saves the package list to Brewfile; an existing one is not overwritten.",
            ),
            vec!["bundle".into(), "dump".into(), format!("--file={home}/Desktop/Brewfile")],
        ),
        (
            t("Installa dal Brewfile sulla Scrivania", "Install from the Brewfile on the Desktop"),
            t(
                "Installa tutto ciò che è elencato in Brewfile (per esempio quello esportato da un altro Mac). Non rimuove nulla.",
                "Installs everything listed in Brewfile (for example one exported from another Mac). It removes nothing.",
            ),
            vec!["bundle".into(), "install".into(), format!("--file={home}/Desktop/Brewfile")],
        ),
    ]
}

/// What a maintenance command does to the system, so the page can tell reading from changing.
fn effect(args: &[String]) -> (&'static str, bool) {
    match args.first().map(String::as_str) {
        Some("doctor") => (t("Sola lettura", "Read only"), false),
        Some("cleanup" | "autoremove") => (t("Modifica", "Changes things"), true),
        Some("bundle") if args.get(1).is_some_and(|a| a == "install") => (t("Installa pacchetti", "Installs packages"), true),
        _ => (t("Scrive un file", "Writes a file"), true),
    }
}

/// A card with a section title and a one-line explanation.
fn section(ui: &mut egui::Ui, title: &str, about: &str, add: impl FnOnce(&mut egui::Ui)) {
    let p = theme::of(ui);
    widgets::card(ui, |ui| {
        ui.label(RichText::new(title).size(theme::T_BODY).strong().family(crate::ui::theme::medium()));
        ui.label(RichText::new(about).size(theme::T_SECONDARY).color(p.weak));
        ui.add_space(theme::S1);
        add(ui);
    });
}

pub fn show(ui: &mut egui::Ui, app: &App, out: &mut Vec<Intent>) {
    let p = theme::of(ui);
    ui.label(RichText::new(t("Impostazioni", "Settings")).size(crate::ui::theme::T_TITLE).strong().family(crate::ui::theme::medium()));
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.add_space(theme::S2);
        section(ui, t("Visualizzazione", "Appearance"), t("Cosa mostra BrewShop e con quali colori.", "What BrewShop shows and in which colours."), |ui| {
            let mut on = app.show_formulae;
            if widgets::switch(ui, &mut on, t("Mostra anche gli strumenti da terminale", "Also show command-line tools")).changed() {
                out.push(Intent::ToggleFormulae(on));
            }
            let mut g = app.show_greedy;
            if widgets::switch(ui, &mut g, t("Mostra anche le app che si aggiornano da sole", "Also show apps that update themselves")).changed() {
                out.push(Intent::SetShowGreedy(g));
            }
            ui.horizontal(|ui| {
                ui.label("Lingua / Language");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(i) = widgets::segmented(ui, &["Italiano", "English"], crate::i18n::en() as usize) {
                        out.push(Intent::SetLang(i == 1));
                    }
                });
            });
            let prefs = [ThemePref::System, ThemePref::Light, ThemePref::Dark];
            ui.horizontal(|ui| {
                ui.label(t("Tema", "Theme"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let sel = prefs.iter().position(|&x| x == app.theme_pref).unwrap_or(0);
                    if let Some(i) = widgets::segmented(ui, &[t("Sistema", "System"), t("Chiaro", "Light"), t("Scuro", "Dark")], sel) {
                        out.push(Intent::SetTheme(prefs[i]));
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label(t("Densità lista", "List density"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(i) = widgets::segmented(ui, &[t("Normale", "Normal"), t("Compatta", "Compact")], app.compact as usize) {
                        out.push(Intent::SetCompact(i == 1));
                    }
                });
            });
            let mut d = app.show_desc;
            if widgets::switch(ui, &mut d, t("Mostra descrizioni", "Show descriptions")).changed() {
                out.push(Intent::SetShowDesc(d));
            }
            let mut i = app.show_icons;
            if widgets::switch(
                ui,
                &mut i,
                t("Mostra icone delle app (scarica i favicon dai siti)", "Show app icons (downloads the favicons of their websites)"),
            )
            .changed()
            {
                out.push(Intent::SetShowIcons(i));
            }
        });
        ui.add_space(theme::S3);
        section(
            ui,
            t("Notifiche", "Notifications"),
            t(
                "BrewShop può controllare gli aggiornamenti anche ad app chiusa e avvisarti quando ce ne sono di nuovi.",
                "BrewShop can check for updates even while the app is closed and notify you when there are new ones.",
            ),
            |ui| {
                let mut on = app.agent_interval.is_some();
                if widgets::switch(ui, &mut on, t("Controllo in background", "Background check")).changed() {
                    out.push(Intent::SetAgent(on.then_some(crate::agent::DEFAULT_INTERVAL)));
                }
                if let Some(secs) = app.agent_interval {
                    ui.horizontal(|ui| {
                        ui.label(t("Ogni", "Every"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // an interval set by hand in the plist shows no selection
                            let sel = crate::agent::INTERVALS.iter().position(|&s| s == secs).unwrap_or(usize::MAX);
                            if let Some(i) =
                                widgets::segmented(ui, &[t("15 min", "15 min"), t("1 ora", "1 hour"), t("6 ore", "6 hours"), t("24 ore", "24 hours")], sel)
                            {
                                out.push(Intent::SetAgent(Some(crate::agent::INTERVALS[i])));
                            }
                        });
                    });
                }
            },
        );
        ui.add_space(theme::S3);
        section(
            ui,
            t("Manutenzione", "Maintenance"),
            t(
                "Operazioni di Homebrew lanciate su richiesta. Ognuna indica se legge soltanto o modifica qualcosa.",
                "Homebrew operations run on request. Each one says whether it only reads or changes something.",
            ),
            |ui| {
                let home = crate::brew::home().display().to_string();
                ui.add_enabled_ui(!app.busy, |ui| {
                    for (label, help, args) in maintenance_commands(&home) {
                        let (what, changes) = effect(&args);
                        let net = args.get(1).is_some_and(|a| a == "install");
                        ui.horizontal_wrapped(|ui| {
                            let r = ui.add_enabled_ui(!(net && app.offline()), |ui| widgets::button(ui, label, Btn::Secondary)).inner;
                            if r.on_disabled_hover_text(super::offline_tip()).clicked() {
                                out.push(Intent::Maintenance(args));
                            }
                            widgets::pill(ui, what, if changes { p.warning } else { p.success });
                        });
                        ui.label(RichText::new(help).size(theme::T_SECONDARY).color(p.weak));
                        ui.add_space(theme::S2);
                    }
                });
            },
        );
        ui.add_space(theme::S3);
        section(ui, "Tap", t("Archivi di pacchetti di terze parti aggiunti a Homebrew.", "Third-party package repositories added to Homebrew."), |ui| {
            ui.add_enabled_ui(!app.busy, |ui| {
                for tap in &app.taps {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tap).monospace());
                        // Homebrew's own taps are not ours to remove
                        if tap.starts_with("homebrew/") {
                            return;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if app.confirm_untap.as_ref() == Some(tap) {
                                if widgets::button(ui, t("Annulla", "Cancel"), Btn::Ghost).clicked() {
                                    out.push(Intent::Disarm);
                                }
                                if widgets::button(ui, t("Confermi? Rimuovi", "Sure? Remove"), Btn::DangerSolid).clicked() {
                                    out.push(Intent::Untap(tap.clone()));
                                }
                            } else if widgets::button(ui, t("Rimuovi", "Remove"), Btn::Danger).clicked() {
                                out.push(Intent::ArmUntap(tap.clone()));
                            }
                        });
                    });
                }
                if app.taps.is_empty() {
                    ui.label(RichText::new(t("Nessun tap.", "No taps.")).size(theme::T_SECONDARY).color(p.weak));
                }
                ui.horizontal(|ui| {
                    let mut input = app.tap_input.clone();
                    if ui.add(egui::TextEdit::singleline(&mut input).hint_text(t("utente/repo", "user/repo")).desired_width(220.0)).changed() {
                        out.push(Intent::TapInput(input));
                    }
                    let ready = !app.offline() && !app.tap_input.trim().is_empty();
                    if ui.add_enabled_ui(ready, |ui| widgets::button(ui, t("Aggiungi tap", "Add tap"), Btn::Secondary)).inner.clicked() {
                        out.push(Intent::AddTap);
                    }
                });
            });
        });
        ui.add_space(theme::S3);
        section(
            ui,
            t("Informazioni", "About"),
            t(
                "Versione e dove BrewShop tiene i suoi file (selezionabili per copiarli).",
                "Version and where BrewShop keeps its files (selectable, to copy them).",
            ),
            |ui| {
                ui.label(RichText::new(format!("BrewShop {}", env!("CARGO_PKG_VERSION"))).color(p.text));
                for (what, path) in [
                    (t("Cache catalogo", "Catalog cache"), "~/Library/Caches/brewshop"),
                    (t("Log del controllo in background", "Background check log"), "~/Library/Logs/BrewShop/notify.log"),
                ] {
                    ui.label(RichText::new(what).size(theme::T_SECONDARY).color(p.weak));
                    ui.add(egui::Label::new(RichText::new(path).monospace()).selectable(true));
                }
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_doctor_is_marked_read_only() {
        let kinds: Vec<_> = maintenance_commands("/h").iter().map(|(_, _, a)| effect(a)).collect();
        assert_eq!(kinds, [("Sola lettura", false), ("Modifica", true), ("Modifica", true), ("Scrive un file", true), ("Installa pacchetti", true)]);
    }

    #[test]
    fn the_maintenance_arguments_are_exactly_the_old_ones() {
        let a: Vec<_> = maintenance_commands("/h").into_iter().map(|(_, _, a)| a).collect();
        assert_eq!(a[0], ["doctor"]);
        assert_eq!(a[1], ["cleanup"]);
        assert_eq!(a[2], ["autoremove"]);
        assert_eq!(a[3], ["bundle", "dump", "--file=/h/Desktop/Brewfile"]);
        assert_eq!(a[4], ["bundle", "install", "--file=/h/Desktop/Brewfile"]);
    }
}
