//! Rendering. Every function reads the `App` and returns `Intent`s; `App::apply` is the only place that changes state or starts
//! a Homebrew call, so nothing in here can bypass the argument whitelists or the confirmation steps.
pub mod activity;
pub mod browse;
pub mod detail;
pub mod help;
pub mod icons;
pub mod log;
pub mod navbar;
pub mod services;
pub mod settings;
pub mod theme;
pub mod widgets;

use crate::app::{App, Intent, Section};
use crate::catalog::{CatalogStatus, Level, Risk, status_label};
use crate::i18n::t;
use eframe::egui::{self, Key, Modifiers};

pub fn search_id() -> egui::Id {
    egui::Id::new("brewshop-search")
}

/// Keyboard shortcuts → intents. None of them can start a Homebrew operation.
fn keyboard(ctx: &egui::Context, app: &App, out: &mut Vec<Intent>) {
    let typing = ctx.egui_wants_keyboard_input();
    ctx.input_mut(|i| {
        if i.consume_key(Modifiers::COMMAND, Key::F) {
            ctx.memory_mut(|m| m.request_focus(search_id()));
        }
        for (key, sec) in [
            (Key::Num1, Section::Browse),
            (Key::Num2, Section::Installed),
            (Key::Num3, Section::Updates),
            (Key::Num4, Section::Services),
            (Key::Num5, Section::Settings),
            (Key::Num6, Section::Log),
            (Key::Num7, Section::Help),
        ] {
            if i.consume_key(Modifiers::COMMAND, key) {
                out.push(Intent::Section(sec));
            }
        }
        if i.key_pressed(Key::Escape) {
            if !app.query.is_empty() {
                out.push(Intent::Search(String::new()));
            } else if app.detail_open {
                out.push(Intent::Back);
            } else if app.cat.is_some() {
                out.push(Intent::SetCategory(None));
            }
        }
        if !typing {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                out.push(Intent::Move(1));
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                out.push(Intent::Move(-1));
            }
        }
    });
}

pub(crate) fn offline_tip() -> &'static str {
    t("Offline: riprova quando torna la connessione", "Offline: try again when the connection is back")
}

/// The label for a package's risks, and its colour. Coming from a third-party tap is a matter of trust, not a known problem.
fn risk_label(risks: &[Risk], p: &theme::Palette) -> Option<(&'static str, egui::Color32)> {
    match risks {
        [] => None,
        [Risk::Tap(_)] => Some((t("Terze parti", "Third-party"), p.warning)),
        _ => Some((t("Non sicuro", "Unsafe"), p.danger)),
    }
}

/// Catalog and Homebrew-read problems as strips at the top of the content.
fn banners(ui: &mut egui::Ui, app: &App, out: &mut Vec<Intent>) {
    if app.fda_blocks(true)
        && widgets::banner(
            ui,
            Level::Warn,
            t("Accesso completo al disco disattivato", "Full Disk Access is off"),
            Some(App::fda_reason()),
            &[t("Apri Impostazioni", "Open Settings")],
        )
        .is_some()
    {
        out.push(Intent::OpenFdaSettings);
    }
    if let Some(s) = &app.catalog_status
        && matches!(s, CatalogStatus::Stale { .. } | CatalogStatus::Unavailable { .. })
    {
        let (text, level, detail) = status_label(s);
        // while loading the button stays as feedback; a click then is a no-op (RetryCatalog ignores it)
        let retry = if app.loading { t("Riprovo…", "Retrying…") } else { t("Riprova", "Retry") };
        // the catalog host can be down while the download servers are fine: let the user try anyway
        let actions: &[&str] = if app.ignore_offline { &[retry] } else { &[retry, t("Lavora comunque", "Work anyway")] };
        match widgets::banner(ui, level, &text, detail.as_deref(), actions) {
            Some(0) => out.push(Intent::RetryCatalog),
            Some(_) => out.push(Intent::IgnoreOffline),
            None => {}
        }
    }
    if let Some(name) = app.restart_pending.first()
        && let Some(i) = widgets::banner(
            ui,
            Level::Warn,
            &crate::tf!("Servizio da riavviare: {name}", "Service to restart: {name}"),
            Some(t(
                "È stato aggiornato, ma finché non lo riavvii gira ancora la versione vecchia.",
                "It was upgraded, but until you restart it the old version keeps running.",
            )),
            &[t("Riavvia", "Restart"), t("Ignora", "Ignore")],
        )
    {
        out.push(if i == 0 { Intent::RestartService(name.clone()) } else { Intent::SkipRestart(name.clone()) });
    }
    if let Some(e) = &app.state_error
        && widgets::banner(ui, Level::Error, t("Homebrew non leggibile", "Homebrew cannot be read"), Some(e), &[t("Riprova", "Retry")]).is_some()
    {
        out.push(Intent::RetryState);
    }
    if app.confirm_upgrade {
        let mut names: Vec<_> = app.greedy.iter().map(|k| k.1.as_str()).collect();
        names.sort_unstable();
        let detail = crate::tf!(
            "Si aggiornano da sole e potrebbero chiudersi: {}. Salva il lavoro prima di continuare.",
            "They update themselves and may quit: {}. Save your work before continuing.",
            names.join(", ")
        );
        if let Some(i) = widgets::banner(
            ui,
            Level::Warn,
            t("Alcune app potrebbero chiudersi", "Some apps may quit"),
            Some(&detail),
            &[t("Aggiorna", "Update"), t("Annulla", "Cancel")],
        ) {
            out.push(if i == 0 { Intent::ConfirmUpgradeAll } else { Intent::CancelUpgradeAll });
        }
    }
    if app.net_unstable
        && let Some(i) = widgets::banner(
            ui,
            Level::Warn,
            t("Connessione instabile", "Unstable connection"),
            Some(t(
                "Gli ultimi download hanno avuto errori di rete. Puoi continuare: i download interrotti riprendono, ma potrebbero fallire.",
                "The last downloads had network errors. You can go on: interrupted downloads resume, but they may fail.",
            )),
            &[t("Riprova", "Retry"), t("Ignora", "Ignore")],
        )
    {
        out.push(if i == 0 { Intent::RetryLast } else { Intent::DismissNetwork });
    }
}

