use super::icons::Icon;
use super::theme::{self, Palette};
use super::widgets::{self, Btn};
use super::{banners, risk_label, search_id};
use crate::app::{App, Content, Intent, Kind, Section, Shelf, ShelfKind, Tab};
use crate::catalog::{Level, Pkg};
use crate::category::Category;
use crate::i18n::t;
use eframe::egui::{self, CursorIcon, FontId, RichText, Sense, WidgetInfo, WidgetType, pos2, text::LayoutJob, vec2};

fn title(section: Section) -> &'static str {
    match section {
        Section::Browse => t("Scopri", "Discover"),
        Section::Installed => t("Le mie app", "My apps"),
        Section::Updates => t("Aggiornamenti", "Updates"),
        Section::Services => t("Servizi", "Services"),
        Section::Log => "Log",
        Section::Settings => t("Impostazioni", "Settings"),
        Section::Help => t("Guida", "Guide"),
    }
}

/// "1 risultato" / "N risultati" next to the page title.
pub fn count_text(n: usize) -> String {
    // thousands separator: 7.808 in Italian, 7,808 in English
    let (digits, sep) = (n.to_string(), if crate::i18n::en() { ',' } else { '.' });
    let mut s = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            s.push(sep);
        }
        s.push(c);
    }
    format!("{s} {}", if n == 1 { t("pacchetto", "package") } else { t("pacchetti", "packages") })
}

/// What the "Aggiorna tutto" button will really touch versus what the list can show.
/// `global` is every update Homebrew knows about (what `brew upgrade` upgrades); `hidden` are the ones of formulae
/// while formulae are not shown (the top bar counts only what is shown).
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct UpdateScope {
    pub global: usize,
    pub shown: usize,
}

impl UpdateScope {
    pub fn hidden(&self) -> usize {
        self.global.saturating_sub(self.shown)
    }
}

fn updates_word(n: usize) -> &'static str {
    if n == 1 { t("aggiornamento", "update") } else { t("aggiornamenti", "updates") }
}

/// Text next to the page title: the visible rows, and in Updates how they relate to the global total.
pub fn title_count(section: Section, visible: usize, scope: UpdateScope) -> String {
    if section == Section::Updates && visible < scope.global {
        crate::tf!("{visible} di {} {}", "{visible} of {} {}", scope.global, updates_word(scope.global))
    } else {
        count_text(visible)
    }
}

/// Tooltip of "Aggiorna tutto": it says what the command covers and why the list may show fewer.
pub fn upgrade_hint(section: Section, visible: usize, scope: UpdateScope) -> String {
    let (n, word) = (scope.global, updates_word(scope.global));
    let mut s =
        crate::tf!("Aggiorna tutto ciò che Homebrew può aggiornare: {n} {word} in totale.", "Updates everything Homebrew can update: {n} {word} in total.");
    if scope.hidden() > 0 {
        s += &if crate::i18n::en() {
            format!(" {} of command-line tools not shown (Settings > “Also show command-line tools”).", scope.hidden())
        } else {
            format!(
                " {} di strumenti non mostrat{} (Impostazioni > «Mostra anche gli strumenti da terminale»).",
                scope.hidden(),
                if scope.hidden() == 1 { "o" } else { "i" }
            )
        };
    }
    if section == Section::Updates && visible < scope.shown {
        s += &crate::tf!(" Con i filtri attuali ne vedi {visible}.", " With the current filters you see {visible}.");
    }
    s
}

