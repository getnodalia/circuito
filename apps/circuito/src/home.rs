// SPDX-License-Identifier: MIT OR Apache-2.0
//! Home: what Circuito shows on launch. A first page starts any of the modules (schematic, board,
//! netlist) and lists what was opened last, here and in the rest of the suite; each module then has
//! a page of its own with its examples and its files. It is the Engineering suite's Home, as Torno,
//! Forja, Vortia and Ábaco draw it: a navigation island and the page beside it.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::{DateTime, Local, Timelike};
use circuito_app::commands::Cmd;
use circuito_app::document::{Module, Sample};
use circuito_app::i18n::{tr, trf};
use circuito_app::settings::Settings;
use egui::{Context, Ui};
use nodalia_suite::others::Others;
use nodalia_theme::engineering::home::{self as page, Document, File, Nav, Start};
use nodalia_theme::engineering::Look;
use nodalia_theme::for_egui::color;
use nodalia_theme::thumbs::Thumbs;

/// What Home asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum HomeAction {
    New,
    Sample(Sample),
    SampleBoard,
    BlankBoard,
    SampleDeck,
    Open,
    Recent(PathBuf),
    /// Show another page of Home (`None` is the first one).
    Page(Option<Module>),
    /// Leave Home for the circuit that was open.
    Back,
    Show(Cmd),
    /// Something could not be done, and why.
    Failed(String),
}

/// The ids of the navigation rows that are not a module.
const BACK: &str = "back";
const HOME: &str = "home";
const OPEN: &str = "open";
const PREFERENCES: &str = "preferences";
const SHORTCUTS: &str = "shortcuts";
const ABOUT: &str = "about";

/// The most recent files a page lists.
const RECENT_SHOWN: usize = 8;

/// A card that starts something: its drawing, its name, what it is and what it does.
struct Card {
    icon: &'static str,
    name: &'static str,
    detail: &'static str,
    action: HomeAction,
}

fn card(icon: &'static str, name: &'static str, detail: &'static str, action: HomeAction) -> Card {
    Card {
        icon,
        name,
        detail,
        action,
    }
}

/// The id of a module's navigation row.
fn id(m: Module) -> &'static str {
    match m {
        Module::Schematic => "schematic",
        Module::Board => "board",
        Module::Spice => "spice",
    }
}

/// What a module's page offers to start with.
fn starts_of(m: Module) -> Vec<Card> {
    match m {
        Module::Schematic => {
            let mut cards = vec![card(
                m.icon(),
                tr("New circuit"),
                tr("An empty sheet"),
                HomeAction::New,
            )];
            cards.extend(Sample::ALL.map(|s| {
                let icon = match s {
                    Sample::Amplifier => "signal-scope",
                    Sample::RcLowPass => "circuit-bode",
                    Sample::SeriesRlc => "circuit-transient",
                    Sample::Divider => "circuit-op-point",
                };
                card(icon, tr(s.label()), tr(s.detail()), HomeAction::Sample(s))
            }));
            cards
        }
        Module::Board => vec![
            card(
                m.icon(),
                tr("New board"),
                tr("Empty two-layer board"),
                HomeAction::BlankBoard,
            ),
            card(
                "circuit-rules",
                tr("Sample board"),
                tr("Layers, nets and findings"),
                HomeAction::SampleBoard,
            ),
        ],
        Module::Spice => vec![
            card(
                m.icon(),
                tr("Open a netlist"),
                tr("Read and run a netlist"),
                HomeAction::Open,
            ),
            card(
                "circuit-transient",
                tr("Sample netlist"),
                tr("RC filter, AC and transient"),
                HomeAction::SampleDeck,
            ),
        ],
    }
}

/// The first page's cards: one for each kind of work.
fn modules() -> Vec<Card> {
    Module::ALL
        .map(|m| {
            let action = match m {
                Module::Schematic => HomeAction::New,
                Module::Board => HomeAction::BlankBoard,
                Module::Spice => HomeAction::Page(Some(m)),
            };
            card(m.icon(), tr(m.label()), tr(m.detail()), action)
        })
        .into()
}

