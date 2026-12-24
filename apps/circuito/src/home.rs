// SPDX-License-Identifier: MIT OR Apache-2.0
//! Home: the start screen shown with nothing open (and from the Home tab). The Engineering
//! suite's Home, as Forja, Torno and Vortia draw it: a navigation island and the page beside
//! it. Circuito's work is of kinds that share no file, so each module has its own page here,
//! with what starts it and the files it opened last.

use std::path::{Path, PathBuf};

use circuito_app::document::{Module, Sample};
use circuito_app::i18n::{tr, trf};
use circuito_app::settings::Settings;
use egui::Ui;
use nodalia_theme::engineering::{self as eng, Look, RecentDocument, StartCard};
use nodalia_theme::office::{self, Entry, Nav};
use nodalia_theme::thumbs::Thumbs;

use crate::app::folder_of;

/// What Home asked for.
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
    Preferences,
}

/// The ids of the navigation rows.
const HOME: &str = "home";
const OPEN: &str = "open";
const OPTIONS: &str = "options";

fn module_id(m: Module) -> &'static str {
    match m {
        Module::Schematic => "schematic",
        Module::Board => "board",
        Module::Spice => "spice",
    }
}

/// What the cards of a page start, in the order they are drawn.
fn cards(page: Option<Module>) -> (Vec<StartCard<'static>>, Vec<HomeAction>) {
    let card = |icon, name, detail| StartCard {
        icon,
        name: tr(name),
        detail: tr(detail),
    };
    let mut cards = Vec::new();
    let mut actions = Vec::new();
    match page {
        None => {
            for m in Module::ALL {
                cards.push(card(m.icon(), m.label(), m.detail()));
                actions.push(HomeAction::Page(Some(m)));
            }
        }
        Some(Module::Schematic) => {
            cards.push(card("new", "New circuit", "An empty sheet"));
            actions.push(HomeAction::New);
            for s in Sample::ALL {
                cards.push(card("sketch", s.label(), s.detail()));
                actions.push(HomeAction::Sample(s));
            }
        }
        Some(Module::Board) => {
            cards.push(card("new", "New board", "Empty two-layer board"));
            actions.push(HomeAction::BlankBoard);
            cards.push(card("layers", "Sample board", "Layers, nets and findings"));
            actions.push(HomeAction::SampleBoard);
        }
        Some(Module::Spice) => {
            cards.push(card("code", "Sample deck", "RC filter, AC and transient"));
            actions.push(HomeAction::SampleDeck);
        }
    }
    (cards, actions)
}

/// The recent files of a page: all of them on the first, those of the module on the others.
fn recent(settings: &Settings, page: Option<Module>) -> Vec<&Path> {
    settings
        .recent
        .iter()
        .map(PathBuf::as_path)
        .filter(|p| page.is_none_or(|m| Module::of_path(p) == m))
        .collect()
}

pub fn show(
    ui: &mut Ui,
    look: &Look,
    icon: Option<egui::TextureId>,
    settings: &Settings,
    thumbs: &mut Thumbs,
    page: Option<Module>,
    has_doc: bool,
) -> Option<HomeAction> {
    let home = eng::home_look(look);
    let mut top = vec![Entry::item(HOME, tr("Home"), "home"), Entry::Separator];
    top.extend(
        Module::ALL
            .iter()
            .map(|m| Entry::item(module_id(*m), tr(m.label()), m.icon())),
    );
    let nav = Nav {
        back: if has_doc { tr("Back to circuit") } else { "" },
        top,
        bottom: vec![
            Entry::item(OPEN, tr("Open…"), "folder"),
            Entry::item(OPTIONS, tr("Preferences"), "settings"),
        ],
        selected: Some(page.map_or(HOME, module_id)),
    };
    let (cards, mut actions) = cards(page);
    let files = recent(settings, page);
    let folders: Vec<String> = files.iter().map(|p| folder_of(p)).collect();
    let names: Vec<String> = files
        .iter()
        .map(|p| circuito_app::document::file_name(p))
        .collect();
    let list: Vec<RecentDocument> = names
        .iter()
        .zip(&folders)
        .zip(&files)
        .map(|((name, folder), path)| RecentDocument {
            name,
            folder,
            when: "",
            icon: Module::of_path(path).icon(),
            thumbnail: path
                .to_str()
                .and_then(|p| thumbs.get(ui.ctx(), p))
                .map(|(texture, _)| texture),
        })
        .collect();
    let (heading, caption) = match page {
        None => (
            circuito_app::NAME.to_owned(),
            trf("Version {}", &[env!("CARGO_PKG_VERSION")]),
        ),
        Some(m) => (tr(m.label()).to_owned(), tr(m.detail()).to_owned()),
    };
    let (mut card, mut picked_recent) = (None, None);
    let nav_pick = office::file_view(ui, &home, &nav, |ui| {
        eng::home_header(ui, look, icon, &heading, &caption);
        let section = if page.is_none() {
            tr("Modules")
        } else {
            tr("Start")
        };
        office::section(ui, &home, section, |ui| {
            card = eng::start_cards(ui, look, &cards);
        });
        office::section(ui, &home, tr("Recent"), |ui| {
            picked_recent =
                eng::recent_documents(ui, look, &list, tr("Circuits you open appear here."));
        });
    });
    if let Some(path) = picked_recent.and_then(|i| files.get(i)) {
        return Some(HomeAction::Recent(path.to_path_buf()));
    }
    if let Some(i) = card.filter(|i| *i < actions.len()) {
        return Some(actions.swap_remove(i));
    }
    match nav_pick.as_deref() {
        Some(office::BACK) => Some(HomeAction::Back),
        Some(HOME) => Some(HomeAction::Page(None)),
        Some(OPEN) => Some(HomeAction::Open),
        Some(OPTIONS) => Some(HomeAction::Preferences),
        Some(id) => Module::ALL
            .iter()
            .find(|m| module_id(**m) == id)
            .map(|m| HomeAction::Page(Some(*m))),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use circuito_app::i18n::SPANISH;

    /// What fits on the one line a start card gives its detail, in the widest text drawn today.
    const FITS: usize = 27;

    #[test]
    fn every_card_detail_fits_on_its_line_in_both_languages() {
        for page in [None].into_iter().chain(Module::ALL.map(Some)) {
            for card in cards(page).0 {
                let (en, es) = SPANISH
                    .iter()
                    .find(|(en, es)| *en == card.detail || *es == card.detail)
                    .unwrap();
                for text in [en, es] {
                    assert!(text.chars().count() <= FITS, "cut short: {text}");
                }
            }
        }
    }
}