/// Toolbar (title, search, filters, bulk actions), banners and the list or its empty state.
pub fn page(ui: &mut egui::Ui, app: &App, vis: &[usize], out: &mut Vec<Intent>) {
    let p = theme::of(ui);
    let section = app.section();
    let scope = UpdateScope { global: app.outdated.len(), shown: app.count(&app.outdated) };
    ui.horizontal(|ui| {
        if section == Section::Browse && app.cat.is_some() && widgets::back_button(ui, title(section)).clicked() {
            out.push(Intent::SetCategory(None));
        }
        let title = app.cat.filter(|_| section == Section::Browse).map_or_else(|| title(section), |c| c.label());
        ui.label(RichText::new(title).size(crate::ui::theme::T_TITLE).strong().family(crate::ui::theme::medium()));
        ui.label(RichText::new(title_count(section, vis.len(), scope)).size(crate::ui::theme::T_SECONDARY).color(p.weak));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if section == Section::Updates {
                // brew upgrade refreshes the index itself when it is stale, so a stale outdated list is fine
                let n = app.upgradable().count();
                if n > 0 {
                    ui.add_enabled_ui(!app.busy && !app.offline(), |ui| {
                        let r = widgets::button(ui, &crate::tf!("Aggiorna tutto ({n})", "Update all ({n})"), Btn::Primary)
                            .on_disabled_hover_text(super::offline_tip());
                        if r.clicked() {
                            out.push(Intent::UpgradeAll);
                        }
                        if !app.picked.is_empty()
                            && widgets::button(ui, &crate::tf!("Aggiorna selezionati ({})", "Update selected ({})", app.picked.len()), Btn::Secondary).clicked()
                        {
                            out.push(Intent::UpgradeSelected);
                        }
                        // built only while hovered
                        r.on_hover_ui(|ui| {
                            ui.set_max_width(320.0);
                            ui.label(upgrade_hint(section, vis.len(), scope));
                        });
                    });
                }
            } else if section == Section::Installed {
                let sorts = [(false, t("Ordina per nome", "Sort by name")), (true, t("Nome (Z-A)", "Name (Z-A)"))];
                egui::ComboBox::from_id_salt("sort").selected_text(sorts[app.sort_desc as usize].1).show_ui(ui, |ui| {
                    for (d, label) in sorts {
                        if ui.selectable_label(app.sort_desc == d, label).clicked() {
                            out.push(Intent::SetSortDesc(d));
                        }
                    }
                });
            } else if app.show_formulae && app.tab != Tab::Leaves {
                let kinds = [(Kind::All, t("Tutti i pacchetti", "All packages")), (Kind::Casks, "App"), (Kind::Formulae, t("Strumenti", "Tools"))];
                egui::ComboBox::from_id_salt("kind").selected_text(kinds.iter().find(|k| k.0 == app.kind).map_or("", |k| k.1)).show_ui(ui, |ui| {
                    for (k, label) in kinds {
                        if ui.selectable_label(app.kind == k, label).clicked() {
                            out.push(Intent::SetKind(k));
                        }
                    }
                });
            }
            // offline the banner's "Riprova" retries the catalog; "Ricarica" also needs the network for brew update
            ui.add_enabled_ui(!app.busy && !app.loading && !app.offline(), |ui| {
                let r = widgets::button(ui, t("Ricarica", "Reload"), Btn::Secondary)
                    .on_hover_text(t("Ricarica catalogo e indice Homebrew", "Reload the catalog and Homebrew's index"));
                if r.on_disabled_hover_text(super::offline_tip()).clicked() {
                    out.push(Intent::Reload);
                }
            });
        });
    });
    if let Some(q) = widgets::search_field(ui, &app.query, search_id()) {
        out.push(Intent::Search(q));
    }
    // without formulae "All" would be the only Installed chip: a filter with nothing to choose from, so no row at all
    let chips = section == Section::Browse || (section == Section::Installed && app.show_formulae);
    if chips {
        ui.horizontal_wrapped(|ui| {
            if section == Section::Browse {
                if widgets::chip(ui, t("Tutti", "All"), !app.fav_only && app.cat.is_none()).clicked() {
                    out.push(Intent::SetFavOnly(false));
                    out.push(Intent::SetCategory(None));
                }
                if widgets::chip(ui, &crate::tf!("Preferiti ({})", "Favourites ({})", app.favorites.len()), app.fav_only).clicked() {
                    out.push(Intent::SetFavOnly(true));
                }
                for c in Category::ALL {
                    let on = app.cat == Some(c);
                    if widgets::chip_with(ui, c.label(), on, Some(theme::label_colors(c).0)).clicked() {
                        out.push(Intent::SetCategory((!on).then_some(c)));
                    }
                }
            }
            if section == Section::Installed {
                let mine = app.vis_cache.as_ref().map_or(0, |c| c.mine);
                if widgets::chip(ui, &crate::tf!("Installati da te ({mine})", "Installed by you ({mine})"), app.tab == Tab::Leaves).clicked() {
                    out.push(Intent::SetTab(Tab::Leaves));
                }
                if widgets::chip(ui, t("Tutti", "All"), app.tab == Tab::Installed).clicked() {
                    out.push(Intent::SetTab(Tab::Installed));
                }
            }
        });
    }
    if section == Section::Updates && !app.hidden.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t("Ignorati:", "Ignored:")).size(theme::T_SECONDARY).color(p.weak));
            for k in &app.hidden {
                if widgets::chip(ui, &format!("{} ×", k.1), false)
                    .on_hover_text(t("Ripristina: torna tra gli aggiornamenti", "Restore: back among the updates"))
                    .clicked()
                {
                    out.push(Intent::Unignore(k.clone()));
                }
            }
        });
    }
    banners(ui, app, out);
    let home = section == Section::Browse && app.query.is_empty() && app.cat.is_none() && !app.fav_only;
    if home {
        highlights(ui, app, out);
        // only when there is something to rank by
        if app.catalog.iter().any(|p| p.installs > 0) {
            ui.add_space(theme::S2);
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("I più installati", "Most installed")).size(theme::T_BODY).strong().family(theme::medium()));
                ui.label(RichText::new(t("ultimi 30 giorni", "last 30 days")).size(theme::T_SECONDARY).color(p.weak));
            });
        }
    }
    ui.add_space(theme::S1);
    match app.content(vis.len()) {
        Content::List if section == Section::Updates => list(ui, app, vis, &p, out),
        Content::List => cards(ui, app, vis, &p, out),
        Content::Loading => {
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                widgets::activity_bar(ui, 160.0);
                ui.add_space(theme::S2);
                ui.label(RichText::new(t("Caricamento catalogo…", "Loading the catalog…")).size(theme::T_BODY).color(p.weak));
                ui.label(
                    RichText::new(t("Leggo l'elenco dei pacchetti Homebrew.", "Reading the list of Homebrew packages.")).size(theme::T_SECONDARY).color(p.weak),
                );
            });
        }
        Content::CheckingUpdates => {
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                widgets::activity_bar(ui, 160.0);
                ui.add_space(theme::S2);
                ui.label(RichText::new(t("Controllo aggiornamenti…", "Checking for updates…")).size(theme::T_BODY).color(p.weak));
                ui.label(
                    RichText::new(t("Aggiorno l'indice di Homebrew, ci vuole qualche secondo.", "Updating the Homebrew index, it takes a few seconds."))
                        .size(theme::T_SECONDARY)
                        .color(p.weak),
                );
            });
        }
        Content::NoMatches if app.fav_only && app.query.trim().is_empty() => {
            widgets::empty_state(
                ui,
                Icon::StarFilled,
                t("Nessun preferito", "No favourites"),
                t("Premi la stella su un pacchetto per ritrovarlo qui.", "Press the star on a package to find it here."),
            );
        }
        Content::NoMatches => {
            widgets::empty_state(
                ui,
                Icon::Search,
                &crate::tf!("Nessun risultato per «{}»", "No results for “{}”", app.query.trim()),
                t("Prova un altro termine o cambia i filtri.", "Try another term or change the filters."),
            );
            if !app.query.is_empty() {
                ui.vertical_centered(|ui| {
                    if widgets::button(ui, t("Cancella ricerca", "Clear search"), Btn::Secondary).clicked() {
                        out.push(Intent::Search(String::new()));
                    }
                });
            }
        }
        Content::NothingInstalled => widgets::empty_state(
            ui,
            Icon::Package,
            t("Non hai ancora installato nulla", "Nothing installed yet"),
            t("Cerca un pacchetto in Sfoglia e premi Installa.", "Find a package in Browse and press Install."),
        ),
        Content::AllUpToDate if scope.global > 0 => widgets::empty_state(
            ui,
            Icon::Info,
            t("Aggiornamenti non mostrati", "Updates not shown"),
            &if crate::i18n::en() {
                let (be, them) = if scope.global == 1 { ("is", "it") } else { ("are", "them") };
                format!(
                    "There {be} {} {} of command-line tools, which are not shown. Turn on “Also show command-line tools” in Settings to see {them}: “Update all” includes {them} anyway.",
                    scope.global,
                    updates_word(scope.global),
                )
            } else {
                format!(
                    "Ci {} {} {} di strumenti, che non sono mostrati. Attiva «Mostra anche gli strumenti da terminale» in Impostazioni per vederl{}: «Aggiorna tutto» {} include comunque.",
                    if scope.global == 1 { "è" } else { "sono" },
                    scope.global,
                    updates_word(scope.global),
                    if scope.global == 1 { "o" } else { "i" },
                    if scope.global == 1 { "lo" } else { "li" },
                )
            },
        ),
        Content::AllUpToDate => widgets::empty_state(
            ui,
            Icon::Installed,
            t("Tutto aggiornato", "Everything is up to date"),
            t("Nessun pacchetto ha aggiornamenti disponibili.", "No package has updates available."),
        ),
        Content::EmptyCatalog => widgets::empty_state(
            ui,
            Icon::Info,
            t("Catalogo non disponibile", "Catalog unavailable"),
            t("Controlla la connessione e premi Riprova.", "Check the connection and press Retry."),
        ),
        Content::NoServices => widgets::empty_state(
            ui,
            Icon::Services,
            t("Nessun servizio", "No services"),
            t("Nessun servizio Homebrew installato (o brew services non è disponibile).", "No Homebrew service installed (or brew services is unavailable)."),
        ),
    }
}