/// Every example, the board's and the netlist's last.
fn examples() -> Vec<Card> {
    Module::ALL
        .into_iter()
        .flat_map(|m| starts_of(m).into_iter().skip(1))
        .collect()
}

/// What Home keeps between frames.
#[derive(Default)]
pub struct State {
    /// The other apps of the suite. `None` keeps Home to Circuito, as in tests.
    suite: Option<Others>,
    /// The frame Home was last shown in: one that does not follow it is Home opening again.
    shown: Option<u64>,
    /// The module of each recent file, read again only when the list changes.
    kinds: (Vec<PathBuf>, Vec<Module>),
}

impl State {
    pub fn new() -> State {
        State {
            suite: Some(Others::new("circuito")),
            ..State::default()
        }
    }

    /// Once each frame Home is on screen.
    fn begin(&mut self, ctx: &Context, recent: &[PathBuf]) {
        let frame = ctx.cumulative_frame_nr();
        if let Some(suite) = &mut self.suite {
            if self.shown.is_some_and(|last| last + 1 < frame) {
                suite.ask_again();
            }
            let wake = ctx.clone();
            suite.poll(move || wake.request_repaint());
        }
        self.shown = Some(frame);
        if self.kinds.0 != recent {
            let kinds = recent.iter().map(|p| Module::of_path(p)).collect();
            self.kinds = (recent.to_vec(), kinds);
        }
    }
}

/// Tells the rest of the suite that `path` was opened.
pub fn note(path: &Path) {
    let now = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    Others::note("circuito", path, now);
}

/// A time a file has, as people say it, by the clock of this computer.
fn when(secs: u64, now: DateTime<Local>) -> String {
    let at = i64::try_from(secs)
        .ok()
        .and_then(|s| DateTime::from_timestamp(s, 0));
    let Some(at) = at.map(|at| at.with_timezone(&now.timezone())) else {
        return String::new();
    };
    let time = at.format("%H:%M").to_string();
    match (now.date_naive() - at.date_naive()).num_days() {
        0 => trf("Today, {}", &[&time]),
        1 => trf("Yesterday, {}", &[&time]),
        _ => at.format("%Y-%m-%d").to_string(),
    }
}

/// When a file last changed (empty when that can't be read).
fn modified(path: &Path, now: DateTime<Local>) -> String {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| when(d.as_secs(), now))
        .unwrap_or_default()
}

