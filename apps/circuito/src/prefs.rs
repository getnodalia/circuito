// SPDX-License-Identifier: MIT OR Apache-2.0
//! The pages of Preferences. What changes how something looks is picked from drawings of it, and
//! the schematic, the plots and the board show the result as it is changed.

use circuito_app::boardlook::{self, Mask, Rgb};
use circuito_app::i18n::{self, tr, trf, Lang};
use circuito_app::settings::{
    Appearance, GridSpacing, GridStyle, Paper, ResistorSymbol, Routing, Settings, Weight,
    BOARD_GRIDS, MAX_DRAWING_TEXT, MAX_RECENT_LIMIT, MAX_ZOOM_SPEED, MIN_DRAWING_TEXT,
    MIN_RECENT_LIMIT, MIN_ZOOM_SPEED,
};
use circuito_core::schematic::{
    Junction, Label, LabelScope, Part, Point, PowerPort, PowerStyle, Rotation, Sheet, Wire,
};
use egui::{pos2, vec2, Color32, DragValue, Id, Painter, Rect, Stroke, Ui};
use nodalia_splash::preference::STAYS;
use nodalia_theme::engineering::chart;
use nodalia_theme::engineering::preferences::pictures::{self as pics, Sheet as Paint, Side};
use nodalia_theme::engineering::preferences::{self as prefs, Card, Cx, Page};
use nodalia_theme::engineering::Look;
use nodalia_theme::thumbs::{size_text, Thumbs};
use nodalia_theme::{Accent, Mode};

use crate::{canvas, drawing};

const ACCENT: Accent = Accent::Circuito;
const SCALES: [u16; 6] = [80, 90, 100, 110, 125, 150];

fn state_id() -> Id {
    Id::unique("circuito-preferences-state")
}

/// Open Preferences on `page` the next time they are drawn.
pub fn go_to(ctx: &egui::Context, page: &str) {
    let state = prefs::State {
        page: page.to_owned(),
        ..prefs::State::default()
    };
    ctx.data_mut(|d| d.insert_temp(state_id(), state));
}

/// What came of drawing Preferences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub changed: bool,
    pub closed: bool,
}

/// The whole window: one size for every page, smaller only when the app's own window is.
fn size(room: egui::Vec2) -> egui::Vec2 {
    vec2(
        (room.x - 60.0).clamp(520.0, 1020.0),
        (room.y - 60.0).clamp(280.0, 720.0),
    )
}

/// Whether the page has choices to put back as they came.
fn resets(page: &str) -> bool {
    !matches!(page, "language" | "assistant" | "updates" | "")
}

/// Puts the choices of a page back as they came. What they are about, such as the recent files,
/// stays.
fn reset(page: &str, s: &mut Settings) {
    let new = Settings::default();
    match page {
        "appearance" => {
            s.appearance = new.appearance;
            s.high_contrast = new.high_contrast;
            s.ui_scale = new.ui_scale;
            s.reduced_motion = new.reduced_motion;
            s.native_window_controls = new.native_window_controls;
        }
        "startup" => {
            s.start_on_home = new.start_on_home;
            s.loading_banner = new.loading_banner;
            s.banner_stay = new.banner_stay;
        }
        "panels" => {
            s.show_navigator = new.show_navigator;
            s.show_properties = new.show_properties;
            s.show_results = new.show_results;
            s.show_script = new.show_script;
        }
        "schematic" => {
            s.resistor = new.resistor;
            s.hop_wires = new.hop_wires;
            s.wire_weight = new.wire_weight;
            s.junction_size = new.junction_size;
            s.show_references = new.show_references;
            s.show_values = new.show_values;
            s.drawing_text = new.drawing_text;
            s.paper = new.paper;
        }
        "canvas" => {
            s.show_grid = new.show_grid;
            s.grid_spacing = new.grid_spacing;
            s.grid_style = new.grid_style;
            s.zoom_speed = new.zoom_speed;
            s.zoom_inverted = new.zoom_inverted;
        }
        "board" => {
            s.board = new.board;
            s.auto_fill = new.auto_fill;
        }
        "simulation" => {
            s.trace_weight = new.trace_weight;
            s.plot_grid = new.plot_grid;
            s.auto_run = new.auto_run;
            s.open_results_on_run = new.open_results_on_run;
        }
        "files" => {
            s.recent_limit = new.recent_limit;
            s.sanitize();
            s.recent_thumbnails = new.recent_thumbnails;
        }
        _ => {}
    }
}