fn elided(painter: &egui::Painter, text: &str, font: FontId, color: egui::Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    painter.layout_job(job)
}

fn row_h(app: &App) -> f32 {
    if app.compact { 48.0 } else { theme::ROW_H }
}

fn card_h(app: &App) -> f32 {
    if app.compact { 152.0 } else { 200.0 }
}

/// Cards side by side: at most three, so that the six of a home shelf always fill whole rows.
fn columns(width: f32) -> usize {
    (((width + theme::S3) / (270.0 + theme::S3)) as usize).clamp(1, 3)
}

/// The visible packages as cards: in titled shelves when there are any, else one virtualised grid.
fn cards(ui: &mut egui::Ui, app: &App, vis: &[usize], p: &Palette, out: &mut Vec<Intent>) {
    ui.spacing_mut().item_spacing.y = theme::S3;
    let shelves = app.vis_cache.as_ref().map(|c| c.shelves.clone()).unwrap_or_default();
    let area = egui::ScrollArea::vertical().auto_shrink(false);
    if shelves.is_empty() {
        let cols = columns(ui.available_width());
        area.show_rows(ui, card_h(app), vis.len().div_ceil(cols), |ui, range| {
            for ids in vis[range.start * cols..(range.end * cols).min(vis.len())].chunks(cols) {
                card_row(ui, app, 0, ids, cols, p, out);
            }
        });
        return;
    }
    area.show(ui, |ui| {
        let cols = columns(ui.available_width());
        for (n, shelf) in shelves.iter().enumerate() {
            shelf_header(ui, shelf);
            for ids in shelf.items.chunks(cols) {
                card_row(ui, app, n, ids, cols, p, out);
            }
        }
    });
}