/// The folder of `path`, short: the person's own folder is `~`.
fn folder(path: &Path) -> String {
    let Some(dir) = path.parent() else {
        return String::new();
    };
    let own = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let own = std::env::var_os(own)
        .filter(|own| !own.is_empty())
        .map(PathBuf::from);
    match own.and_then(|own| dir.strip_prefix(own).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => dir.display().to_string(),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn greeting(hour: u32) -> &'static str {
    match hour {
        5..12 => tr("Good morning"),
        12..20 => tr("Good afternoon"),
        _ => tr("Good evening"),
    }
}

/// The icon of another app of the suite.
fn app_icon(ctx: &Context, id: &str) -> Option<egui::TextureId> {
    use nodalia_app_icon::{apps, Style};
    let art = match id {
        "torno" => &apps::TORNO,
        "forja" => &apps::FORJA,
        "vortia" => &apps::VORTIA,
        "abaco" => &apps::ABACO,
        "codigo" => &apps::CODIGO,
        _ => return None,
    };
    nodalia_app_icon::texture(ctx, art, Style::Face, 20.0).map(|icon| icon.id())
}

/// Draws Home over all of `ui`. `back` is whether there is work open to go back to.
pub fn home(
    ui: &mut Ui,
    look: &Look,
    state: &mut State,
    settings: &mut Settings,
    thumbs: &mut Thumbs,
    shown: Option<Module>,
    back: bool,
) -> Option<HomeAction> {
    state.begin(ui.ctx(), &settings.recent);
    thumbs.set_enabled(settings.recent_thumbnails);
    let item = |id, label, icon| Nav::Item {
        id,
        label,
        icon,
        count: "",
    };
    let mut nav = Vec::new();
    if back {
        nav.push(item(BACK, tr("Back"), "arrow-left"));
    }
    nav.push(item(HOME, tr("Home"), "home"));
    nav.push(Nav::Rule);
    nav.extend(Module::ALL.map(|m| item(id(m), tr(m.label()), m.icon())));
    let foot = [
        item(OPEN, tr("Open…"), "folder"),
        item(PREFERENCES, tr("Preferences"), "settings"),
        item(SHORTCUTS, tr("Keyboard shortcuts"), "keyboard"),
        item(ABOUT, tr("About Circuito"), "info"),
    ];
    let selected = shown.map_or(HOME, id);
    let mut action = None;
    let picked = page::show(
        ui,
        look,
        &nav,
        &foot,
        Some(selected),
        |_, _| {},
        |ui| {
            let cards = match shown {
                Some(module) => {
                    page::greeting(ui, look, tr(module.label()), tr(module.about()));
                    starts_of(module)
                }
                None => {
                    let line = tr("Start a circuit or pick up where you left off.");
                    page::greeting(ui, look, greeting(Local::now().hour()), line);
                    modules()
                }
            };
            action = starts(ui, look, tr("New"), cards);
            // Before there is anything to go back to, Home offers something to look at.
            if shown.is_none() && state.kinds.0.is_empty() {
                action = starts(ui, look, tr("Examples"), examples()).or(action.take());
            }
            action = recents(ui, look, state, shown, settings, thumbs).or(action.take());
            if shown.is_none() {
                action = suite_files(ui, look, state.suite.as_ref()).or(action.take());
            }
        },
    );
    match picked.as_deref() {
        None => action,
        Some(BACK) => Some(HomeAction::Back),
        Some(OPEN) => Some(HomeAction::Open),
        Some(PREFERENCES) => Some(HomeAction::Show(Cmd::Preferences)),
        Some(SHORTCUTS) => Some(HomeAction::Show(Cmd::KeyboardShortcuts)),
        Some(ABOUT) => Some(HomeAction::Show(Cmd::About)),
        Some(row) => {
            let page = Module::ALL.into_iter().find(|m| id(*m) == row);
            Some(HomeAction::Page(page))
        }
    }
}

/// The cards of a page; returns what the one clicked does.
fn starts(ui: &mut Ui, look: &Look, title: &str, cards: Vec<Card>) -> Option<HomeAction> {
    let p = &look.palette;
    let (ink, accent) = (color(p.text_primary), color(p.accent_default));
    let art = |name: &'static str| {
        move |painter: &egui::Painter, at: egui::Rect| {
            crate::widgets::paint_icon(painter, look, at, name, ink, accent);
        }
    };
    let arts: Vec<_> = cards.iter().map(|c| art(c.icon)).collect();
    let list: Vec<Start> = cards
        .iter()
        .zip(&arts)
        .map(|(c, art)| Start {
            art,
            name: c.name,
            detail: c.detail,
        })
        .collect();
    let picked = page::section(
        ui,
        look,
        title,
        |_| {},
        |ui| page::starts(ui, look, &list, |_, _| {}),
    )?;
    cards.into_iter().nth(picked).map(|c| c.action)
}

