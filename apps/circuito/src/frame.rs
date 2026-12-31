// SPDX-License-Identifier: MIT OR Apache-2.0
//! What every workspace has around it: the mode island and the toolbar island over the page, and
//! the status island under it. A workspace only says which tools it has; they lose their words
//! and then go to a menu as the window gets narrow.

use circuito_app::commands::Cmd;
use circuito_app::i18n::tr;
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Rect, Response, Sense, Ui};
use egui::{Stroke, UiBuilder};

use nodalia_theme::engineering::{self as eng, layout, menu, mode, Look};
use nodalia_theme::for_egui::color;

use crate::widgets::{drafted, paint_icon};

/// How tall the mode island and the toolbar are.
pub const TOP: f32 = 48.0;
const BUTTON: f32 = 34.0;
const ICON: f32 = 22.0;
const PAD: f32 = 7.0;
const SPACE: f32 = 2.0;
const RULE: f32 = 13.0;

/// A tool of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tool {
    pub cmd: Cmd,
    /// The word beside its icon while there is room; `None` for a tool that is only an icon.
    pub label: Option<&'static str>,
    pub on: bool,
    pub enabled: bool,
}

impl Tool {
    pub fn new(cmd: Cmd) -> Tool {
        Tool {
            cmd,
            label: None,
            on: false,
            enabled: true,
        }
    }

    pub fn named(cmd: Cmd, label: &'static str) -> Tool {
        Tool {
            label: Some(label),
            ..Tool::new(cmd)
        }
    }

    pub fn on(self, on: bool) -> Tool {
        Tool { on, ..self }
    }

    pub fn enabled(self, enabled: bool) -> Tool {
        Tool { enabled, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Tool(Tool),
    Rule,
}

/// How the document is doing, at the right of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Good,
    Warning,
    Bad,
}

/// What the document is doing, and what a click on it opens.
pub struct State {
    pub mood: Mood,
    pub icon: &'static str,
    pub text: String,
    pub cmd: Cmd,
}

/// The analysis the filled button runs, with a menu to pick another.
pub struct Picker {
    pub name: String,
    /// Its values, shorter and quieter: `3 ms`.
    pub detail: String,
    /// The analyses the circuit asks for: the icon, the name and the line itself.
    pub entries: Vec<(&'static str, String, String)>,
    pub chosen: usize,
    /// What the menu has under them.
    pub more: Vec<Tool>,
}

/// What a workspace puts in the bar.
pub struct Bar<'a> {
    pub items: &'a [Item],
    pub state: Option<State>,
    /// What people do most here: the filled button at the start, and whether it can run now.
    pub primary: Option<(Cmd, &'static str, bool)>,
    pub picker: Option<Picker>,
}

/// What was asked for.
#[derive(Default)]
pub struct Asked {
    pub cmds: Vec<Cmd>,
    /// The analysis that was picked.
    pub analysis: Option<usize>,
}

/// The workspaces, in the order of the mode island.
const MODES: [Cmd; 3] = [Cmd::ShowSchematic, Cmd::ShowBoard, Cmd::ShowNetlist];

/// The mode island and, at its right, the toolbar.
pub fn top(ui: &mut Ui, look: &Look, rect: Rect, current: usize, bar: &Bar, asked: &mut Asked) {
    let modes = [
        mode::Entry {
            icon: "module-schematic",
            name: tr("Schematic"),
            line: tr("Draw, check and simulate"),
        },
        mode::Entry {
            icon: "module-board",
            name: tr("Board"),
            line: tr("Parts and tracks"),
        },
        mode::Entry {
            icon: "module-spice",
            name: tr("Netlist"),
            line: tr("Read and run a netlist"),
        },
    ];
    let name = modes.get(current).map_or("", |m| m.name);
    let width = layout::BROWSER_WIDTH
        .max(mode::row_width(ui, name))
        .min(rect.width() * 0.4);
    let island = Rect::from_min_size(rect.min, vec2(width, rect.height()));
    let selector = mode::Selector {
        label: tr("Workspace"),
        modes: &modes,
        selected: current,
    };
    if let Some(cmd) = mode::island(ui, look, island, &selector).and_then(|i| MODES.get(i)) {
        asked.cmds.push(*cmd);
    }
    let rest = Rect::from_min_max(pos2(island.right() + layout::GAP, rect.top()), rect.max);
    if rest.width() > 80.0 {
        toolbar(ui, look, rest, bar, asked);
    }
}

fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(eng::SEMIBOLD.into()))
}

fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER)
        .size()
        .x
}

fn item_width(ui: &Ui, item: &Item, words: bool) -> f32 {
    match item {
        Item::Rule => RULE,
        Item::Tool(Tool {
            label: Some(label), ..
        }) if words => 7.0 + ICON + 6.0 + text_width(ui, label, eng::label()) + 11.0,
        _ => BUTTON,
    }
}

/// How much the state at the right end says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    InWords,
    WithItsIcon,
    Nothing,
}

/// How the bar is drawn in the room it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plan {
    words: bool,
    state: Said,
    /// How many items stay in the bar; the others are in the menu.
    shown: usize,
}

/// Fits the bar in `room`: the state loses its words, then the tools do, then the
/// last ones go.
fn plan(widths: [&[f32]; 2], state: [f32; 2], room: f32) -> Plan {
    let sum = |w: &[f32]| w.iter().map(|w| w + SPACE).sum::<f32>();
    let [icons, words] = widths;
    for (named, state_shown, needs) in [
        (true, Said::InWords, sum(words) + state[0]),
        (true, Said::WithItsIcon, sum(words) + state[1]),
        (true, Said::Nothing, sum(words)),
        (false, Said::InWords, sum(icons) + state[0]),
        (false, Said::WithItsIcon, sum(icons) + state[1]),
        (false, Said::Nothing, sum(icons)),
    ] {
        if needs <= room {
            return Plan {
                words: named,
                state: state_shown,
                shown: icons.len(),
            };
        }
    }
    let mut left = room - BUTTON - SPACE;
    let mut shown = 0;
    for w in icons {
        left -= w + SPACE;
        if left < 0.0 {
            break;
        }
        shown += 1;
    }
    Plan {
        words: false,
        state: Said::Nothing,
        shown,
    }
}

fn toolbar(ui: &mut Ui, look: &Look, rect: Rect, bar: &Bar, asked: &mut Asked) {
    let p = &look.palette;
    ui.painter()
        .rect_filled(rect, layout::ISLAND_RADIUS, color(p.surface_panel));
    let right = rect.right() - PAD;
    let mid = rect.center().y;
    let mut x = rect.left() + PAD + 1.0;
    if let Some((cmd, label, enabled)) = bar.primary {
        let icon = cmd.icon();
        let extra = icon.map_or(0.0, |_| 22.0);
        let w = text_width(ui, label, semibold(12.5)) + 28.0 + extra;
        let r = Rect::from_min_size(pos2(x, mid - 16.0), vec2(w, 32.0));
        if primary(ui, look, r, cmd, label, icon, enabled).clicked() && enabled {
            asked.cmds.push(cmd);
        }
        x = r.right() + 6.0;
    }
    if let Some(picker) = &bar.picker {
        x = pick(ui, look, pos2(x, mid), picker, asked);
        x = rule(ui, look, x, mid);
    } else if bar.primary.is_some() {
        x = rule(ui, look, x, mid);
    }
    let state = bar
        .state
        .as_ref()
        .map_or([0.0, 0.0], |s| [state_width(ui, s) + 12.0, BUTTON + 8.0]);
    let widths =
        |words| -> Vec<f32> { bar.items.iter().map(|i| item_width(ui, i, words)).collect() };
    let (icons, words) = (widths(false), widths(true));
    let plan = plan([&icons, &words], state, right - x);
    if let Some(s) = bar.state.as_ref().filter(|_| plan.state != Said::Nothing) {
        let named = plan.state == Said::InWords;
        let w = if named { state_width(ui, s) } else { BUTTON };
        let r = Rect::from_min_size(pos2(right - w, mid - BUTTON / 2.0), vec2(w, BUTTON));
        if chip(ui, look, r, s, named).clicked() {
            asked.cmds.push(s.cmd);
        }
    }
    for (item, (icon_w, word_w)) in bar
        .items
        .iter()
        .zip(icons.iter().zip(&words))
        .take(plan.shown)
    {
        let w = if plan.words { *word_w } else { *icon_w };
        let r = Rect::from_min_size(pos2(x, mid - BUTTON / 2.0), vec2(w, BUTTON));
        match item {
            Item::Rule => {
                let line = Stroke::new(1.0, color(p.border_subtle));
                let across = (mid - 11.0)..=(mid + 11.0);
                ui.painter().vline(r.center().x, across, line);
            }
            Item::Tool(tool) => {
                if button(ui, look, r, tool, plan.words).clicked() && tool.enabled {
                    asked.cmds.push(tool.cmd);
                }
            }
        }
        x += w + SPACE;
    }
    let rest = bar.items.get(plan.shown..).unwrap_or(&[]);
    if !rest.is_empty() {
        let r = Rect::from_min_size(pos2(x, mid - BUTTON / 2.0), vec2(BUTTON, BUTTON));
        more(ui, look, r, rest, asked);
    }
}