/// What matters most, above the categories: pending updates and installed packages to check.
fn highlights(ui: &mut egui::Ui, app: &App, out: &mut Vec<Intent>) {
    let updates = app.count(&app.outdated);
    if updates > 0 {
        let title = if updates == 1 {
            t("1 aggiornamento disponibile", "1 update available").to_string()
        } else {
            crate::tf!("{updates} aggiornamenti disponibili", "{updates} updates available")
        };
        let ready = !app.busy && !app.offline() && app.upgradable().next().is_some();
        let actions: &[&str] = if ready { &[t("Aggiorna tutto", "Update all"), t("Vedi", "Show")] } else { &[t("Vedi", "Show")] };
        if let Some(i) = widgets::banner(ui, Level::Ok, &title, None, actions) {
            out.push(if ready && i == 0 { Intent::UpgradeAll } else { Intent::Section(Section::Updates) });
        }
    }
    let review = app.vis_cache.as_ref().map_or(0, |c| c.review);
    if review > 0 {
        let title = if review == 1 {
            t("1 app installata da controllare", "1 installed app to check").to_string()
        } else {
            crate::tf!("{review} app installate da controllare", "{review} installed apps to check")
        };
        if widgets::banner(ui, Level::Warn, &title, None, &[t("Vedi", "Show")]).is_some() {
            out.push(Intent::Section(Section::Installed));
        }
    }
}

fn shelf_header(ui: &mut egui::Ui, shelf: &Shelf) {
    ui.add_space(theme::S2);
    ui.horizontal(|ui| {
        let title = match shelf.kind {
            ShelfKind::Review => t("Da controllare", "To check"),
            ShelfKind::Category(c) => c.label(),
        };
        ui.label(RichText::new(title).size(theme::T_BODY).strong().family(crate::ui::theme::medium()));
        ui.label(RichText::new(shelf.total.to_string()).size(theme::T_SECONDARY).color(theme::of(ui).weak));
    });
}

/// `shelf` keeps the ids of the cards of different groups apart.
fn card_row(ui: &mut egui::Ui, app: &App, shelf: usize, ids: &[usize], cols: usize, p: &Palette, out: &mut Vec<Intent>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), card_h(app)), Sense::hover());
    let w = (rect.width() - theme::S3 * (cols - 1) as f32) / cols as f32;
    // a detached child: widgets placed inside a card must not move the page's cursor
    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(rect));
    for (k, &i) in ids.iter().enumerate() {
        let at = egui::Rect::from_min_size(rect.min + vec2(k as f32 * (w + theme::S3), 0.0), vec2(w, rect.height()));
        if ui.is_rect_visible(at) {
            // never from the position: it changes while scrolling, and an open menu would be lost
            ui.push_id((shelf, i), |ui| card(ui, app, i, at, p, out));
        }
    }
}

/// The name a person knows it by: an app's display name, else the package name. A variant ("x@beta") shares
/// that display name with the original, so it keeps the package name.
fn shown_name(pkg: &Pkg) -> &str {
    if pkg.cask && !pkg.title.is_empty() && !pkg.name.contains('@') { &pkg.title } else { &pkg.name }
}

/// The coloured head of a card.
fn band_h(app: &App) -> f32 {
    if app.compact { 80.0 } else { 100.0 }
}

/// "513959" as people write it.
fn grouped(n: u32, sep: char) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (k, d) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(d);
    }
    out
}