/// Draw the Preferences window's inside; the overlay opens it with the suite's frame.
pub fn show(
    ui: &mut Ui,
    look: &Look,
    s: &mut Settings,
    thumbs: &mut Thumbs,
    assistant: &mut Option<nodalia_assistant::Assistant>,
) -> Answer {
    let interface = tr("Interface");
    let design = tr("Design");
    let program = tr("Program");
    let page = |id, icon, label, group, about| Page::new(id, label, group).icon(icon).about(about);
    let pages = [
        page(
            "appearance",
            "appearance",
            tr("Appearance"),
            interface,
            tr("The colours, the size and the movement of the whole window."),
        ),
        page(
            "startup",
            "home",
            tr("Startup"),
            interface,
            tr("What Circuito does while it opens."),
        ),
        page(
            "panels",
            "panel-right",
            tr("Panels"),
            interface,
            tr("What floats over the drawing when a circuit is open."),
        ),
        page(
            "language",
            "globe",
            tr("Language"),
            interface,
            tr("The language of menus, messages and findings."),
        ),
        page(
            "schematic",
            "module-schematic",
            tr("Schematic"),
            design,
            tr("How a circuit is drawn. The sample above the settings follows them."),
        ),
        page(
            "canvas",
            "grid",
            tr("Grid and zoom"),
            design,
            tr("The grid behind the drawing and what the wheel does. For schematics and boards."),
        ),
        page(
            "board",
            "module-board",
            tr("Board"),
            design,
            tr("How a board looks and how its tracks are laid. Applies to open boards too."),
        ),
        page(
            "simulation",
            "signal-scope",
            tr("Simulation"),
            design,
            tr("When the analyses run and how their plots are drawn."),
        ),
        page(
            "assistant",
            "sparkle",
            tr("AI assistant"),
            program,
            tr("The assistant that draws, simulates and lays out circuits with you."),
        ),
        page(
            "files",
            "folder",
            tr("Files"),
            program,
            tr("The circuits Circuito remembers."),
        ),
        page(
            "updates",
            "refresh",
            tr("Updates"),
            program,
            tr("New versions of Circuito."),
        ),
    ];
    let id = state_id();
    let mut state: prefs::State = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let labels = prefs::Labels {
        search: tr("Search settings"),
        no_match: tr("No setting matches"),
    };
    if state.page.is_empty() {
        state.page = "appearance".to_owned();
    }
    let open = state.page.clone();
    let restore = if state.query.is_empty() && resets(&open) {
        tr("Restore this page")
    } else {
        ""
    };
    let words = prefs::Window {
        title: tr("Preferences"),
        note: tr("Changes apply at once and are kept for next time."),
        reset: restore,
        close_id: Id::unique(("prefs", "close")),
        size: size(ui.ctx().content_rect().size()),
    };
    let mut changed = false;
    let draw = |ui: &mut Ui, cx: &Cx, page: &str| {
        changed |= match page {
            "appearance" => appearance(ui, cx, s),
            "startup" => startup(ui, cx, s),
            "panels" => panels(ui, cx, s),
            "language" => language(ui, cx, s),
            "schematic" => schematic(ui, cx, s),
            "canvas" => sheet_canvas(ui, cx, s),
            "board" => board(ui, cx, s),
            "simulation" => simulation(ui, cx, s),
            "files" => files(ui, cx, s, thumbs),
            "assistant" => {
                crate::assistant::preferences(ui, cx, look, assistant);
                false
            }
            _ => cx.switch(
                ui,
                tr("Check for updates when Circuito starts"),
                tr("Looks for a new release in the background"),
                &mut s.check_updates,
            ),
        };
    };
    let answer = prefs::window(ui, look, &words, &pages, &mut state, &labels, draw);
    if answer.reset {
        reset(&open, s);
        changed = true;
    }
    ui.data_mut(|d| d.insert_temp(id, state));
    Answer {
        changed,
        closed: answer.closed,
    }
}

/// Put the chosen one of `values` in `slot`. True when there was a choice.
fn choose<T: Copy>(picked: Option<usize>, values: &[T], slot: &mut T) -> bool {
    let Some(value) = picked.and_then(|i| values.get(i)) else {
        return false;
    };
    *slot = *value;
    true
}

fn position<T: PartialEq>(values: &[T], value: &T) -> usize {
    values.iter().position(|v| v == value).unwrap_or(0)
}

/// A percentage, dragged or typed.
fn percent(
    ui: &mut Ui,
    cx: &Cx,
    label: &str,
    hint: &str,
    value: &mut u16,
    range: std::ops::RangeInclusive<u16>,
) -> bool {
    cx.row(ui, label, hint, |ui| {
        ui.add(DragValue::new(value).range(range).speed(1).suffix(" %"))
            .changed()
    })
    .unwrap_or(false)
}

// --- Interface ----------------------------------------------------------------------------------