/// A hair line between two groups; returns where the next one starts.
fn rule(ui: &Ui, look: &Look, x: f32, mid: f32) -> f32 {
    let line = Stroke::new(1.0, color(look.palette.border_subtle));
    ui.painter()
        .vline(x + RULE / 2.0, (mid - 11.0)..=(mid + 11.0), line);
    x + RULE + SPACE
}

fn state_width(ui: &Ui, state: &State) -> f32 {
    7.0 + ICON + 6.0 + text_width(ui, &state.text, eng::label()) + 11.0
}

/// How the document is doing: a button that opens what there is to say about it.
fn chip(ui: &mut Ui, look: &Look, rect: Rect, state: &State, named: bool) -> Response {
    let p = &look.palette;
    let resp = ui.interact(rect, ui.scope_id().with("state-tool"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &state.text));
    let ink = surface(ui, look, rect, &resp, false, true);
    let center = pos2(rect.left() + 7.0 + ICON / 2.0, rect.center().y);
    let place = Rect::from_center_size(center, vec2(ICON, ICON));
    glyph(ui, look, place, state.icon, ink, true);
    if !named {
        // A dot says that there is something to look at.
        let dot = match state.mood {
            Mood::Good => None,
            Mood::Warning => Some(p.status_warning_fg),
            Mood::Bad => Some(p.status_danger_fg),
        };
        if let Some(dot) = dot {
            ui.painter()
                .circle_filled(place.right_top() + vec2(1.0, 1.0), 3.5, color(dot));
        }
        let hint = format!("{}. {}", state.text, hint(state.cmd));
        return resp.on_hover_text(hint);
    }
    let said = match state.mood {
        Mood::Good => ink,
        Mood::Warning => color(p.status_warning_fg),
        Mood::Bad => color(p.status_danger_fg),
    };
    ui.painter().text(
        pos2(place.right() + 6.0, rect.center().y),
        Align2::LEFT_CENTER,
        &state.text,
        eng::label(),
        said,
    );
    resp.on_hover_text(hint(state.cmd))
}

/// The analysis the filled button runs. Returns where it ends.
fn pick(ui: &mut Ui, look: &Look, at: egui::Pos2, picker: &Picker, asked: &mut Asked) -> f32 {
    let p = &look.palette;
    let name = text_width(ui, &picker.name, eng::label());
    let detail = text_width(ui, &picker.detail, eng::value_font());
    let gap = if picker.detail.is_empty() { 0.0 } else { 7.0 };
    let w = 10.0 + name + gap + detail + 6.0 + 16.0 + 8.0;
    let rect = Rect::from_min_size(pos2(at.x, at.y - BUTTON / 2.0), vec2(w, BUTTON));
    let resp = ui.interact(rect, ui.scope_id().with("analysis-tool"), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Analysis to simulate"))
    });
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let _ = surface(ui, look, rect, &resp, false, true);
    let mut x = rect.left() + 10.0;
    ui.painter().text(
        pos2(x, at.y),
        Align2::LEFT_CENTER,
        &picker.name,
        eng::label(),
        color(p.text_primary),
    );
    x += name + gap;
    ui.painter().text(
        pos2(x, at.y),
        Align2::LEFT_CENTER,
        &picker.detail,
        eng::value_font(),
        color(p.text_secondary),
    );
    let arrow = Rect::from_center_size(pos2(rect.right() - 15.0, at.y), vec2(14.0, 14.0));
    let ink = color(if open {
        p.accent_text
    } else {
        p.text_secondary
    });
    glyph(ui, look, arrow, "chevron-down", ink, true);
    let resp = resp.on_hover_text(tr("Analysis to simulate"));
    menu::popup(egui::Popup::menu(&resp), look).show(|ui| {
        ui.set_width(290.0);
        for (i, (icon, name, line)) in picker.entries.iter().enumerate() {
            let row = menu::Item::new(name)
                .gutter()
                .icon(if i == picker.chosen { "check" } else { icon })
                .shortcut(line);
            if menu::item(ui, look, &row).clicked() {
                asked.analysis = Some(i);
                ui.close();
            }
        }
        if !picker.entries.is_empty() {
            menu::separator(ui, look);
        }
        for tool in &picker.more {
            let mut row = menu::Item::new(tool.cmd.translated())
                .gutter()
                .enabled(tool.enabled);
            if let Some(icon) = tool.cmd.icon() {
                row = row.icon(icon);
            }
            if menu::item(ui, look, &row).clicked() && tool.enabled {
                asked.cmds.push(tool.cmd);
                ui.close();
            }
        }
    });
    rect.right() + 4.0
}