fn page_margin() -> egui::Margin {
    egui::Margin { left: theme::S4 as i8, right: theme::S4 as i8, top: theme::S3 as i8, bottom: theme::S4 as i8 }
}

pub fn render(app: &mut App, ui: &mut egui::Ui) -> Vec<Intent> {
    let mut out = Vec::new();
    let vis = app.visible_cached();
    let app: &App = app;
    keyboard(ui.ctx(), app, &mut out);
    let p = theme::of(ui);

    navbar::show(ui, app, &mut out);
    activity::show(ui, app, &mut out);
    let section = app.section();
    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(page_margin())).show(ui, |ui| match section {
        Section::Settings => settings::show(ui, app, &mut out),
        Section::Log => log::show(ui, app, &mut out),
        Section::Help => help::show(ui),
        _ if app.detail_open => {
            if widgets::back_button(ui, t("Indietro", "Back")).clicked() {
                out.push(Intent::Back);
            }
            if section == Section::Services {
                services::detail(ui, app, &mut out);
            } else {
                detail::show(ui, app, &mut out);
            }
        }
        Section::Services => services::list(ui, app, &mut out),
        _ => browse::page(ui, app, &vis, &mut out),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Kind, Tab, ThemePref};
    use crate::brew::FakeRunner;
    use crate::catalog::Pkg;
    use std::sync::Arc;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    fn app() -> App {
        let (tx, rx) = channel();
        let mut a = App::build(Arc::new(FakeRunner::new(vec![], vec![])), tx, rx, true, ThemePref::System);
        a.loading = false;
        a
    }

    fn pkg(name: &str, cask: bool) -> Pkg {
        Pkg {
            name: name.into(),
            cask,
            desc: format!("{name} description"),
            version: "1.0".into(),
            homepage: "https://example.org".into(),
            deps: vec!["openssl@3".into()],
            ..Default::default()
        }
        .with_hay()
    }

    /// Runs a full frame headlessly (no window, no GPU) at the given size and returns the intents it produced.
    fn frame(app: &mut App, w: f32, h: f32, dark: bool) -> Vec<Intent> {
        let ctx = egui::Context::default();
        theme::install(&ctx, if dark { ThemePref::Dark } else { ThemePref::Light });
        let mut out = vec![];
        for _ in 0..2 {
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))), ..Default::default() };
            let mut o = ctx.run_ui(raw, |ui| out = render(app, ui));
            o.textures_delta.clear();
        }
        out
    }

    fn populated() -> App {
        let mut a = app();
        a.catalog = (0..300).map(|i| pkg(&format!("pkg{i}"), i % 3 == 0)).collect();
        a.installed = [(false, "pkg1".to_string()), (true, "pkg3".to_string())].into();
        a.outdated = [(false, "pkg1".to_string())].into();
        a.pinned = ["pkg1".to_string()].into();
        a.services = vec![("postgresql@16".into(), "started".into(), false), ("redis".into(), "error".into(), true)];
        a.catalog_status = Some(CatalogStatus::Fresh);
        a.log = vec!["riga di log".into()];
        a.history = ["riga di log", "ERRORE: x", "Suggerimento: y"].map(|l| format!("1970-01-01T00:00:00Z {l}")).to_vec();
        a
    }

    /// Every screen drawn in English: no Italian word may be left on it (the guide has its own test).
    #[test]
    fn nothing_on_screen_stays_italian_when_the_language_is_english() {
        crate::i18n::set_en(true);
        let italian = [
            "Aggiorn",
            "Installa",
            "Installat",
            "Impostazioni",
            "Sfoglia",
            "Servizi",
            "Nessun",
            "pacchett",
            "Cerca",
            "Ricarica",
            "Annulla",
            "Riprov",
            "Disinstalla",
            "Preferiti",
            "Tutti",
            "Versione",
            "Descrizione",
            "Guida",
            "Mostra",
            "Tema",
            "Controll",
            "Pulisci",
            "Esporta",
            "Svuota",
            "Copia",
            "Attività",
            "Operazione",
            "Chiudi",
            "Rimuovi",
            "Zona",
            "Dipendenze",
            "Sito",
            "Tipo",
            "Licenza",
            "Bloccat",
            "Blocca",
            "Sblocca",
            "Ignora",
            "Ignorati",
            "Riavvia",
            "Avvia",
            "Ferma",
            "Catalogo",
            "Manutenzione",
            "Notifiche",
            "Ogni",
            " ore",
            "Densità",
            "Scuro",
            "Chiaro",
            "Sistema",
            "Indietro",
            "Dettagli",
            "Apri",
            "trovata",
            "sola",
            "Lavora",
            "Connessione",
            "Seleziona",
            "Scopri",
            "Le mie app",
            "Vedi",
            "Le tue app",
            "Da controllare",
            "Strument",
            "Comunicazione",
            "Ufficio",
            "Giochi",
            "Sviluppo",
            "Utilità",
            "Altro",
            "disponibil",
            "Informazioni",
            "Ordina",
            "Strumenti",
            "Usato",
            "Queste",
            "Confermi",
            "Sicuro",
            "Deprecato",
            "Non sicuro",
            "Terze parti",
            "terze parti",
            "non verificabile",
            "Scaricato",
            "Da un tap",
            "Installa anche",
            "Disabilitato",
            "Note di",
            "Reinstalla",
            "Caricamento",
            "Leggo",
            "Premi",
            "Prova",
        ];
        let mut bad = std::collections::BTreeSet::new();
        for sec in [Section::Browse, Section::Installed, Section::Updates, Section::Services, Section::Log, Section::Settings] {
            for (detail, trouble) in [(false, false), (true, false), (false, true)] {
                let mut a = populated();
                a.show_greedy = true;
                a.greedy = [(true, "pkg3".to_string())].into();
                a.outdated.insert((true, "pkg3".to_string()));
                a.outdated.insert((true, "pkg6".to_string()));
                a.missing = [(true, "pkg6".to_string())].into();
                a.hidden = vec![(true, "pkg9".to_string())];
                a.taps = vec!["user/repo".into()];
                a.agent_interval = Some(21600);
                a.catalog[1].caveats = "note".into();
                a.catalog[1].deprecated = true;
                a.catalog[1].unverified = true;
                let tap = crate::catalog::Risk::Tap("user/repo".into());
                a.catalog[4].risks = vec![tap.clone()];
                a.catalog[1].risks = vec![
                    crate::catalog::Risk::Deprecated("unmaintained".into()),
                    crate::catalog::Risk::Http,
                    tap,
                    crate::catalog::Risk::Dependency("old".into()),
                ];
                a.catalog[2].disabled = true;
                a.selected = Some(if trouble { 2 } else { 1 });
                a.svc = Some("redis".into());
                a.uses = Some(("pkg1".into(), vec!["pkg2".into()]));
                a.apply(Intent::Section(sec));
                a.detail_open = detail || (trouble && sec == Section::Browse);
                a.activity_open = true;
                if trouble {
                    (a.busy, a.confirm_quit, a.confirm_upgrade, a.net_unstable) = (sec != Section::Installed, sec == Section::Updates, true, true);
                    a.restart_pending = vec!["redis".into()];
                    a.state_error = Some("x".into());
                    a.catalog_status = Some(CatalogStatus::Stale { age: Duration::from_secs(7200), error: "x".into() });
                    a.confirm = Some(((false, "pkg1".to_string()), false));
                    if sec == Section::Installed {
                        a.query = "zzz".into();
                        a.vis_cache = None;
                    }
                }
                let ctx = egui::Context::default();
                theme::install(&ctx, ThemePref::Light);
                let mut text = String::new();
                for _ in 0..3 {
                    let raw =
                        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 1400.0))), ..Default::default() };
                    let mut o = ctx.run_ui(raw, |ui| {
                        render(&mut a, ui);
                    });
                    o.textures_delta.clear();
                    text = texts(&o.shapes);
                }
                for line in text.lines() {
                    if italian.iter().any(|w| line.contains(w)) {
                        bad.insert(line.to_string());
                    }
                }
            }
        }
        assert!(bad.is_empty(), "still Italian: {bad:#?}");
        assert_eq!(browse::count_text(7808), "7,808 packages");
    }

    #[test]
    fn a_third_party_tap_alone_is_not_called_unsafe() {
        let p = &theme::DARK;
        let tap = || Risk::Tap("me/tap".into());
        assert_eq!(risk_label(&[], p), None);
        assert_eq!(risk_label(&[tap()], p), Some(("Terze parti", p.warning)));
        for other in [Risk::Http, Risk::Deprecated(String::new()), Risk::Dependency("old".into())] {
            assert_eq!(risk_label(std::slice::from_ref(&other), p), Some(("Non sicuro", p.danger)), "{other:?}");
            assert_eq!(risk_label(&[tap(), other], p), Some(("Non sicuro", p.danger)), "a tap never hides a worse reason");
        }
    }

    #[test]
    fn every_section_renders_in_every_size_and_theme_without_panicking() {
        for (w, h) in [(1280.0, 800.0), (950.0, 700.0), (820.0, 600.0), (720.0, 480.0)] {
            for dark in [false, true] {
                for sec in [Section::Browse, Section::Installed, Section::Updates, Section::Services, Section::Log, Section::Settings, Section::Help] {
                    for detail_open in [false, true] {
                        let mut a = populated();
                        a.selected = Some(1);
                        a.svc = Some("redis".into());
                        a.uses = Some(("pkg1".into(), vec!["pkg2".into()]));
                        a.apply(Intent::Section(sec));
                        a.detail_open = detail_open;
                        a.activity_open = detail_open;
                        frame(&mut a, w, h, dark);
                    }
                }
            }
        }
    }

    #[test]
    fn empty_loading_offline_and_error_states_render() {
        let mut a = app();
        a.loading = true;
        frame(&mut a, 1100.0, 700.0, false); // loading, nothing yet
        a.loading = false;
        a.catalog_status = Some(CatalogStatus::Unavailable { error: "offline".into() });
        a.state_error = Some("brew non risponde".into());
        for tab in [Tab::Browse, Tab::Installed, Tab::Updates, Tab::Leaves, Tab::Services] {
            a.tab = tab;
            frame(&mut a, 1100.0, 700.0, true);
        }
        a.catalog_status = Some(CatalogStatus::Stale { age: Duration::from_secs(5 * 86400), error: "timeout".into() });
        a.query = "zzz".into();
        a.tab = Tab::Browse;
        frame(&mut a, 800.0, 500.0, false);
    }

    #[test]
    fn rendering_alone_never_changes_state_or_asks_for_actions() {
        let mut a = populated();
        a.selected = Some(1);
        let busy_before = a.busy;
        let intents = frame(&mut a, 1280.0, 800.0, false);
        assert!(
            intents.iter().all(|i| !matches!(i, Intent::Action(_) | Intent::ServiceAction(..) | Intent::UpgradeAll | Intent::Reload | Intent::Maintenance(_))),
            "{intents:?}"
        );
        assert_eq!(a.busy, busy_before);
    }

    #[test]
    fn kind_chip_filters_the_visible_list() {
        let mut a = populated();
        let all = a.visible().len();
        a.apply(Intent::SetKind(Kind::Casks));
        assert_eq!(a.visible().len(), 100);
        a.apply(Intent::SetKind(Kind::Formulae));
        assert_eq!(a.visible().len(), 200);
        a.tab = Tab::Installed;
        assert_eq!(a.visible().len(), 2, "the menu is only in Sfoglia: Installati still lists the cask");
        a.tab = Tab::Browse;
        a.apply(Intent::SetKind(Kind::All));
        assert_eq!(a.visible().len(), all);
    }

    fn texts(shapes: &[egui::epaint::ClippedShape]) -> String {
        fn walk(s: &egui::epaint::Shape, out: &mut String) {
            match s {
                egui::epaint::Shape::Text(t) => {
                    out.push_str(t.galley.text());
                    out.push('\n');
                }
                egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = String::new();
        shapes.iter().for_each(|c| walk(&c.shape, &mut out));
        out
    }

    /// One headless frame; returns the text on screen and how soon the frame asks to be painted again.
    fn frame_info(app: &mut App, w: f32) -> (String, Duration) {
        let ctx = egui::Context::default();
        theme::install(&ctx, ThemePref::Light);
        let mut last = (String::new(), Duration::MAX);
        app.detail_open = app.selected.is_some(); // the detail is a full page now
        for i in 0..6 {
            let raw = egui::RawInput {
                time: Some(i as f64 * 0.1),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 800.0))),
                ..Default::default()
            };
            let mut o = ctx.run_ui(raw, |ui| {
                render(app, ui);
            });
            o.textures_delta.clear();
            let delay = o.viewport_output.values().map(|v| v.repaint_delay).min().unwrap_or(Duration::MAX);
            last = (texts(&o.shapes), delay);
        }
        last
    }

    #[test]
    fn full_disk_access_off_and_a_missing_app_are_said_on_screen() {
        let mut a = populated();
        a.missing = [(true, "pkg3".to_string())].into(); // installed cask whose app is gone
        let (t, _) = frame_info(&mut a, 1280.0);
        assert!(!t.contains("Accesso completo al disco"), "unknown or granted access shows nothing:\n{t}");
        assert!(t.contains("App non trovata") && !t.contains("pkg3 description\nInstallato"), "{t}");
        a.fda = Some(false);
        let (t, _) = frame_info(&mut a, 1280.0);
        assert!(t.contains("Accesso completo al disco disattivato") && t.contains("Apri Impostazioni"), "{t}");
        a.selected = Some(3);
        let (t, _) = frame_info(&mut a, 1280.0);
        assert!(t.contains("App non trovata") && !t.lines().any(|l| l == "Installato"), "{t}");
    }

    #[test]
    fn installed_shows_filter_chips_only_when_there_is_a_choice() {
        // set the field, not Intent::ToggleFormulae: that writes the user's real setting file
        let mut a = populated();
        a.show_formulae = false;
        a.tab = Tab::Installed;
        let (t, _) = frame_info(&mut a, 1280.0);
        assert!(!t.lines().any(|l| l == "Tutti"), "lone chip still shown:\n{t}");
        assert!(!t.contains("Installati da te"), "{t}");
        a.show_formulae = true;
        let (t, _) = frame_info(&mut a, 1280.0);
        assert!(t.lines().any(|l| l == "Tutti") && t.contains("Installati da te ("), "{t}");
    }

    #[test]
    fn loading_and_busy_say_so_in_words_and_animate_only_while_active() {
        let mut a = populated();
        a.catalog.clear();
        a.catalog_status = None;
        a.loading = true;
        let (t, delay) = frame_info(&mut a, 1280.0);
        assert!(t.contains("Caricamento catalogo…"), "{t}");
        assert!(
            delay >= Duration::from_millis(40) && delay <= Duration::from_millis(100),
            "loading animates at about 12 fps (egui reports the time left, not the full 80 ms), never at 30: {delay:?}"
        );

        let mut a = populated();
        a.busy = true;
        let (t, delay) = frame_info(&mut a, 1280.0);
        assert!(t.contains("Operazione in corso…"), "{t}");
        assert!(
            delay >= Duration::from_millis(40) && delay <= Duration::from_millis(100),
            "busy animates at about 12 fps (egui reports the time left, not the full 80 ms), never at 30: {delay:?}"
        );
    }

    #[test]
    fn an_idle_frame_does_not_ask_for_an_early_repaint() {
        let mut a = populated();
        let (_, delay) = frame_info(&mut a, 1280.0);
        assert!(delay > Duration::from_secs(1), "{delay:?}");
    }

    fn updates_page(show_formulae: bool, query: &str) -> String {
        let mut a = populated();
        a.show_formulae = show_formulae;
        a.apply(Intent::Section(Section::Updates));
        a.query = query.into();
        frame_info(&mut a, 1280.0).0
    }

    #[test]
    fn a_hidden_formula_update_is_explained_not_reported_as_all_up_to_date() {
        // populated(): the only update (pkg1) is a formula
        let hidden = updates_page(false, "");
        assert!(hidden.contains("0 di 1 aggiornamento"), "{hidden}");
        assert!(hidden.contains("Aggiorna tutto (1)"), "the button still says what the command covers: {hidden}");
        assert!(hidden.contains("Aggiornamenti non mostrati") && hidden.contains("Mostra anche gli strumenti da terminale"), "{hidden}");
        assert!(!hidden.contains("Tutto aggiornato"), "{hidden}");
        let shown = updates_page(true, "");
        assert!(shown.contains("1 pacchetto") && shown.contains("pkg1") && shown.contains("Aggiorna tutto (1)"), "{shown}");
        assert!(!shown.contains("Aggiornamenti non mostrati"), "{shown}");
    }

    #[test]
    fn a_search_without_matches_says_so_with_formulae_on_or_off() {
        for on in [false, true] {
            let t = updates_page(on, "zzzz");
            assert!(t.contains("Nessun risultato per «zzzz»") && t.contains("Cancella ricerca"), "formulae {on}: {t}");
        }
    }

    /// An app deleted by hand is skipped by "Aggiorna tutto" (`App::upgrade_all`): the button must not count it.
    #[test]
    fn update_all_does_not_count_an_app_it_will_skip() {
        let mut a = populated();
        a.outdated.insert((true, "pkg3".to_string()));
        a.missing = [(true, "pkg3".to_string())].into();
        a.apply(Intent::Section(Section::Updates));
        let t = frame_info(&mut a, 1280.0).0;
        assert!(t.contains("Aggiorna tutto (1)") && !t.contains("Aggiorna tutto (2)"), "counts only what it upgrades: {t}");
    }

    #[test]
    fn nothing_to_update_still_says_all_up_to_date() {
        let mut a = populated();
        a.outdated.clear();
        a.apply(Intent::Section(Section::Updates));
        let t = frame_info(&mut a, 1280.0).0;
        assert!(t.contains("Tutto aggiornato") && !t.contains("Aggiorna tutto"), "no button with nothing to upgrade: {t}");
    }

    #[test]
    fn the_list_page_still_rests_without_repaints() {
        let mut a = populated();
        let (_, delay) = frame_info(&mut a, 1280.0);
        assert!(delay > Duration::from_secs(1), "{delay:?}");
    }

    #[test]
    fn the_danger_zone_is_listed_but_collapsed_until_opened_or_a_confirmation_is_pending() {
        let mut a = populated();
        a.selected = Some(1); // pkg1 is installed
        let (t, _) = frame_info(&mut a, 1280.0);
        assert!(t.contains("Zona pericolosa"), "still recognisable: {t}");
        assert!(!t.contains("Disinstalla"), "collapsed by default: {t}");
        a.confirm = Some(((false, "pkg1".to_string()), false));
        let (t, _) = frame_info(&mut a, 1280.0);
        assert!(t.contains("Confermi? Clicca di nuovo") && t.contains("Annulla"), "a pending confirmation must stay visible: {t}");
    }

    #[test]
    fn the_danger_zone_of_a_cask_is_collapsed_too() {
        let mut a = populated();
        a.selected = Some(3); // pkg3 is an installed cask in the fixture
        let (t, _) = frame_info(&mut a, 1280.0);
        assert!(t.contains("Zona pericolosa"), "{t}");
        assert!(!t.contains("Disinstalla"), "collapsed by default for casks as well: {t}");
    }

    #[test]
    fn the_main_action_is_in_the_header_area_for_installed_and_not_installed_packages() {
        let mut a = populated();
        a.selected = Some(2); // not installed
        let (t, _) = frame_info(&mut a, 1280.0);
        assert!(t.contains("Installa") && !t.contains("Zona pericolosa"), "{t}");
        a.selected = Some(1); // installed, outdated and pinned in the fixture
        let (t, _) = frame_info(&mut a, 1280.0);
        assert!(t.contains("Aggiorna") && t.lines().any(|l| l == "…") && !t.contains("Sblocca aggiornamenti"), "pin lives in the menu: {t}");
    }

    #[test]
    fn pinning_is_in_the_detail_menu_for_tools() {
        let mut a = populated();
        (a.selected, a.detail_open) = (Some(1), true); // an installed, pinned formula
        let ctx = egui::Context::default();
        theme::install(&ctx, ThemePref::Light);
        let mut step = |events| {
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 800.0)));
            let mut o = ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| {
                render(&mut a, ui);
            });
            o.textures_delta.clear();
            o.shapes
        };
        step(vec![]);
        let at = step(vec![])
            .iter()
            .find_map(|c| match &c.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == "…" => Some(t.visual_bounding_rect().center()),
                _ => None,
            })
            .expect("menu button");
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        step(vec![egui::Event::PointerMoved(at), click(true)]);
        step(vec![click(false)]);
        let open = texts(&step(vec![]));
        assert!(open.contains("Sblocca aggiornamenti"), "{open}");
    }

    #[test]
    fn the_detail_facts_adapt_to_the_panel_without_losing_anything() {
        for w in [720.0, 950.0, 1280.0] {
            let mut a = populated();
            a.selected = Some(1);
            if w < 1000.0 {
                a.detail_open = true;
            }
            let (t, _) = frame_info(&mut a, w);
            for needle in ["Versione", "Tipo", "Sito web", "Dipendenze (1)"] {
                assert!(t.contains(needle), "{needle} missing at {w}: {t}");
            }
        }
    }

    #[test]
    fn missing_catalogue_fields_are_left_out_not_replaced_by_placeholders() {
        let mut a = populated();
        a.catalog[2].version.clear();
        a.catalog[2].homepage.clear();
        a.catalog[2].deps.clear();
        a.selected = Some(2);
        for w in [720.0, 1280.0] {
            if w < 1000.0 {
                a.detail_open = true;
            }
            let (t, _) = frame_info(&mut a, w);
            assert!(t.contains("Informazioni") && t.contains("Tipo"), "{t}");
            for gone in ["Versione", "Sito web", "Dipendenze", "—"] {
                assert!(!t.contains(gone), "{gone} must not appear without data at {w}: {t}");
            }
            // the detail is its own page at every width: the description appears exactly once
            assert_eq!(t.matches("pkg2 description").count(), 1, "{t}");
        }
    }

    #[test]
    fn the_detail_header_names_type_state_and_version_in_every_size_and_theme() {
        for (w, dark) in [(1280.0, false), (950.0, true), (820.0, false), (720.0, true)] {
            let mut a = populated();
            a.selected = Some(1); // installed, outdated, pinned formula
            a.detail_open = true;
            let ctx = egui::Context::default();
            theme::install(&ctx, if dark { ThemePref::Dark } else { ThemePref::Light });
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 800.0))), ..Default::default() };
            let mut o = ctx.run_ui(raw, |ui| {
                render(&mut a, ui);
            });
            o.textures_delta.clear();
            let t = texts(&o.shapes);
            for needle in ["pkg1", "Strumento", "Aggiornabile", "Bloccato", "v1.0", "Aggiorna", "…", "Zona pericolosa"] {
                assert!(t.contains(needle), "{needle} missing at {w} dark={dark}: {t}");
            }
        }
    }

    #[test]
    fn the_top_bar_names_the_sections_and_stays_below_the_titlebar_strip() {
        let mut a = populated();
        for w in [1280.0, 720.0] {
            let ctx = egui::Context::default();
            theme::install(&ctx, ThemePref::Light);
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 480.0))), ..Default::default() };
            let mut o = ctx.run_ui(raw, |ui| {
                render(&mut a, ui);
            });
            o.textures_delta.clear();
            let found: Vec<(String, egui::Pos2, f32)> = o
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::epaint::Shape::Text(t) => Some((t.galley.text().to_string(), t.pos, t.galley.size().x)),
                    _ => None,
                })
                .collect();
            for (text, pos, _) in &found {
                assert!(pos.y >= theme::TITLEBAR_H, "{text} is drawn in the native titlebar strip at {w}");
            }
            for name in ["Scopri", "Le mie app", "Aggiornamenti (1)", "Servizi"] {
                let (_, pos, width) = found.iter().find(|f| f.0 == name).unwrap_or_else(|| panic!("{name} missing at {w}"));
                // the three icon entries and the status dot sit on the right
                assert!(pos.x + width <= w - 140.0, "{name} runs into the icons at {w}");
            }
            assert!(!found.iter().any(|f| f.0 == "Impostazioni"), "settings is an icon");
        }
    }

    #[test]
    fn a_long_description_takes_two_lines_on_a_card_and_one_when_compact() {
        for (compact, rows) in [(false, 2), (true, 1)] {
            let mut a = app();
            let mut long = pkg("wordy", true);
            long.desc = "a very long description ".repeat(40);
            a.catalog = vec![long.with_hay()];
            a.compact = compact;
            a.query = "wordy".into(); // one flat grid, no shelves
            let ctx = egui::Context::default();
            theme::install(&ctx, ThemePref::Light);
            let mut found = vec![];
            for _ in 0..2 {
                let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 800.0))), ..Default::default() };
                let mut o = ctx.run_ui(raw, |ui| {
                    render(&mut a, ui);
                });
                o.textures_delta.clear();
                found = o
                    .shapes
                    .iter()
                    .filter_map(|c| match &c.shape {
                        egui::epaint::Shape::Text(t) if t.galley.text().starts_with("a very long") => Some(t.galley.rows.len()),
                        _ => None,
                    })
                    .collect();
            }
            assert_eq!(found, [rows], "compact {compact}");
        }
    }

    /// (role, label) of every accessibility node of a frame.
    fn nodes(app: &mut App) -> Vec<(egui::accesskit::Role, String)> {
        let ctx = egui::Context::default();
        theme::install(&ctx, ThemePref::Light);
        ctx.enable_accesskit();
        let mut found = vec![];
        for _ in 0..2 {
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 800.0))), ..Default::default() };
            let mut o = ctx.run_ui(raw, |ui| {
                render(app, ui);
            });
            o.textures_delta.clear();
            if let Some(u) = o.platform_output.accesskit_update {
                found = u.nodes.iter().map(|(_, n)| (n.role(), n.label().unwrap_or_default().to_string())).collect();
            }
        }
        found
    }

    #[test]
    fn voiceover_hears_cards_as_buttons_and_tabs_as_radio_buttons() {
        use egui::accesskit::Role;
        let mut a = populated();
        a.apply(Intent::Section(Section::Installed));
        a.apply(Intent::SetTab(Tab::Installed));
        let n = nodes(&mut a);
        let role = |start: &str| n.iter().find(|x| x.1.starts_with(start)).unwrap_or_else(|| panic!("{start}: {n:?}")).0;
        assert_eq!(role("pkg3"), Role::Button);
        assert_eq!(role("Le mie app"), Role::RadioButton);
        assert_eq!(role("Tutti"), Role::RadioButton);
        // "…" and the star say which package they act on
        for label in ["Aggiungi pkg3 ai preferiti", "Altre azioni per pkg3"] {
            assert_eq!(role(label), Role::Button, "{label}");
        }
        a.apply(Intent::Section(Section::Services));
        let n = nodes(&mut a);
        assert!(n.iter().any(|x| x.0 == Role::Button && x.1.starts_with("redis")), "{n:?}");
    }

    #[test]
    fn a_service_row_says_what_it_is_and_offers_start_or_stop() {
        let mut a = populated();
        a.catalog.push(pkg("redis", false));
        a.services = vec![("redis".into(), "none".into(), false), ("tailscale".into(), "started".into(), false), ("odd".into(), "?".into(), false)];
        a.apply(Intent::Section(Section::Services));
        let text = frame_info(&mut a, 1100.0).0;
        assert!(text.contains("redis description"), "{text}");
        let n = nodes(&mut a);
        let buttons: Vec<&str> = n.iter().map(|x| x.1.as_str()).filter(|l| l.starts_with("Avvia") || l.starts_with("Ferma")).collect();
        assert_eq!(buttons, ["Avvia redis", "Ferma tailscale"], "an unknown state promotes nothing");
    }

    #[test]
    fn my_apps_opens_on_what_you_installed_and_every_count_agrees() {
        let mut a = populated();
        a.catalog = vec![pkg("firefox", true), pkg("wget", false), pkg("openssl", false), pkg("oldlib", false)];
        a.catalog[3].risks = vec![Risk::Http]; // a dependency worth a look stays in sight
        a.installed = [(true, "firefox"), (false, "wget"), (false, "openssl"), (false, "oldlib")].map(|(c, n)| (c, n.to_string())).into();
        a.leaves = ["wget".to_string()].into();
        a.outdated.clear();
        a.apply(Intent::Section(Section::Installed));
        let mine = frame_info(&mut a, 1100.0).0;
        assert!(mine.contains("Installati da te (3)") && mine.contains("3 pacchetti") && !mine.contains("openssl"), "{mine}");
        assert!(nodes(&mut a).iter().any(|x| x.1 == "Le mie app, 3"), "the top bar counts the same");
        a.apply(Intent::SetTab(Tab::Installed));
        assert!(frame_info(&mut a, 1100.0).0.contains("openssl"));
        a.apply(Intent::Section(Section::Browse));
        a.apply(Intent::Section(Section::Installed));
        assert_eq!(a.tab, Tab::Installed, "the choice is remembered");
    }

    #[test]
    fn discover_offers_categories_and_names_the_ranking_only_when_it_has_one() {
        let mut a = populated();
        let plain = frame_info(&mut a, 1100.0).0;
        assert!(!plain.contains("I più installati"), "no data, no claim: {plain}");
        assert!(plain.contains("Sviluppo") && plain.contains("Giochi") && !plain.contains("Le tue app"), "{plain}");
        a.catalog[5].installs = 10;
        a.vis_cache = None;
        let ranked = frame_info(&mut a, 1100.0).0;
        assert!(ranked.contains("I più installati") && ranked.find("pkg5") < ranked.find("pkg0"), "{ranked}");
        a.apply(Intent::SetCategory(Some(crate::category::Category::Games)));
        assert!(!frame_info(&mut a, 1100.0).0.contains("I più installati"), "a category is not the home page");
    }

    #[test]
    fn a_card_offers_install_or_open_and_nothing_else() {
        let mut a = app();
        let mut gone = pkg("gone", true);
        gone.disabled = true;
        a.catalog = vec![pkg("fresh", true), pkg("mine", true), pkg("tool", false), gone];
        a.installed = [(true, "mine".to_string()), (false, "tool".to_string())].into();
        a.apps = [("mine".to_string(), "/Applications/Mine.app".into())].into();
        let actions = |a: &mut App| {
            let found = nodes(a).into_iter().map(|x| x.1);
            found.filter(|l| l.starts_with("Installa ") || l.starts_with("Apri ")).collect::<Vec<_>>()
        };
        assert_eq!(actions(&mut a), ["Installa fresh", "Apri mine"]);
    }

    #[test]
    fn rows_of_cards_are_one_gap_apart() {
        let mut a = populated();
        a.catalog = (0..9).map(|i| pkg(&format!("card{i}"), true)).collect();
        a.installed.clear();
        a.outdated.clear();
        a.cat = Some(crate::category::Category::Other); // one flat grid
        for c in &mut a.catalog {
            c.category = crate::category::Category::Other;
        }
        for flat in [true, false] {
            if !flat {
                (a.cat, a.tab) = (None, Tab::Installed);
                a.installed = a.catalog.iter().map(App::key).collect();
                a.vis_cache = None;
            }
            let ctx = egui::Context::default();
            theme::install(&ctx, ThemePref::Light);
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 900.0))), ..Default::default() };
            let mut o = ctx.run_ui(raw, |ui| {
                render(&mut a, ui);
            });
            o.textures_delta.clear();
            let y = |name: &str| {
                let found = o.shapes.iter().find_map(|c| match &c.shape {
                    egui::epaint::Shape::Text(t) if t.galley.text() == name => Some(t.pos.y),
                    _ => None,
                });
                found.unwrap_or_else(|| panic!("{name} not drawn (flat: {flat})"))
            };
            // three columns: card3 is right under card0
            let step = y("card3") - y("card0");
            assert!((step - (120.0 + theme::S3)).abs() < 1.0, "row step {step} (flat: {flat})");
        }
    }

    #[test]
    fn an_open_card_menu_survives_scrolling() {
        let mut a = populated();
        a.catalog = (0..60).map(|i| pkg(&format!("card{i:02}"), true)).collect();
        a.installed = a.catalog.iter().map(App::key).collect();
        a.outdated.clear();
        a.tab = Tab::Installed;
        let ctx = egui::Context::default();
        theme::install(&ctx, ThemePref::Light);
        let mut time = 0.0;
        let mut step = |events: Vec<egui::Event>| {
            time += 0.1;
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 600.0)));
            let raw = egui::RawInput { time: Some(time), screen_rect, events, ..Default::default() };
            let mut o = ctx.run_ui(raw, |ui| {
                render(&mut a, ui);
            });
            o.textures_delta.clear();
            o
        };
        step(vec![]);
        let o = step(vec![]);
        // the second "…" row of the page: far enough from the top to stay visible after a small scroll
        let dots: Vec<egui::Pos2> = o
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == "…" => Some(t.pos + t.galley.size() / 2.0),
                _ => None,
            })
            .collect();
        let at = dots[3];
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        step(vec![egui::Event::PointerMoved(at), click(true)]);
        step(vec![click(false)]);
        assert!(texts(&step(vec![]).shapes).contains("Dettagli"), "the menu opens");
        let delta = egui::vec2(0.0, -30.0);
        step(vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, phase: egui::TouchPhase::Move, modifiers: Default::default() }]);
        for _ in 0..5 {
            step(vec![]);
        }
        assert!(texts(&step(vec![]).shapes).contains("Dettagli"), "the menu is still open after scrolling");
    }

    // ---- benchmark (cargo test --release perf_ -- --ignored --nocapture); synthetic data, no Homebrew, no I/O ----

    fn synthetic(n: usize) -> Vec<Pkg> {
        const W: [&str; 24] = [
            "fast", "tool", "library", "for", "parsing", "json", "network", "server", "client", "image", "video", "editor", "terminal", "database", "build",
            "system", "python", "node", "rust", "compiler", "audio", "browser", "backup", "sync",
        ];
        let mut s = 0x9E3779B97F4A7C15u64;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        (0..n)
            .map(|i| {
                let a = W[next() as usize % W.len()];
                let b = W[next() as usize % W.len()];
                let name = match i % 5 {
                    0 => format!("{a}-{b}-{i}"),
                    1 => format!("{i}{a}"),
                    2 => format!("lib{a}@{}", i % 9),
                    3 => format!("{a}_{b}"),
                    _ => format!("{b}{i}"),
                };
                let desc = (0..8).map(|_| W[next() as usize % W.len()]).collect::<Vec<_>>().join(" ");
                Pkg { name, cask: i % 4 == 0, title: format!("{a} {b}"), desc, version: "1.0".into(), ..Default::default() }.with_hay()
            })
            .collect()
    }

    fn stats(mut v: Vec<f64>) -> String {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let p = |q: f64| v[((v.len() as f64 * q) as usize).min(v.len() - 1)];
        format!("mediana {:.3} ms · p95 {:.3} ms · max {:.3} ms (n={})", p(0.5), p(0.95), v[v.len() - 1], v.len())
    }

    #[test]
    #[ignore]
    fn perf_search_filter_and_render_on_15k_packages() {
        let mut a = app();
        a.catalog = synthetic(15_000);
        a.installed = a.catalog.iter().step_by(40).map(App::key).collect();
        println!("pacchetti: {} (hay totale {} KB)", a.catalog.len(), a.catalog.iter().map(|p| p.hay.len()).sum::<usize>() / 1024);
        for q in ["", "a", "py", "node", "lib", "server", "zzzzq"] {
            a.query = q.into();
            let mut t = vec![];
            let mut hits = 0;
            for _ in 0..300 {
                let s = std::time::Instant::now();
                hits = a.visible().len();
                t.push(s.elapsed().as_secs_f64() * 1e3);
            }
            println!("filtro   {q:>7?} → {hits:>5} risultati: {}", stats(t));
        }
        for (w, h) in [(1280.0, 800.0), (720.0, 480.0)] {
            let ctx = egui::Context::default();
            theme::install(&ctx, ThemePref::Light);
            let run = |a: &mut App| {
                let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))), ..Default::default() };
                let s = std::time::Instant::now();
                let mut o = ctx.run_ui(raw, |ui| {
                    render(a, ui);
                });
                o.textures_delta.clear();
                s.elapsed().as_secs_f64() * 1e3
            };
            a.query = String::new();
            (0..10).for_each(|_| _ = run(&mut a));
            let hit: Vec<f64> = (0..300).map(|_| run(&mut a)).collect();
            println!("render {w}×{h}, cache colpita (solo disegno): {}", stats(hit));
            let miss: Vec<f64> = (0..300)
                .map(|i| {
                    a.query = if i % 2 == 0 { "py".into() } else { "node".into() };
                    run(&mut a)
                })
                .collect();
            println!("render {w}×{h}, query cambiata (filtro + disegno): {}", stats(miss));
        }
    }
}