fn appearance(ui: &mut Ui, cx: &Cx, s: &mut Settings) -> bool {
    let mut changed = false;
    cx.section(ui, tr("Theme"), |ui| {
        let values = [Appearance::Light, Appearance::Dark, Appearance::System];
        let (light, dark) = (
            pics::theme(Mode::Light, ACCENT),
            pics::theme(Mode::Dark, ACCENT),
        );
        let system = pics::theme_system(ACCENT);
        let cards = [
            Card::new(tr("Light"), &light),
            Card::new(tr("Dark"), &dark),
            Card::new(tr("System"), &system),
        ];
        let at = position(&values, &s.appearance);
        let picked = cx.cards(
            ui,
            tr("Appearance"),
            tr("Light, dark or the desktop's own"),
            &cards,
            at,
        );
        changed |= choose(picked, &values, &mut s.appearance);

        let (normal, high) = (pics::contrast(false), pics::contrast(true));
        let cards = [
            Card::new(tr("Standard"), &normal),
            Card::new(tr("High contrast"), &high),
        ];
        let picked = cx.cards(
            ui,
            tr("Contrast"),
            tr("Stronger borders and text for low vision"),
            &cards,
            usize::from(s.high_contrast),
        );
        changed |= choose(picked, &[false, true], &mut s.high_contrast);
    });
    if nodalia_app_icon::installed(ui.ctx()) {
        let code = i18n::code();
        let title = nodalia_app_icon::texts(code).title;
        cx.block(ui, title, |ui| {
            let ink = nodalia_theme::for_egui::color(cx.look().palette.text_primary);
            let font = nodalia_theme::engineering::panel_title();
            ui.add_space(18.0);
            ui.label(egui::RichText::new(title).font(font).color(ink));
            ui.add_space(6.0);
            nodalia_app_icon::preferences(ui, code);
        });
    }
    cx.section(ui, tr("Window"), |ui| {
        let drawn = SCALES.map(|p| pics::interface_size(f32::from(p) / 100.0));
        let names = SCALES.map(|p| format!("{p} %"));
        let cards: Vec<Card> = names
            .iter()
            .zip(&drawn)
            .map(|(name, picture)| Card::new(name, picture))
            .collect();
        let picked = cx.cards(
            ui,
            tr("Interface size"),
            tr("Scales text and controls of the whole window"),
            &cards,
            position(&SCALES, &s.ui_scale),
        );
        changed |= choose(picked, &SCALES, &mut s.ui_scale);

        let (moves, still) = (pics::motion(true), pics::motion(false));
        let cards = [
            Card::new(tr("Animated"), &moves),
            Card::new(tr("Still"), &still),
        ];
        let picked = cx.cards(
            ui,
            tr("Movement"),
            tr("Still turns off animations and the scroll bounce"),
            &cards,
            usize::from(s.reduced_motion),
        );
        changed |= choose(picked, &[false, true], &mut s.reduced_motion);

        if crate::chrome::NDL_CONTROLS_POSSIBLE {
            let (ndl, native) = (pics::window_buttons(true), pics::window_buttons(false));
            let cards = [
                Card::new("Nodalia", &ndl),
                Card::new(tr("The desktop's"), &native),
            ];
            let picked = cx.cards(
                ui,
                tr("Window buttons"),
                tr("Close, minimise and maximise"),
                &cards,
                usize::from(s.native_window_controls),
            );
            changed |= choose(picked, &[false, true], &mut s.native_window_controls);
        }
    });
    changed
}

fn startup(ui: &mut Ui, cx: &Cx, s: &mut Settings) -> bool {
    let mut changed = false;
    cx.section(ui, tr("Startup"), |ui| {
        changed |= cx.switch(
            ui,
            tr("Open on Home"),
            tr("Off, Circuito starts with a new circuit"),
            &mut s.start_on_home,
        );
        changed |= cx.switch(
            ui,
            tr("Show the loading banner"),
            tr("Circuito's banner while the window gets ready"),
            &mut s.loading_banner,
        );
        if s.loading_banner {
            // The banner's crate carries its own texts in every Nodalia language.
            let texts = nodalia_splash::texts(i18n::code());
            let names = STAYS.map(|seconds| texts.stay_option(seconds));
            let names = names.each_ref().map(String::as_str);
            let picked = cx.choice(ui, texts.stay, "", &names, position(&STAYS, &s.banner_stay));
            changed |= choose(picked, &STAYS, &mut s.banner_stay);
        }
    });
    changed
}

fn panels(ui: &mut Ui, cx: &Cx, s: &mut Settings) -> bool {
    let (left, right) = (pics::panel(Side::Left), pics::panel(Side::Right));
    let instruments = pics::panel(Side::Right);
    let tiles = [
        (
            Card::new(tr("Left panel"), &left).note(tr("Components and circuit")),
            s.show_navigator,
        ),
        (
            Card::new(tr("Instruments"), &instruments).note(tr("What the circuit does")),
            s.show_results,
        ),
        (
            Card::new(tr("Properties"), &right).note(tr("What is selected")),
            s.show_properties,
        ),
        (
            Card::new(tr("Code"), &code_pane).note(tr("The circuit as text")),
            s.show_script,
        ),
    ];
    let picked = cx.tiles(
        ui,
        tr("Panels"),
        tr("Click one to show it or hide it"),
        &tiles,
    );
    let flag = match picked {
        Some(0) => &mut s.show_navigator,
        Some(1) => &mut s.show_results,
        Some(2) => &mut s.show_properties,
        Some(3) => &mut s.show_script,
        _ => return false,
    };
    *flag = !*flag;
    true
}

fn language(ui: &mut Ui, cx: &Cx, s: &mut Settings) -> bool {
    let shown = match s.language.as_str() {
        "auto" => tr("System"),
        code => Lang::from_setting(code).name(),
    };
    let mut picked = None;
    cx.row(
        ui,
        tr("Language"),
        tr("The language of the interface"),
        |ui| {
            egui::ComboBox::from_id_salt("language")
                .selected_text(shown)
                .height(320.0)
                .show_ui(ui, |ui| {
                    let languages = std::iter::once(("auto", tr("System")))
                        .chain(Lang::ALL.iter().map(|l| (l.code(), l.name())));
                    for (code, name) in languages {
                        let selected = s.language == code;
                        if ui.selectable_label(selected, name).clicked() && !selected {
                            picked = Some(code);
                        }
                    }
                });
        },
    );
    let Some(code) = picked else {
        return false;
    };
    s.language = code.to_owned();
    i18n::set(Lang::from_setting(code));
    true
}

// --- Design -------------------------------------------------------------------------------------