pub fn hint(cmd: Cmd) -> String {
    match cmd.shortcut_label(cfg!(target_os = "macos")) {
        Some(s) => format!("{}  {s}", cmd.translated()),
        None => cmd.translated().to_owned(),
    }
}

/// The fill of a tool, its focus ring and its icon's ink.
fn surface(ui: &Ui, look: &Look, rect: Rect, resp: &Response, on: bool, enabled: bool) -> Color32 {
    let p = &look.palette;
    let fill = if on {
        Some(p.accent_subtle)
    } else if enabled && resp.is_pointer_button_down_on() {
        Some(p.control_bg_pressed)
    } else if enabled && resp.hovered() {
        Some(p.control_bg_hover)
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, 8.0, color(fill));
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            8.0,
            Stroke::new(2.0, color(p.border_focus)),
            egui::StrokeKind::Inside,
        );
    }
    color(if !enabled {
        p.text_disabled
    } else if on {
        p.accent_text
    } else {
        p.text_primary
    })
}

/// Paints the icon called `name`, whether it is one of the system's or a tool only Circuito has.
pub fn glyph(ui: &Ui, look: &Look, rect: Rect, name: &str, ink: Color32, enabled: bool) {
    let accent = if enabled {
        color(look.palette.accent_default)
    } else {
        ink
    };
    let mut painter = ui.painter().clone();
    if !enabled && drafted(name) {
        painter.multiply_opacity(0.45);
    }
    paint_icon(&painter, look, rect, name, ink, accent);
}

fn button(ui: &mut Ui, look: &Look, rect: Rect, tool: &Tool, words: bool) -> Response {
    let sense = if tool.enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, ui.scope_id().with(("tool", tool.cmd.id())), sense);
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            tool.enabled,
            tool.on,
            tool.cmd.translated(),
        )
    });
    let ink = surface(ui, look, rect, &resp, tool.on, tool.enabled);
    let label = tool.label.filter(|_| words);
    let center = if label.is_some() {
        pos2(rect.left() + 7.0 + ICON / 2.0, rect.center().y)
    } else {
        rect.center()
    };
    let place = Rect::from_center_size(center, vec2(ICON, ICON));
    glyph(
        ui,
        look,
        place,
        tool.cmd.icon().unwrap_or("menu"),
        ink,
        tool.enabled,
    );
    if let Some(label) = label {
        ui.painter().text(
            pos2(place.right() + 6.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            eng::label(),
            ink,
        );
    }
    resp.on_hover_text(hint(tool.cmd))
}

fn primary(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    cmd: Cmd,
    label: &str,
    icon: Option<&str>,
    enabled: bool,
) -> Response {
    let p = &look.palette;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, ui.scope_id().with("primary-tool"), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, cmd.translated()));
    let fill = if !enabled {
        p.control_bg
    } else if resp.is_pointer_button_down_on() {
        p.accent_pressed
    } else if resp.hovered() {
        p.accent_hover
    } else {
        p.accent_default
    };
    ui.painter().rect_filled(rect, 9.0, color(fill));
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            11.0,
            Stroke::new(2.0, color(p.border_focus)),
            egui::StrokeKind::Inside,
        );
    }
    let ink = color(if enabled {
        p.text_on_accent
    } else {
        p.text_disabled
    });
    let mut x = rect.left() + 14.0;
    if let Some(name) = icon {
        let place = Rect::from_center_size(pos2(x + 8.0, rect.center().y), vec2(17.0, 17.0));
        paint_icon(ui.painter(), look, place, name, ink, ink);
        x += 22.0;
    }
    ui.painter().text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        semibold(12.5),
        ink,
    );
    resp.on_hover_text(hint(cmd))
}