/// A small label at `x`, growing to the right; returns where the next one starts.
fn tag(painter: &egui::Painter, text: &str, color: egui::Color32, x: f32, y: f32) -> f32 {
    let g = painter.layout_no_wrap(text.to_string(), FontId::proportional(theme::T_SECONDARY), color);
    let b = egui::Rect::from_min_size(pos2(x, y - g.size().y / 2.0 - 2.0), g.size() + vec2(16.0, 4.0));
    painter.rect_filled(b, theme::R_PILL, theme::tint(color, 0.10));
    painter.galley(b.min + vec2(8.0, 2.0), g, color);
    b.right() + 6.0
}

/// A label in the category's colour (icon, rank, name), then description, state and the one action.
fn card(ui: &mut egui::Ui, app: &App, i: usize, rect: egui::Rect, p: &Palette, out: &mut Vec<Intent>) {
    let pkg = &app.catalog[i];
    let key = App::key(pkg);
    let r = ui.interact(rect, ui.id().with("card"), Sense::click());
    let (outdated, installed) = (app.outdated.contains(&key), app.installed.contains(&key));
    let risk = risk_label(&app.risks(pkg), p);
    let painter = &ui.painter().clone(); // a copy: `row_controls` below needs `ui` mutably
    painter.rect_filled(rect, theme::R_CARD, p.card);
    if app.selected == Some(i) || r.hovered() {
        painter.rect_filled(rect, theme::R_CARD, theme::tint(p.text, 0.05));
    }
    let (fill, ink) = theme::label_colors(pkg.category);
    let band = egui::Rect::from_min_size(rect.min, vec2(rect.width(), band_h(app)));
    painter.rect_filled(band, egui::CornerRadius { nw: theme::R_CARD, ne: theme::R_CARD, sw: 0, se: 0 }, fill);
    let ar = if app.compact { 14.0 } else { 18.0 };
    let badge = egui::Rect::from_min_size(rect.min + vec2(theme::S3, theme::S3), vec2(ar * 2.0, ar * 2.0));
    painter.rect_filled(badge.expand(3.0), theme::R_CONTROL, egui::Color32::WHITE);
    widgets::paint_pkg_icon(painter, badge.center(), ar, &pkg.name, app.icon(pkg));
    if let Some(d) = app.icon_wanted(pkg) {
        out.push(Intent::WantIcon(d));
    }
    if pkg.rank > 0 && app.tab == Tab::Browse {
        let rank = painter.layout_no_wrap(format!("n. {}", pkg.rank), FontId::new(theme::T_SECONDARY, theme::medium()), ink);
        painter.galley(pos2(badge.right() + theme::S3, badge.center().y - rank.size().y / 2.0), rank, ink);
    }
    let top = egui::Rect::from_min_size(rect.min + vec2(0.0, theme::S1), vec2(rect.width(), theme::CONTROL_H + 8.0));
    row_controls(ui, app, i, top, Some(ink), out);
    let name = elided(painter, shown_name(pkg), FontId::new(theme::T_TITLE, theme::display()), ink, rect.width() - 2.0 * theme::S3);
    painter.galley(pos2(rect.left() + theme::S3, band.bottom() - theme::S2 - name.size().y), name, ink);
    if app.show_desc {
        let desc = if pkg.desc.is_empty() { t("Nessuna descrizione", "No description") } else { pkg.desc.as_str() };
        let mut job = LayoutJob::simple_singleline(desc.to_owned(), FontId::proportional(theme::T_SECONDARY), p.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 2.0 * theme::S3).max(10.0));
        // a compact card has room for one line only
        job.wrap.max_rows = if app.compact { 1 } else { 2 };
        job.wrap.break_anywhere = false;
        painter.galley(pos2(rect.left() + theme::S3, band.bottom() + theme::S2), painter.layout_job(job), p.text);
    }
    let y = rect.bottom() - theme::S2 - theme::CONTROL_H / 2.0;
    let mut x = rect.left() + theme::S3;
    if let Some((text, color)) = risk {
        x = tag(painter, text, color, x, y);
    }
    if app.missing.contains(&key) {
        x = tag(painter, t("App non trovata", "App not found"), p.warning, x, y);
    } else if outdated {
        x = tag(painter, t("Aggiornabile", "Update available"), p.warning, x, y);
    }
    if !pkg.cask && app.pinned.contains(&pkg.name) {
        x = tag(painter, t("Bloccato", "Pinned"), p.weak, x, y);
    }
    if !pkg.cask {
        x = tag(painter, t("Strumento", "Tool"), p.weak, x, y);
    }
    let mut right = card_action(ui, app, i, rect, out);
    // nothing to do with it: say that it is there, where the button would be
    if right == rect.right() && installed && app.tab == Tab::Browse {
        let g = painter.layout_no_wrap(t("Installato", "Installed").to_string(), FontId::proportional(theme::T_SECONDARY), p.success);
        right -= theme::S3 + g.size().x;
        painter.galley(pos2(right, y - g.size().y / 2.0), g, p.success);
    }
    // the version among your apps, else how many installed it; long versions are elided, the detail page has them whole
    let fact = if app.section() == Section::Installed {
        app.installed_ver.get(&key).unwrap_or(&pkg.version).clone()
    } else if pkg.installs > 0 {
        let n = grouped(pkg.installs, t(".", ",").chars().next().unwrap_or(' '));
        crate::tf!("{n} installazioni", "{n} installs")
    } else {
        String::new()
    };
    let room = (right - x - theme::S3).min(150.0);
    if room > 40.0 && !fact.is_empty() {
        let g = elided(painter, &fact, FontId::proportional(theme::T_SECONDARY), p.weak, room);
        painter.galley(pos2(x, y - g.size().y / 2.0), g, p.weak);
    }
    widgets::focus_ring(ui, &r, rect, p);
    let state = if outdated {
        t(", aggiornabile", ", update available")
    } else if installed {
        t(", installato", ", installed")
    } else {
        ""
    };
    let risk = risk.map_or_else(String::new, |(text, _)| format!(", {}", text.to_lowercase()));
    let label = format!("{}{state}{risk}", pkg.name);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        out.push(Intent::Select(i));
    }
}