fn schematic(ui: &mut Ui, cx: &Cx, s: &mut Settings) -> bool {
    let mut changed = false;
    cx.preview(ui, 196.0, |painter, rect| {
        canvas::preview(painter, rect, cx.look(), &sample(), s);
    });
    cx.section(ui, tr("Symbols"), |ui| {
        let values = [ResistorSymbol::Box, ResistorSymbol::Zigzag];
        let (iec, ieee) = (resistor(false), resistor(true));
        let cards = [
            Card::new(tr("Rectangle"), &iec).note("IEC 60617"),
            Card::new(tr("Zigzag"), &ieee).note("IEEE 315"),
        ];
        let picked = cx.cards(
            ui,
            tr("Resistors"),
            tr("The standard their symbol follows. The file does not change"),
            &cards,
            position(&values, &s.resistor),
        );
        changed |= choose(picked, &values, &mut s.resistor);
    });
    cx.section(ui, tr("Wires"), |ui| {
        let drawn = Weight::ALL.map(wire);
        let cards = weights(&drawn);
        let picked = cx.cards(
            ui,
            tr("Line weight"),
            tr("Of the wires and of the symbols"),
            &cards,
            position(&Weight::ALL, &s.wire_weight),
        );
        changed |= choose(picked, &Weight::ALL, &mut s.wire_weight);

        let drawn = Weight::ALL.map(junction);
        let cards = [
            Card::new(tr("Small"), &drawn[0]),
            Card::new(tr("Medium"), &drawn[1]),
            Card::new(tr("Large"), &drawn[2]),
        ];
        let picked = cx.cards(
            ui,
            tr("Junctions"),
            tr("The dot where wires are joined"),
            &cards,
            position(&Weight::ALL, &s.junction_size),
        );
        changed |= choose(picked, &Weight::ALL, &mut s.junction_size);

        let (hop, plain) = (crossing(true), crossing(false));
        let cards = [
            Card::new(tr("With a hop"), &hop),
            Card::new(tr("Straight"), &plain),
        ];
        let picked = cx.cards(
            ui,
            tr("Crossings"),
            tr("Where two wires cross and are not joined"),
            &cards,
            usize::from(!s.hop_wires),
        );
        changed |= choose(picked, &[true, false], &mut s.hop_wires);
    });
    cx.section(ui, tr("Text"), |ui| {
        let tiles = [
            (
                Card::new(tr("References"), &reference).note("R1, C3, U2"),
                s.show_references,
            ),
            (
                Card::new(tr("Values"), &value).note("4.7k, 100n"),
                s.show_values,
            ),
        ];
        match cx.tiles(
            ui,
            tr("Beside each part"),
            tr("Click one to show it or hide it"),
            &tiles,
        ) {
            Some(0) => s.show_references = !s.show_references,
            Some(_) => s.show_values = !s.show_values,
            None => {}
        }
        changed |= tiles[0].1 != s.show_references || tiles[1].1 != s.show_values;
        changed |= percent(
            ui,
            cx,
            tr("Text size"),
            tr("Of references, values and net names"),
            &mut s.drawing_text,
            MIN_DRAWING_TEXT..=MAX_DRAWING_TEXT,
        );
    });
    cx.section(ui, tr("Sheet"), |ui| {
        let values = [Paper::Theme, Paper::Light, Paper::Dark];
        let drawn = values.map(sheet_paper);
        let cards = [
            Card::new(tr("Like the window"), &drawn[0]),
            Card::new(tr("Light"), &drawn[1]),
            Card::new(tr("Dark"), &drawn[2]),
        ];
        let picked = cx.cards(
            ui,
            tr("Paper"),
            tr("Light paper in a dark window, or the other way round"),
            &cards,
            position(&values, &s.paper),
        );
        changed |= choose(picked, &values, &mut s.paper);
    });
    changed
}

fn sheet_canvas(ui: &mut Ui, cx: &Cx, s: &mut Settings) -> bool {
    let mut changed = false;
    cx.section(ui, tr("Grid"), |ui| {
        changed |= cx.switch(
            ui,
            tr("Show the grid"),
            tr("A grid behind the schematic and the board"),
            &mut s.show_grid,
        );
        let values = [GridStyle::Dots, GridStyle::Lines, GridStyle::Crosses];
        let drawn = values.map(|style| grid_picture(style, 11.0));
        let cards = [
            Card::new(tr("Dots"), &drawn[0]),
            Card::new(tr("Lines"), &drawn[1]),
            Card::new(tr("Crosses"), &drawn[2]),
        ];
        let picked = cx.cards(
            ui,
            tr("Grid style"),
            tr("What marks each step"),
            &cards,
            position(&values, &s.grid_style),
        );
        changed |= choose(picked, &values, &mut s.grid_style);

        let values = [GridSpacing::Fine, GridSpacing::Normal, GridSpacing::Coarse];
        let style = s.grid_style;
        let drawn = [6.5, 11.0, 19.0].map(|step| grid_picture(style, step));
        let cards = [
            Card::new(tr("Fine"), &drawn[0]),
            Card::new(tr("Normal"), &drawn[1]),
            Card::new(tr("Coarse"), &drawn[2]),
        ];
        let picked = cx.cards(
            ui,
            tr("Grid spacing"),
            tr("How close together its marks are drawn"),
            &cards,
            position(&values, &s.grid_spacing),
        );
        changed |= choose(picked, &values, &mut s.grid_spacing);
    });
    cx.section(ui, tr("Mouse wheel"), |ui| {
        changed |= percent(
            ui,
            cx,
            tr("Zoom speed"),
            tr("How far one step of the wheel goes"),
            &mut s.zoom_speed,
            MIN_ZOOM_SPEED..=MAX_ZOOM_SPEED,
        );
        let picked = cx.choice(
            ui,
            tr("Zoom direction"),
            tr("What turning the wheel away from you does"),
            &[tr("Zooms in"), tr("Zooms out")],
            usize::from(s.zoom_inverted),
        );
        changed |= choose(picked, &[false, true], &mut s.zoom_inverted);
    });
    changed
}

