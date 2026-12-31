// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rows of the navigator: a part with the symbol it has on the sheet, and an analysis with what
//! it works out, the line that asks for it and how its run is going.

use circuito_app::i18n::tr;
use circuito_app::workspace::{analysis_kind, describe, RunState};
use circuito_core::library::Library;
use circuito_core::netlist::Analysis;
use circuito_core::schematic::Part;
use egui::{
    pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui,
};
use nodalia_theme::engineering::{self as eng_ui, layout, Look};
use nodalia_theme::for_egui::color;
use nodalia_theme::icons;

use crate::canvas;

const PART_ROW: f32 = 32.0;
const ANALYSIS_ROW: f32 = 46.0;
/// Room for the symbol of a part.
const SYMBOL: f32 = 26.0;
const MARK: f32 = 14.0;

/// The surface of a row, and the ink its text has on it.
fn row(ui: &mut Ui, look: &Look, height: f32, selected: bool) -> (Rect, Response, Color32) {
    let p = &look.palette;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let fill = if selected {
        Some(p.accent_subtle)
    } else if response.hovered() || response.has_focus() {
        Some(p.control_bg_hover)
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter()
            .rect_filled(rect, layout::ROW_RADIUS, color(fill));
    }
    let ink = color(if selected {
        p.accent_text
    } else {
        p.text_primary
    });
    (rect, response, ink)
}

/// One line of text cut with an ellipsis at `width`, as wide as it is drawn.
fn cut(
    painter: &Painter,
    text: &str,
    font: FontId,
    ink: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
    job.wrap.max_width = width.max(0.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    painter.ctx().fonts_mut(|f| f.layout_job(job))
}

/// A part of the sheet: its symbol, its reference and, at the end of the row, its value.
pub fn part_row(
    ui: &mut Ui,
    look: &Look,
    lib: &Library,
    part: &Part,
    selected: bool,
    zigzag: bool,
) -> Response {
    let p = &look.palette;
    let (rect, response, ink) = row(ui, look, PART_ROW, selected);
    let symbol = Rect::from_center_size(
        pos2(rect.left() + 24.0, rect.center().y),
        vec2(SYMBOL, SYMBOL),
    );
    let painter = ui.painter_at(rect);
    canvas::symbol(&painter, symbol, lib, &part.lib_id, ink, zigzag);
    let left = rect.left() + 46.0;
    let name = painter.text(
        pos2(left, rect.center().y),
        Align2::LEFT_CENTER,
        &part.refdes,
        eng_ui::label(),
        ink,
    );
    let right = rect.right() - 10.0;
    let value = cut(
        &painter,
        &part.value,
        eng_ui::value_font(),
        color(p.text_secondary),
        right - name.right() - 12.0,
    );
    let at = pos2(
        right - value.size().x,
        rect.center().y - value.size().y / 2.0,
    );
    painter.galley(at, value, color(p.text_secondary));
    let said = format!("{} {}", part.refdes, part.value);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::TreeItem, true, selected, said.trim_end())
    });
    response
}

/// An analysis: what it works out, the line that asks for it, and how its run is going.
pub fn analysis_row(
    ui: &mut Ui,
    look: &Look,
    analysis: &Analysis,
    run: &RunState,
    progress: Option<f32>,
    selected: bool,
) -> Response {
    let p = &look.palette;
    let (rect, response, ink) = row(ui, look, ANALYSIS_ROW, selected);
    let (icon, name) = analysis_kind(analysis);
    let painter = ui.painter_at(rect);
    if let Some(glyph) = icons::get(icon) {
        let at =
            Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), vec2(20.0, 20.0));
        icons::suite::paint_color_tool(&painter, at, glyph, ink, color(p.accent_default));
    }
    let left = rect.left() + 46.0;
    let mark = pos2(rect.right() - 10.0 - MARK / 2.0, rect.center().y);
    let room = mark.x - MARK - left;
    let title = cut(&painter, name, eng_ui::label(), ink, room);
    painter.galley(pos2(left, rect.top() + 6.0), title, ink);
    let faint = color(p.text_secondary);
    let line = cut(
        &painter,
        &describe(analysis),
        eng_ui::value_font(),
        faint,
        room,
    );
    painter.galley(pos2(left, rect.top() + 24.0), line, faint);
    run_mark(&painter, look, mark, run, progress);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::TreeItem,
            true,
            selected,
            format!("{name}, {}", state(run)),
        )
    });
    response.on_hover_text(state(run))
}

/// How a run is going, in words.
fn state(run: &RunState) -> &str {
    match run {
        RunState::Idle => tr("Not run yet. Press Run (F5)."),
        RunState::Queued(_) | RunState::Running(_) => tr("Simulating…"),
        RunState::Done { .. } => tr("Result ready"),
        RunState::Failed(m) => m,
        RunState::Cancelled => tr("Stopped before it finished."),
    }
}

/// The state of a run as a mark: nothing until it is run, a ring that fills while it runs, and then
/// a disc with how it ended.
fn run_mark(painter: &Painter, look: &Look, at: Pos2, run: &RunState, progress: Option<f32>) {
    let p = &look.palette;
    let r = MARK / 2.0;
    let on_disc = Stroke::new(1.6, color(p.surface_panel));
    match run {
        RunState::Idle => {}
        RunState::Queued(_) | RunState::Running(_) => {
            painter.circle_stroke(at, r - 1.0, Stroke::new(2.0, color(p.control_track)));
            let done = progress.unwrap_or(0.0).clamp(0.0, 1.0);
            let points: Vec<Pos2> = (0..=32)
                .map(|i| {
                    let a = std::f32::consts::TAU * (done * i as f32 / 32.0 - 0.25);
                    at + vec2(a.cos(), a.sin()) * (r - 1.0)
                })
                .collect();
            painter.add(Shape::line(
                points,
                Stroke::new(2.0, color(p.accent_default)),
            ));
        }
        RunState::Done { .. } => {
            painter.circle_filled(at, r, color(p.status_success_fg));
            let tick = [vec2(-3.0, 0.2), vec2(-0.9, 2.3), vec2(3.1, -2.2)];
            painter.add(Shape::line(tick.map(|d| at + d).to_vec(), on_disc));
        }
        RunState::Failed(_) => {
            painter.circle_filled(at, r, color(p.status_danger_fg));
            for (a, b) in [
                (vec2(-2.4, -2.4), vec2(2.4, 2.4)),
                (vec2(-2.4, 2.4), vec2(2.4, -2.4)),
            ] {
                painter.line_segment([at + a, at + b], on_disc);
            }
        }
        RunState::Cancelled => {
            painter.circle_filled(at, r, color(p.text_tertiary));
            let block = Rect::from_center_size(at, vec2(5.0, 5.0));
            painter.rect_filled(block, 1.0, color(p.surface_panel));
        }
    }
}