/// The one thing to do with a package, bottom right of its card: install it, or open it.
/// Returns the left edge of the button (`rect.right()` when there is none).
fn card_action(ui: &mut egui::Ui, app: &App, i: usize, rect: egui::Rect, out: &mut Vec<Intent>) -> f32 {
    let pkg = &app.catalog[i];
    let name = shown_name(pkg);
    let (label, about, kind, intent) = if !app.installed.contains(&App::key(pkg)) {
        if pkg.disabled {
            return rect.right();
        }
        (t("Installa", "Install"), crate::tf!("Installa {name}", "Install {name}"), Btn::Primary, Intent::Install(i))
    } else if pkg.cask && app.apps.contains_key(&pkg.name) {
        (t("Apri", "Open"), crate::tf!("Apri {name}", "Open {name}"), Btn::Secondary, Intent::Open(i))
    } else {
        return rect.right();
    };
    // opening needs neither the network nor a free Homebrew
    let ready = matches!(intent, Intent::Open(_)) || (!app.busy && !app.offline());
    let at = rect.shrink(theme::S2);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::right_to_left(egui::Align::BOTTOM)));
    child.add_enabled_ui(ready, |ui| {
        let r = widgets::button(ui, label, kind);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ready, &about));
        if r.on_disabled_hover_text(super::offline_tip()).clicked() {
            out.push(intent);
        }
    });
    child.min_rect().left()
}

/// One virtualised row of Aggiornamenti: tick box, avatar, name, description, versions and buttons.
fn row(ui: &mut egui::Ui, app: &App, i: usize, p: &Palette, out: &mut Vec<Intent>) {
    let pkg = &app.catalog[i];
    let key = App::key(pkg);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), row_h(app)), Sense::click());
    let selected = app.selected == Some(i);
    if ui.is_rect_visible(rect) {
        let painter = &ui.painter().clone(); // a copy: `row_controls` below needs `ui` mutably
        let inner = rect.shrink2(vec2(0.0, 2.0));
        // selection and hover are neutral washes, like the top bar's
        if selected {
            painter.rect_filled(inner, theme::R_CONTROL, theme::tint(p.text, 0.09));
        } else if r.hovered() {
            painter.rect_filled(inner, theme::R_CONTROL, theme::tint(p.text, 0.05));
        }
        let ar = if app.compact { 12.0 } else { 17.0 };
        // a tick box sits before the icon (not for an app that can't be upgraded)
        let tick = 30.0;
        if !app.missing.contains(&key) {
            let at = egui::Rect::from_min_size(pos2(inner.left() + 8.0, inner.top()), vec2(26.0, inner.height()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                let mut on = app.picked.contains(&key);
                if widgets::checkbox(ui, &mut on, "").changed() {
                    out.push(Intent::ToggleUpdate(i));
                }
            });
        }
        widgets::paint_pkg_icon(painter, pos2(inner.left() + tick + 12.0 + ar, inner.center().y), ar, &pkg.name, app.icon(pkg));
        if let Some(d) = app.icon_wanted(pkg) {
            out.push(Intent::WantIcon(d));
        }
        // the controls' width varies (long versions, "si aggiorna da sola"), so the text stops where they start
        let mut x = row_controls(ui, app, i, inner, None, out);
        let mut label_left = |text: &str, color: egui::Color32| {
            let g = painter.layout_no_wrap(text.to_string(), FontId::proportional(theme::T_SECONDARY), color);
            x -= g.size().x + 22.0;
            tag(painter, text, color, x, inner.center().y);
        };
        if let Some((text, color)) = risk_label(&app.risks(pkg), p) {
            label_left(text, color);
        }
        if !pkg.cask {
            label_left(t("Strumento", "Tool"), p.weak);
        }
        let text_x = inner.left() + tick + 24.0 + ar * 2.0 + 4.0;
        let name_color = if app.favorites.contains(&key) { p.fav } else { p.text };
        let name = elided(painter, shown_name(pkg), FontId::proportional(theme::T_BODY), name_color, x - text_x - 8.0);
        // name and description are centred as one block
        let name_y = if app.show_desc { (inner.height() - name.size().y - 18.0) / 2.0 } else { (inner.height() - name.size().y) / 2.0 };
        let desc_y = name_y + name.size().y + 1.0;
        painter.galley(pos2(text_x, inner.top() + name_y), name.clone(), name_color);
        if app.show_desc {
            let desc = if pkg.desc.is_empty() { t("Nessuna descrizione", "No description") } else { pkg.desc.as_str() };
            let g = elided(painter, desc, FontId::proportional(theme::T_SECONDARY), p.weak, x - text_x - 8.0);
            painter.galley(pos2(text_x, inner.top() + desc_y), g, p.weak);
        }
        widgets::focus_ring(ui, &r, inner, p);
    }
    let label = format!("{}{}", pkg.name, t(", aggiornabile", ", update available"));
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        out.push(Intent::Select(i));
    }
}