fn board(ui: &mut Ui, cx: &Cx, s: &mut Settings) -> bool {
    let mut changed = false;
    let b = &mut s.board;
    cx.section(ui, tr("Look"), |ui| {
        let values = [boardlook::Look::Realistic, boardlook::Look::Layers];
        let (real, layers) = (small_board(b.mask), layers_picture);
        let cards = [
            Card::new(tr("Realistic"), &real).note(tr("As it is made")),
            Card::new(tr("Layers"), &layers).note(tr("A colour for each")),
        ];
        let picked = cx.cards(
            ui,
            tr("Boards open as"),
            tr("It can still be changed for each board in its Layers panel"),
            &cards,
            position(&values, &b.look),
        );
        changed |= choose(picked, &values, &mut b.look);

        let drawn = Mask::ALL.map(small_board);
        let cards: Vec<Card> = Mask::ALL
            .iter()
            .zip(&drawn)
            .map(|(mask, picture)| Card::new(tr(mask.name()), picture))
            .collect();
        let picked = cx.cards(
            ui,
            tr("Solder mask"),
            tr("The colour of a board in the realistic look"),
            &cards,
            position(&Mask::ALL, &b.mask),
        );
        changed |= choose(picked, &Mask::ALL, &mut b.mask);
    });
    cx.section(ui, tr("Tracks"), |ui| {
        let values = [
            Routing::Elbow,
            Routing::Around,
            Routing::AnyAngle,
            Routing::Shove,
        ];
        let drawn = values.map(track);
        let cards = [
            Card::new(tr("Elbow"), &drawn[0]).note(tr("Straight there")),
            Card::new(tr("Around"), &drawn[1]).note(tr("At 45 degrees")),
            Card::new(tr("Any angle"), &drawn[2]).note(tr("The shortest way")),
            Card::new(tr("Push aside"), &drawn[3]).note(tr("Moves other tracks")),
        ];
        let picked = cx.cards(
            ui,
            tr("Routing"),
            tr("What a new track does with the copper in its way"),
            &cards,
            position(&values, &b.routing),
        );
        changed |= choose(picked, &values, &mut b.routing);

        let names = BOARD_GRIDS.map(|g| format!("{} mm", g as f64 / 1e6));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let picked = cx.choice(
            ui,
            tr("Snap grid"),
            tr("Where tracks, vias and footprints land"),
            &names,
            position(&BOARD_GRIDS, &b.grid),
        );
        changed |= choose(picked, &BOARD_GRIDS, &mut b.grid);
    });
    cx.section(ui, tr("Copper pours"), |ui| {
        changed |= cx.switch(
            ui,
            tr("Fill the pours again when the board is edited"),
            tr("Pours are refilled once the board has been edited, never when it opens"),
            &mut s.auto_fill,
        );
    });
    changed
}

fn simulation(ui: &mut Ui, cx: &Cx, s: &mut Settings) -> bool {
    let mut changed = false;
    cx.preview(ui, 168.0, |painter, rect| {
        plot_preview(painter, rect, cx.look(), s);
    });
    cx.section(ui, tr("Plots"), |ui| {
        let drawn = Weight::ALL.map(trace);
        let cards = weights(&drawn);
        let picked = cx.cards(
            ui,
            tr("Trace weight"),
            tr("Of the curves of voltages and currents"),
            &cards,
            position(&Weight::ALL, &s.trace_weight),
        );
        changed |= choose(picked, &Weight::ALL, &mut s.trace_weight);
        changed |= cx.switch(
            ui,
            tr("Grid behind the plots"),
            tr("Lines at the marks of both axes"),
            &mut s.plot_grid,
        );
    });
    cx.section(ui, tr("Analyses"), |ui| {
        changed |= cx.switch(
            ui,
            tr("Run the analyses when a circuit opens or changes"),
            tr("Analyses run on a worker thread, so the window stays responsive."),
            &mut s.auto_run,
        );
        changed |= cx.switch(
            ui,
            tr("Show the instruments when an analysis runs"),
            tr("They take the place of the properties as soon as you start one"),
            &mut s.open_results_on_run,
        );
    });
    changed
}

fn files(ui: &mut Ui, cx: &Cx, s: &mut Settings, thumbs: &mut Thumbs) -> bool {
    let mut changed = false;
    cx.section(ui, tr("Recent files"), |ui| {
        let mut limit = s.recent_limit;
        let dragged = cx.row(
            ui,
            tr("Recent files kept"),
            tr("How many circuits Home and File > Open recent list"),
            |ui| {
                ui.add(DragValue::new(&mut limit).range(MIN_RECENT_LIMIT..=MAX_RECENT_LIMIT))
                    .changed()
            },
        );
        if dragged == Some(true) {
            s.recent_limit = limit;
            s.sanitize();
            changed = true;
        }
        let count = trf("{} in the list", &[&s.recent.len().to_string()]);
        let hint = format!(
            "{} · {count}",
            tr("Empties the list; the files stay where they are")
        );
        let cleared = cx.row(ui, tr("Forget the recent files"), &hint, |ui| {
            ui.add_enabled(!s.recent.is_empty(), egui::Button::new(tr("Clear")))
                .clicked()
        });
        if cleared == Some(true) {
            s.recent.clear();
            changed = true;
        }
        changed |= cx.switch(
            ui,
            tr("Pictures of the recent files"),
            tr("Home shows each schematic or board; made in the background and kept on disk"),
            &mut s.recent_thumbnails,
        );
        let on_disk = trf(
            "{} on disk; they are made again when needed",
            &[&size_text(thumbs.cache_bytes())],
        );
        let deleted = cx.row(ui, tr("Delete the saved pictures"), &on_disk, |ui| {
            ui.button(tr("Delete")).clicked()
        });
        if deleted == Some(true) {
            thumbs.clear();
        }
    });
    changed
}