/// The tools that did not fit.
fn more(ui: &mut Ui, look: &Look, rect: Rect, items: &[Item], asked: &mut Asked) {
    let resp = ui.interact(rect, ui.scope_id().with("more-tools"), Sense::click());
    let name = tr("More tools");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let ink = surface(ui, look, rect, &resp, false, true);
    let place = Rect::from_center_size(rect.center(), vec2(ICON - 2.0, ICON - 2.0));
    glyph(ui, look, place, "more-horizontal", ink, true);
    menu::popup(egui::Popup::menu(&resp.on_hover_text(name)), look).show(|ui| {
        ui.set_width(250.0);
        for (i, item) in items.iter().enumerate() {
            match item {
                Item::Rule if i > 0 => {
                    menu::separator(ui, look);
                }
                Item::Tool(tool) => {
                    let shortcut = tool.cmd.shortcut_label(cfg!(target_os = "macos"));
                    let mut row = menu::Item::new(tool.cmd.translated())
                        .gutter()
                        .enabled(tool.enabled);
                    if let Some(icon) = tool.cmd.icon() {
                        row = row.icon(icon);
                    }
                    if let Some(s) = &shortcut {
                        row = row.shortcut(s);
                    }
                    if menu::item(ui, look, &row).clicked() && tool.enabled {
                        asked.cmds.push(tool.cmd);
                        ui.close();
                    }
                }
                Item::Rule => {}
            }
        }
    });
}

/// The status island: what `add` draws, in one row.
pub fn status(ui: &mut Ui, look: &Look, rect: Rect, add: impl FnOnce(&mut Ui)) {
    ui.painter().rect_filled(
        rect,
        layout::ISLAND_RADIUS,
        color(look.palette.surface_panel),
    );
    let inner = rect.shrink2(vec2(6.0, 0.0));
    ui.scope_builder(UiBuilder::new().max_rect(inner).id_salt("status"), |ui| {
        ui.shrink_clip_rect(rect);
        add(ui);
    });
}

/// How big the page is, with a button at each side.
pub fn zoom(ui: &mut Ui, look: &Look, percent: u32, cmds: &mut Vec<Cmd>) {
    let p = &look.palette;
    // The status bar's right side is laid out from the right.
    for (cmd, sign) in [(Cmd::ZoomIn, "+"), (Cmd::FitView, ""), (Cmd::ZoomOut, "−")] {
        let text = if sign.is_empty() {
            format!("{percent} %")
        } else {
            sign.to_owned()
        };
        let w = if sign.is_empty() { 52.0 } else { 22.0 };
        let (r, resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, cmd.translated()));
        let _ = surface(ui, look, r, &resp, false, true);
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            text,
            if sign.is_empty() {
                eng::value_font()
            } else {
                FontId::proportional(15.0)
            },
            color(p.text_secondary),
        );
        if resp.on_hover_text(hint(cmd)).clicked() {
            cmds.push(cmd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_loses_its_state_then_its_words_then_its_last_tools() {
        let icons = [34.0; 10];
        let words = [90.0; 10];
        let fit = |room| plan([&icons, &words], [80.0, 40.0], room);
        let all = |words, state| Plan {
            words,
            state,
            shown: 10,
        };
        assert_eq!(fit(1100.0), all(true, Said::InWords));
        assert_eq!(fit(980.0), all(true, Said::WithItsIcon));
        assert_eq!(fit(930.0), all(true, Said::Nothing));
        assert_eq!(fit(500.0), all(false, Said::InWords));
        assert_eq!(fit(410.0), all(false, Said::WithItsIcon));
        assert_eq!(fit(365.0), all(false, Said::Nothing));
        let tight = fit(200.0);
        assert_eq!(tight.shown, 4, "{tight:?}");
        assert_eq!(fit(10.0).shown, 0);
    }
}