/// Controls drawn on top of a row: "…" menu (Installed) or old→new version, "Aggiorna" and a menu (Updates).
/// Returns the left edge of what was drawn (`inner.right()` when nothing was).
/// `on` is the text colour of the coloured surface they sit on, if any.
fn row_controls(ui: &mut egui::Ui, app: &App, i: usize, inner: egui::Rect, on: Option<egui::Color32>, out: &mut Vec<Intent>) -> f32 {
    let on = on.unwrap_or(theme::of(ui).text);
    let section = app.section();
    let pkg = &app.catalog[i];
    let fav = app.favorites.contains(&App::key(pkg));
    let rect = inner.shrink2(vec2(6.0, 4.0));
    let star = |ui: &mut egui::Ui, out: &mut Vec<Intent>| {
        // the name tells the stars of a page apart for VoiceOver
        let name = shown_name(pkg);
        let (icon, tip) = if fav {
            (Icon::StarFilled, crate::tf!("Rimuovi {name} dai preferiti", "Remove {name} from favourites"))
        } else {
            (Icon::Star, crate::tf!("Aggiungi {name} ai preferiti", "Add {name} to favourites"))
        };
        if widgets::icon_button_in(ui, icon, &tip, on).clicked() {
            out.push(Intent::ToggleFavorite(i));
        }
    };
    let menu = |ui: &mut egui::Ui, out: &mut Vec<Intent>, label: &str| {
        widgets::ghost(ui.style_mut());
        let r = ui
            .menu_button(RichText::new(label).color(on), |ui| {
                if ui.button(t("Dettagli", "Details")).clicked() {
                    out.push(Intent::Select(i));
                    ui.close();
                }
                if !pkg.homepage.is_empty() && ui.button(t("Apri sito web", "Open website")).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&pkg.homepage));
                    ui.close();
                }
                if section == Section::Updates
                    && ui
                        .button(t("Ignora questa versione", "Ignore this version"))
                        .on_hover_text(t(
                            "Sparisce dagli aggiornamenti finché non esce una versione più nuova",
                            "It leaves the updates until a newer version is out",
                        ))
                        .clicked()
                {
                    out.push(Intent::IgnoreUpdate(i));
                    ui.close();
                }
            })
            .response
            .on_hover_text(t("Altre azioni", "More actions"));
        let about = crate::tf!("Altre azioni per {}", "More actions for {}", shown_name(pkg));
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &about));
    };
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        if section != Section::Browse {
            menu(ui, out, "…");
        }
        star(ui, out);
        if section == Section::Updates {
            let greedy = app.greedy.contains(&App::key(pkg));
            if app.missing.contains(&App::key(pkg)) {
                // brew would fail with "App source ... is not there": say why instead of offering a button that can't work
                ui.label(RichText::new(t("app non trovata", "app not found")).size(theme::T_SECONDARY).color(theme::of(ui).warning))
                    .on_hover_text(App::missing_reason());
            } else {
                ui.add_enabled_ui(!app.busy && !app.offline(), |ui| {
                    // an app that updates itself is most likely current already: the button reinstalls it
                    let (label, tip) = if greedy {
                        (
                            t("Reinstalla", "Reinstall"),
                            t(
                                "Scarica di nuovo l'ultima versione: utile se l'aggiornamento automatico non ha funzionato",
                                "Downloads the latest version again: useful if the automatic update did not work",
                            ),
                        )
                    } else {
                        (t("Aggiorna", "Update"), t("Aggiorna alla nuova versione", "Update to the new version"))
                    };
                    if widgets::button(ui, label, Btn::Secondary).on_hover_text(tip).on_disabled_hover_text(super::offline_tip()).clicked() {
                        out.push(Intent::Upgrade(i));
                    }
                });
            }
            if greedy {
                ui.label(RichText::new(t("si aggiorna da sola", "updates itself")).size(theme::T_SECONDARY).color(theme::of(ui).weak));
            }
            if let Some((old, new)) = app.outdated_ver.get(&App::key(pkg)) {
                let p = theme::of(ui);
                // right-to-left layout: new, arrow, old; the arrow is painted because the bundled fonts lack "→"
                // casks can carry "<version>,<sha>": clip it so the row's text isn't pushed under the avatar
                // tighter on self-updating rows, which also carry the "si aggiorna da sola" label
                let max = if greedy { 12 } else { 24 };
                let t = |v: &str| {
                    let short: String = if v.chars().count() > max { v.chars().take(max - 1).chain(['…']).collect() } else { v.to_owned() };
                    RichText::new(short).size(theme::T_SECONDARY).color(p.accent)
                };
                ui.label(t(new)).on_hover_text(new);
                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                let (c, h, st) = (r.center(), 4.0, egui::Stroke::new(1.4, p.accent));
                ui.painter().line_segment([c - egui::vec2(h, 0.0), c + egui::vec2(h, 0.0)], st);
                ui.painter().line_segment([c + egui::vec2(h, 0.0), c + egui::vec2(h - 3.0, -3.0)], st);
                ui.painter().line_segment([c + egui::vec2(h, 0.0), c + egui::vec2(h - 3.0, 3.0)], st);
                ui.label(t(old)).on_hover_text(old);
            }
        }
        ui.min_rect().left()
    })
    .inner
}