// --- Drawings -----------------------------------------------------------------------------------

fn weights<'a, F: Fn(&Paint)>(drawn: &'a [F; 3]) -> [Card<'a>; 3] {
    [
        Card::new(tr("Light weight"), &drawn[0]),
        Card::new(tr("Normal"), &drawn[1]),
        Card::new(tr("Heavy"), &drawn[2]),
    ]
}

fn code_pane(p: &Paint) {
    p.rect(16.0, 8.0, 88.0, 8.0, 2.5, p.soft());
    p.rect(58.0, 19.0, 46.0, 41.0, 2.5, p.faint());
    p.rect(16.0, 19.0, 39.0, 41.0, 2.5, p.accent());
    let ink = drawing_ink(p);
    for (y, w) in [(27.0, 24.0), (34.0, 29.0), (41.0, 18.0), (48.0, 26.0)] {
        p.rect(21.0, y, w, 2.4, 1.2, ink);
    }
}

/// What is read on the accent colour.
fn drawing_ink(p: &Paint) -> Color32 {
    nodalia_theme::for_egui::color(p.look().palette.text_on_accent)
}

fn resistor(zigzag: bool) -> impl Fn(&Paint) {
    move |p| {
        let (ink, wire) = (p.accent(), p.ink());
        p.line((14.0, 32.0), (36.0, 32.0), 2.0, wire);
        p.line((84.0, 32.0), (106.0, 32.0), 2.0, wire);
        if zigzag {
            let mut points = vec![(36.0, 32.0)];
            for i in 0..6 {
                let y = if i % 2 == 0 { 22.0 } else { 42.0 };
                points.push((40.0 + 8.0 * i as f32, y));
            }
            points.push((84.0, 32.0));
            p.path(&points, 2.2, ink);
        } else {
            p.frame(36.0, 24.0, 48.0, 16.0, 0.0, 2.2, ink);
        }
    }
}

fn wire(weight: Weight) -> impl Fn(&Paint) {
    move |p| {
        let w = 2.4 * weight.factor();
        p.path(
            &[(14.0, 44.0), (46.0, 44.0), (46.0, 20.0), (106.0, 20.0)],
            w,
            p.accent(),
        );
    }
}

fn junction(size: Weight) -> impl Fn(&Paint) {
    move |p| {
        p.line((18.0, 24.0), (102.0, 24.0), 2.2, p.ink());
        p.line((60.0, 24.0), (60.0, 56.0), 2.2, p.ink());
        p.dot(60.0, 24.0, 5.4 * size.factor(), p.accent());
    }
}

fn crossing(hop: bool) -> impl Fn(&Paint) {
    move |p| {
        p.line((60.0, 8.0), (60.0, 56.0), 2.2, p.ink());
        if hop {
            let mut points = vec![(16.0, 34.0)];
            for i in 0..=12 {
                let a = std::f32::consts::PI * i as f32 / 12.0;
                points.push((60.0 - 9.0 * a.cos(), 34.0 - 9.0 * a.sin()));
            }
            points.push((104.0, 34.0));
            p.path(&points, 2.2, p.accent());
        } else {
            p.line((16.0, 34.0), (104.0, 34.0), 2.2, p.accent());
        }
    }
}

/// A part with one of its two words in the accent.
fn named_part(p: &Paint, reference: bool) {
    p.line((14.0, 34.0), (38.0, 34.0), 2.0, p.faint());
    p.line((82.0, 34.0), (106.0, 34.0), 2.0, p.faint());
    p.frame(38.0, 27.0, 44.0, 14.0, 0.0, 2.0, p.faint());
    if reference {
        p.text(60.0, 15.0, 15.0, "R1", p.accent());
    } else {
        p.text(60.0, 53.0, 15.0, "4.7k", p.accent());
    }
}

fn reference(p: &Paint) {
    named_part(p, true);
}

fn value(p: &Paint) {
    named_part(p, false);
}

fn sheet_paper(paper: Paper) -> impl Fn(&Paint) {
    move |p| {
        let settings = Settings {
            paper,
            ..Settings::default()
        };
        let look = drawing::paper(p.look(), &settings);
        let ink = |c| nodalia_theme::for_egui::color(c);
        let palette = &look.palette;
        p.rect(14.0, 7.0, 92.0, 50.0, 4.0, p.faint());
        p.rect(15.0, 8.0, 90.0, 48.0, 3.4, ink(palette.surface_sunken));
        let green = ink(palette.status_success_fg);
        p.line((22.0, 32.0), (42.0, 32.0), 1.8, green);
        p.line((78.0, 32.0), (98.0, 32.0), 1.8, green);
        p.frame(42.0, 26.0, 36.0, 12.0, 0.0, 1.8, ink(palette.text_primary));
    }
}