/// The recent files, as pictures or as rows; on a module's page, only that module's. Nothing at all
/// before there is one: a page starts with what can be done, not with an empty place.
fn recents(
    ui: &mut Ui,
    look: &Look,
    state: &State,
    page_of: Option<Module>,
    settings: &mut Settings,
    thumbs: &mut Thumbs,
) -> Option<HomeAction> {
    let (paths, kinds) = &state.kinds;
    let listed: Vec<(&PathBuf, Module)> = paths
        .iter()
        .zip(kinds)
        .map(|(path, module)| (path, *module))
        .filter(|(_, m)| page_of.is_none_or(|only| only == *m))
        .take(RECENT_SHOWN)
        .collect();
    if listed.is_empty() {
        return None;
    }
    let now = Local::now();
    let faces: Vec<(String, String, String)> = listed
        .iter()
        .map(|(path, _)| (file_name(path), folder(path), modified(path, now)))
        .collect();
    let rows = settings.recent_rows;
    let mut view = None;
    let picked = page::section(
        ui,
        look,
        tr("Recent"),
        |ui| {
            let choices = [("grid", tr("Grid")), ("list", tr("List"))];
            let current = if rows { "list" } else { "grid" };
            view = page::switch(ui, look, current, &choices, |_, _| {});
        },
        |ui| {
            if rows {
                let list: Vec<File> = faces
                    .iter()
                    .zip(&listed)
                    .map(|((name, place, when), (_, module))| File {
                        app: None,
                        name,
                        place,
                        when,
                        note: tr(module.label()),
                    })
                    .collect();
                return page::files(ui, look, &list, |_, _| {});
            }
            let details: Vec<String> = faces
                .iter()
                .map(|(_, place, when)| match when.is_empty() {
                    true => place.clone(),
                    false => format!("{when} · {place}"),
                })
                .collect();
            let list: Vec<Document> = listed
                .iter()
                .zip(&faces)
                .zip(&details)
                .map(|(((path, module), (name, ..)), detail)| Document {
                    name,
                    detail,
                    picture: path
                        .to_str()
                        .and_then(|p| thumbs.get(ui.ctx(), p))
                        .map(|(texture, _)| texture),
                    icon: module.icon(),
                    app: None,
                })
                .collect();
            page::documents(ui, look, &list, |_, _| {})
        },
    );
    if let Some(view) = view {
        settings.recent_rows = view == "list";
    }
    let (path, _) = picked.and_then(|i| listed.get(i))?;
    Some(HomeAction::Recent((*path).clone()))
}

/// What the other apps of the suite opened last. A click opens the file in its app; what could not
/// be opened comes back as a message.
fn suite_files(ui: &mut Ui, look: &Look, suite: Option<&Others>) -> Option<HomeAction> {
    let suite = suite?;
    let files = &suite.found().files;
    if files.is_empty() {
        return None;
    }
    let (ctx, now) = (ui.ctx().clone(), Local::now());
    let faces: Vec<(String, String, String)> = files
        .iter()
        .map(|f| (file_name(&f.path), folder(&f.path), when(f.at, now)))
        .collect();
    let list: Vec<File> = files
        .iter()
        .zip(&faces)
        .map(|(f, (name, place, when))| File {
            app: app_icon(&ctx, f.app.id),
            name,
            place,
            when,
            note: f.app.name,
        })
        .collect();
    let picked = page::section(
        ui,
        look,
        tr("From the Engineering suite"),
        |_| {},
        |ui| page::files(ui, look, &list, |_, _| {}),
    )?;
    suite.open_file(picked).err().map(HomeAction::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn every_card_and_module_has_its_drawing() {
        for icon in examples()
            .iter()
            .chain(&modules())
            .map(|c| c.icon)
            .chain(Module::ALL.map(Module::icon))
        {
            assert!(crate::widgets::has_icon(icon), "{icon}");
        }
    }

    #[test]
    fn every_example_can_be_started_from_its_page() {
        let cards = starts_of(Module::Schematic);
        for sample in Sample::ALL {
            let wanted = HomeAction::Sample(sample);
            assert!(cards.iter().any(|c| c.action == wanted), "{sample:?}");
        }
    }

    #[test]
    fn times_are_said_as_people_say_them() {
        circuito_app::i18n::set(circuito_app::i18n::Lang::En);
        let now = Local.with_ymd_and_hms(2026, 12, 31, 0, 30, 0).unwrap();
        let ago = |minutes: i64| when(u64::try_from(now.timestamp() - minutes * 60).unwrap(), now);
        assert_eq!(ago(20), "Today, 00:10");
        assert_eq!(ago(40), "Yesterday, 23:50");
        assert_eq!(ago(60 * 24 * 3), "2026-12-28");
        assert_eq!(when(u64::MAX, now), "");
    }

    #[test]
    fn the_other_apps_have_their_icons() {
        let ctx = Context::default();
        for other in nodalia_suite::ENGINEERING
            .iter()
            .filter(|a| a.id != "circuito")
        {
            assert!(app_icon(&ctx, other.id).is_some(), "{}", other.name);
        }
    }
}