fn list(ui: &mut egui::Ui, app: &App, vis: &[usize], p: &Palette, out: &mut Vec<Intent>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, row_h(app), vis.len(), |ui, range| {
        for &i in &vis[range] {
            row(ui, app, i, p, out);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variant_is_not_shown_under_the_same_name_as_the_original() {
        let cask = |name: &str, title: &str| Pkg { cask: true, name: name.into(), title: title.into(), ..Default::default() };
        assert_eq!(shown_name(&cask("claude-code", "Claude Code")), "Claude Code");
        assert_eq!(shown_name(&cask("claude-code@latest", "Claude Code")), "claude-code@latest");
        assert_eq!(shown_name(&cask("plain", "")), "plain");
    }

    #[test]
    fn install_counts_are_grouped_by_thousands() {
        assert_eq!(grouped(0, '.'), "0");
        assert_eq!(grouped(999, '.'), "999");
        assert_eq!(grouped(1000, '.'), "1.000");
        assert_eq!(grouped(513959, ','), "513,959");
        assert_eq!(grouped(u32::MAX, '.'), "4.294.967.295");
    }

    #[test]
    fn the_result_counter_is_worded_and_pluralised() {
        assert_eq!(count_text(0), "0 pacchetti");
        assert_eq!(count_text(1), "1 pacchetto");
        assert_eq!(count_text(7808), "7.808 pacchetti");
    }

    #[test]
    fn the_title_separates_visible_rows_from_the_global_updates() {
        let one_hidden = UpdateScope { global: 1, shown: 0 };
        assert_eq!(title_count(Section::Updates, 0, one_hidden), "0 di 1 aggiornamento");
        assert_eq!(title_count(Section::Updates, 2, UpdateScope { global: 3, shown: 3 }), "2 di 3 aggiornamenti");
        assert_eq!(title_count(Section::Updates, 3, UpdateScope { global: 3, shown: 3 }), "3 pacchetti");
        assert_eq!(title_count(Section::Browse, 0, one_hidden), "0 pacchetti", "only Updates compares with the global total");
    }

    #[test]
    fn the_upgrade_hint_explains_hidden_and_filtered_updates_without_inventing_anything() {
        let all = UpdateScope { global: 3, shown: 3 };
        assert_eq!(upgrade_hint(Section::Browse, 9, all), "Aggiorna tutto ciò che Homebrew può aggiornare: 3 aggiornamenti in totale.");
        let hidden = UpdateScope { global: 1, shown: 0 };
        let t = upgrade_hint(Section::Updates, 0, hidden);
        assert!(t.contains("1 aggiornamento in totale") && t.contains("1 di strumenti non mostrato"), "{t}");
        let filtered = upgrade_hint(Section::Updates, 1, all);
        assert!(filtered.ends_with("Con i filtri attuali ne vedi 1."), "{filtered}");
        assert_eq!(UpdateScope { global: 0, shown: 0 }.hidden(), 0);
        assert_eq!(UpdateScope { global: 1, shown: 4 }.hidden(), 0, "never underflows");
    }
}