fn grid_picture(style: GridStyle, step: f32) -> impl Fn(&Paint) {
    move |p| {
        let marks = |from: f32, size: f32| {
            let n = (size / 2.0 / step).floor() as i32;
            (-n..=n).map(move |i| from + size / 2.0 + i as f32 * step)
        };
        let xs: Vec<f32> = marks(0.0, 120.0).map(|x| p.at(x, 0.0).x).collect();
        let ys: Vec<f32> = marks(0.0, 64.0).map(|y| p.at(0.0, y).y).collect();
        let rect = Rect::from_min_max(p.at(0.0, 0.0), p.at(120.0, 64.0));
        drawing::grid(p.painter(), rect, &xs, &ys, style, p.ink());
    }
}

fn rgb(c: Rgb) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn small_board(mask: Mask) -> impl Fn(&Paint) {
    move |p| {
        let (gold, track) = (rgb(boardlook::GOLD), rgb(mask.track()));
        p.rect(18.0, 8.0, 84.0, 48.0, 5.0, rgb(boardlook::LAMINATE));
        p.rect(19.0, 9.0, 82.0, 46.0, 4.2, rgb(mask.mask()));
        p.path(&[(28.0, 18.0), (48.0, 18.0), (56.0, 26.0)], 2.2, track);
        p.path(&[(28.0, 46.0), (44.0, 46.0), (56.0, 34.0)], 2.2, track);
        p.path(&[(80.0, 30.0), (92.0, 30.0)], 2.2, track);
        for y in [18.0, 46.0] {
            p.dot(28.0, y, 3.4, gold);
            p.dot(28.0, y, 1.5, rgb(boardlook::BARREL));
        }
        for y in [22.0, 28.0, 34.0, 40.0] {
            p.rect(53.0, y, 6.0, 3.0, 0.6, gold);
            p.rect(77.0, y, 6.0, 3.0, 0.6, gold);
        }
        p.rect(60.0, 20.0, 16.0, 25.0, 1.4, Color32::from_rgb(38, 38, 42));
        p.text(91.0, 46.0, 7.5, "U1", rgb(mask.silk()));
    }
}

fn layers_picture(p: &Paint) {
    let l = &p.look().palette;
    let ink = nodalia_theme::for_egui::color;
    let (top, bottom) = (ink(l.status_danger_fg), ink(l.status_info_fg));
    p.frame(18.0, 8.0, 84.0, 48.0, 4.0, 1.4, ink(l.status_warning_fg));
    p.path(&[(28.0, 46.0), (60.0, 46.0), (92.0, 18.0)], 2.6, bottom);
    p.path(
        &[(28.0, 18.0), (54.0, 18.0), (78.0, 42.0), (92.0, 42.0)],
        2.6,
        top,
    );
    for (x, y) in [(28.0, 18.0), (28.0, 46.0), (92.0, 18.0), (92.0, 42.0)] {
        p.dot(x, y, 4.0, ink(l.status_success_fg));
        p.dot(x, y, 1.6, ink(l.surface_panel));
    }
}

fn track(routing: Routing) -> impl Fn(&Paint) {
    move |p| {
        let ink = p.accent();
        let block = |x, y, w, h| p.rect(x, y, w, h, 3.0, p.faint());
        let w = 3.2;
        match routing {
            Routing::Elbow => {
                p.path(&[(18.0, 48.0), (70.0, 48.0), (102.0, 16.0)], w, ink);
            }
            Routing::Around => {
                block(48.0, 26.0, 24.0, 24.0);
                p.path(
                    &[(18.0, 40.0), (38.0, 20.0), (82.0, 20.0), (102.0, 40.0)],
                    w,
                    ink,
                );
            }
            Routing::AnyAngle => {
                block(48.0, 26.0, 24.0, 24.0);
                p.path(&[(18.0, 50.0), (47.0, 17.0), (102.0, 30.0)], w, ink);
            }
            Routing::Shove => {
                p.path(
                    &[
                        (18.0, 18.0),
                        (36.0, 18.0),
                        (44.0, 10.0),
                        (76.0, 10.0),
                        (84.0, 18.0),
                        (102.0, 18.0),
                    ],
                    w,
                    p.faint(),
                );
                p.path(
                    &[
                        (18.0, 44.0),
                        (30.0, 44.0),
                        (50.0, 24.0),
                        (70.0, 24.0),
                        (90.0, 44.0),
                        (102.0, 44.0),
                    ],
                    w,
                    ink,
                );
                p.shape(&[(56.0, 19.0), (64.0, 19.0), (60.0, 14.0)], p.ink());
            }
        }
        if routing != Routing::Shove {
            let ends = match routing {
                Routing::Elbow => [(18.0, 48.0), (102.0, 16.0)],
                Routing::AnyAngle => [(18.0, 50.0), (102.0, 30.0)],
                _ => [(18.0, 40.0), (102.0, 40.0)],
            };
            for (x, y) in ends {
                p.dot(x, y, 4.6, p.ink());
            }
        }
    }
}

fn trace(weight: Weight) -> impl Fn(&Paint) {
    move |p| {
        p.path(&[(16.0, 8.0), (16.0, 55.0), (106.0, 55.0)], 1.2, p.faint());
        let w = 2.4 * weight.factor();
        p.curve(18.0, 104.0, w, p.accent(), |x| {
            31.0 - 17.0 * ((x - 18.0) / 13.5).sin()
        });
    }
}

/// The circuit of the preview: a divider with a filter, a crossing and a junction.
fn sample() -> Sheet {
    let part = |refdes: &str, id: &str, value: &str, at: (i32, i32), rotation| Part {
        refdes: refdes.to_owned(),
        lib_id: id.to_owned(),
        value: value.to_owned(),
        position: Point::new(at.0, at.1),
        rotation,
        mirror: false,
        model: None,
        fields: Default::default(),
    };
    let wire = |points: &[(i32, i32)]| Wire {
        points: points.iter().map(|p| Point::new(p.0, p.1)).collect(),
    };
    let label = |name: &str, x: i32| Label {
        name: name.to_owned(),
        position: Point::new(x, 0),
        scope: LabelScope::Local,
    };
    let ground = |x: i32, y: i32| PowerPort {
        name: "GND".to_owned(),
        position: Point::new(x, y),
        style: PowerStyle::Ground,
    };
    Sheet {
        name: String::new(),
        parts: vec![
            part("R1", "R", "4.7k", (11, 0), Rotation::R90),
            part("C1", "C", "100n", (20, 5), Rotation::R0),
            part("R2", "R", "10k", (37, 0), Rotation::R90),
            part("R3", "R", "22k", (46, 5), Rotation::R0),
        ],
        wires: vec![
            wire(&[(0, 0), (7, 0)]),
            wire(&[(15, 0), (33, 0)]),
            wire(&[(20, 0), (20, 1)]),
            wire(&[(28, -4), (28, 6)]),
            wire(&[(41, 0), (52, 0)]),
            wire(&[(46, 0), (46, 1)]),
        ],
        junctions: [20, 46]
            .map(|x| Junction {
                position: Point::new(x, 0),
            })
            .to_vec(),
        labels: vec![label("IN", 0), label("OUT", 52)],
        power_ports: vec![ground(20, 9), ground(46, 9)],
        no_connects: Vec::new(),
    }
}

/// Two curves of a filter, drawn as the plots of a result are.
fn plot_preview(painter: &Painter, rect: Rect, look: &Look, s: &Settings) {
    let color = nodalia_theme::for_egui::color;
    let plot = rect.shrink2(vec2(14.0, 12.0));
    painter.rect_filled(rect, 6.0, color(look.palette.surface_panel));
    let axis = Stroke::new(1.0, color(look.palette.border_default));
    if s.plot_grid {
        let grid = Stroke::new(1.0, color(look.palette.border_subtle));
        for i in 1..=10 {
            let x = plot.left() + plot.width() * i as f32 / 10.0;
            painter.vline(x, plot.y_range(), grid);
        }
        for i in 0..4 {
            let y = plot.top() + plot.height() * i as f32 / 4.0;
            painter.hline(plot.x_range(), y, grid);
        }
    }
    painter.hline(plot.x_range(), plot.bottom(), axis);
    painter.vline(plot.left(), plot.y_range(), axis);
    let width = chart::TRACE * s.trace_weight.factor();
    for (slot, size, delay) in [(0, 0.42, 0.0), (1, 0.26, 0.9)] {
        let points = (0..=240)
            .map(|i| {
                let t = i as f32 / 240.0;
                let turn = (t * 3.0 * std::f32::consts::TAU - delay).sin();
                pos2(
                    plot.left() + plot.width() * t,
                    plot.center().y - plot.height() * size * turn,
                )
            })
            .collect();
        let stroke = Stroke::new(width, chart::series_color(look, slot));
        painter.add(egui::Shape::line(points, stroke));
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use super::*;

    fn look() -> Look {
        Look::new(nodalia_theme::engineering::palette(Mode::Light, ACCENT))
    }

    /// Draw every page once by searching for nothing and picking each in turn.
    #[test]
    fn every_page_draws_and_opening_it_changes_nothing() {
        let ctx = egui::Context::default();
        nodalia_theme::engineering::install_fonts(&ctx);
        let look = look();
        let dir = tempfile::tempdir().unwrap();
        let mut thumbs = Thumbs::in_dir(Some(dir.path().to_path_buf()), Arc::new(|_: &Path| None));
        let mut assistant = Some(nodalia_assistant::Assistant::with_settings(
            nodalia_assistant::Settings::default(),
            Arc::new(|| {}),
        ));
        for id in [
            "appearance",
            "panels",
            "language",
            "schematic",
            "canvas",
            "board",
            "simulation",
            "files",
            "updates",
            "assistant",
        ] {
            let mut s = Settings::default();
            for _ in 0..2 {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    go_to(ui.ctx(), id);
                    let changed = show(ui, &look, &mut s, &mut thumbs, &mut assistant);
                    assert!(!changed.changed, "{id}");
                });
                assert!(out.shapes.len() > 20, "{id}");
                out.textures_delta.clear();
            }
            assert_eq!(s, Settings::default(), "{id}");
        }
    }

    #[test]
    fn the_sample_is_wired_like_a_real_sheet() {
        use circuito_core::library::Library;
        let sheet = sample();
        // Every pin of every part ends on a wire or a port: nothing in the picture hangs loose.
        for part in &sheet.parts {
            for pin in circuito_core::edit::pin_points(Library::builtin(), part) {
                let wired = sheet.wires.iter().any(|w| w.points.contains(&pin));
                let port = sheet.power_ports.iter().any(|p| p.position == pin);
                assert!(wired || port, "{} at {pin:?}", part.refdes);
            }
        }
        assert_eq!(circuito_core::schematic::hops::hops(&sheet).len(), 1);
    }
}
