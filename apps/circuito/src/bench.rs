// SPDX-License-Identifier: MIT OR Apache-2.0
//! The instruments beside the drawing: the oscilloscope, the frequency response and the operating
//! point, each as big as what it has to say. What they show is worked out in
//! [`circuito_app::scope`] and [`circuito_app::operating`]; this file draws it.

use std::sync::Arc;

use circuito_app::commands::Cmd;
use circuito_app::format::{axis_label, eng, short};
use circuito_app::i18n::{tr, trf};
use circuito_app::operating::{self, Family, Region};
use circuito_app::plot::{self, Plot};
use circuito_app::probes::Channel;
use circuito_app::scope::{self, Response as Gain, Scope};
use circuito_app::settings::Settings;
use circuito_app::workspace::{analysis_kind, result_kind, Open, RunState, Workspace};
use circuito_core::edit::Item;
use circuito_sim::{AnalysisResult, Kind};
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Rect, RichText, Sense, Stroke, Ui};
use nodalia_theme::engineering::{self as eng_ui, chart, layout, menu, Look};
use nodalia_theme::for_egui::color;
use nodalia_theme::{Accent, Mode};

use crate::widgets::icon_button;
use crate::{canvas, panels, plotview};

const PAD: f32 = 14.0;
const HEADER: f32 = 40.0;

/// What the instruments worked out from the results they show, kept while those stay the same.
#[derive(Default)]
pub struct Bench {
    seen: Option<Seen>,
    scope: Option<Scope>,
    gain: Option<Gain>,
    plots: Vec<(Arc<AnalysisResult>, Plot)>,
}

struct Seen {
    doc: u64,
    tran: Option<Arc<AnalysisResult>>,
    ac: Option<Arc<AnalysisResult>>,
    nets: [Option<String>; 2],
}

fn same(a: &Option<Arc<AnalysisResult>>, b: Option<&Arc<AnalysisResult>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl Bench {
    fn follow(&mut self, doc: &Open) {
        let (tran, ac) = (doc.result_of(Kind::Tran), doc.result_of(Kind::Ac));
        let nets = Channel::ALL.map(|c| doc.probes.get(c).map(|p| p.net.clone()));
        if self.seen.as_ref().is_some_and(|s| {
            s.doc == doc.id && same(&s.tran, tran) && same(&s.ac, ac) && s.nets == nets
        }) {
            return;
        }
        self.scope = tran.and_then(|r| Scope::of(doc, r));
        self.gain = ac.and_then(|r| Gain::of(doc, r));
        self.seen = Some(Seen {
            doc: doc.id,
            tran: tran.cloned(),
            ac: ac.cloned(),
            nets,
        });
    }

    /// The plot of a result that has no instrument of its own.
    fn plot(&mut self, result: &Arc<AnalysisResult>) -> Option<&Plot> {
        let at = self.plots.iter().position(|(r, _)| Arc::ptr_eq(r, result));
        let at = at.unwrap_or_else(|| {
            // A few are plenty: a circuit seldom asks for more than two of these.
            if self.plots.len() > 5 {
                self.plots.clear();
            }
            let plot = plot::build(result, &plot::default_hidden(result));
            self.plots.push((result.clone(), plot));
            self.plots.len() - 1
        });
        self.plots.get(at).map(|(_, p)| p)
    }
}

/// What the person asked of the instruments.
#[derive(Default)]
pub struct Asked {
    pub cmds: Vec<Cmd>,
    /// Put this channel on this net.
    pub probe: Option<(Channel, String)>,
    /// Open this analysis with every signal, in the wide panel.
    pub open: Option<usize>,
}

/// The analyses in the order the instruments go: one for each kind of result, the chosen one when
/// a circuit asks for two of the same.
fn order(doc: &Open) -> Vec<(usize, Kind)> {
    let mut found: Vec<(usize, Kind)> = Vec::new();
    for (i, a) in doc.circuit.analyses().iter().enumerate() {
        let kind = result_kind(a);
        match found.iter_mut().find(|(_, k)| *k == kind) {
            Some(slot) if i == doc.analysis => slot.0 = i,
            Some(_) => {}
            None => found.push((i, kind)),
        }
    }
    found.sort_by_key(|(_, k)| match k {
        Kind::Tran => 0,
        Kind::Ac => 1,
        Kind::Dc => 2,
        Kind::Noise => 3,
        Kind::Op => 4,
        Kind::Tf => 5,
        Kind::Pz => 6,
        Kind::Sens => 7,
    });
    found
}

/// The instruments, one under another in the room `ui` has.
pub fn show(
    ui: &mut Ui,
    look: &Look,
    bench: &mut Bench,
    ws: &Workspace,
    settings: &Settings,
) -> Asked {
    let mut asked = Asked::default();
    let Some(doc) = ws.active() else {
        return asked;
    };
    bench.follow(doc);
    egui::ScrollArea::vertical()
        .id_salt("bench-scroll")
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = layout::GAP;
            if let Some(reason) = &doc.circuit.blocked {
                card(
                    ui,
                    look,
                    tr("Simulation"),
                    |_| {},
                    |ui| {
                        let said = trf("This circuit cannot be simulated: {}", &[reason]);
                        say(ui, look, &said, true);
                    },
                );
                return;
            }
            let order = order(doc);
            if order.is_empty() {
                nothing(ui, look, doc, &mut asked);
            }
            for (i, kind) in order {
                instrument(ui, look, bench, ws, doc, settings, i, kind, &mut asked);
            }
        });
    asked
}

/// The circuit asks for nothing: what can be measured on it.
fn nothing(ui: &mut Ui, look: &Look, doc: &Open, asked: &mut Asked) {
    card(
        ui,
        look,
        tr("Simulation"),
        |_| {},
        |ui| {
            say(
                ui,
                look,
                tr("Nothing is measured on this circuit yet. Choose what to look at."),
                false,
            );
            if !doc.editable() {
                return;
            }
            ui.add_space(6.0);
            for cmd in [Cmd::AddTran, Cmd::AddAc, Cmd::AddOp, Cmd::AddDc] {
                let mut row = menu::Item::new(cmd.translated()).gutter();
                if let Some(icon) = cmd.icon() {
                    row = row.icon(icon);
                }
                if menu::item(ui, look, &row).clicked() {
                    asked.cmds.push(cmd);
                }
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn instrument(
    ui: &mut Ui,
    look: &Look,
    bench: &mut Bench,
    ws: &Workspace,
    doc: &Open,
    settings: &Settings,
    index: usize,
    kind: Kind,
    asked: &mut Asked,
) {
    let p = look.palette;
    let state = doc.runs.get(index).cloned().unwrap_or(RunState::Idle);
    let title = match kind {
        Kind::Tran => tr("Oscilloscope"),
        Kind::Ac => tr("Frequency response"),
        _ => doc
            .circuit
            .analyses()
            .get(index)
            .map_or("", |a| analysis_kind(a).1),
    };
    let quiet = |ui: &mut Ui, text: &str| {
        ui.label(
            RichText::new(text)
                .font(eng_ui::label())
                .color(color(p.text_secondary)),
        );
    };
    let RunState::Done { result, .. } = &state else {
        card(
            ui,
            look,
            title,
            |_| {},
            |ui| {
                waiting(ui, look, &state, ws.progress(index));
            },
        );
        return;
    };
    let mut open = false;
    let point = (kind == Kind::Op)
        .then(|| point_shown(doc, result))
        .flatten();
    let top = bench.gain.as_ref().and_then(|g| g.band).map(|b| b.top);
    let trailing = |ui: &mut Ui| {
        let more = icon_button(
            ui,
            look,
            "fullscreen",
            tr("Every signal, in a large panel"),
            26.0,
            false,
        );
        open = more.clicked();
        match kind {
            Kind::Tran => {
                quiet(ui, tr("Measured"));
                let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                ui.painter()
                    .circle_filled(r.center(), 4.0, color(p.status_success_fg));
            }
            Kind::Ac => {
                if let Some(top) = top {
                    ui.label(
                        RichText::new(eng_db(top))
                            .font(eng_ui::value_font())
                            .color(color(p.text_secondary)),
                    );
                }
            }
            _ => {
                if let Some((name, point)) = &point {
                    let said = match point.region {
                        Some(r) => format!("{name}, {}", region_text(r)),
                        None => name.clone(),
                    };
                    quiet(ui, &said);
                }
            }
        }
    };
    card(ui, look, title, trailing, |ui| match kind {
        Kind::Tran => match &bench.scope {
            Some(s) => oscilloscope(ui, look, doc, s, settings, asked),
            None => say(ui, look, tr("There is no net to look at."), false),
        },
        Kind::Ac => match &bench.gain {
            Some(g) => response(ui, look, g, settings),
            None => say(ui, look, tr("There is no net to look at."), false),
        },
        Kind::Op => match &point {
            Some((_, point)) => operating_point(ui, look, point),
            None => panels::operating_point(ui, look, result, 5),
        },
        Kind::Dc | Kind::Noise => {
            let height = 190.0;
            let size = vec2(ui.available_width(), height);
            ui.allocate_ui(size, |ui| {
                ui.set_min_height(height);
                if let Some(plot) = bench.plot(result) {
                    plotview::show(ui, look, plot, settings, "bench");
                }
            });
        }
        Kind::Tf | Kind::Sens => panels::operating_point(ui, look, result, 6),
        Kind::Pz => {
            ui.allocate_ui(vec2(ui.available_width(), 150.0), |ui| {
                panels::pole_zero_list(ui, look, result);
            });
        }
    });
    if open {
        asked.open = Some(index);
    }
}

/// A panel as tall as what is in it, with its name over a hair line.
fn card(
    ui: &mut Ui,
    look: &Look,
    title: &str,
    trailing: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui),
) {
    let p = &look.palette;
    egui::Frame::NONE
        .fill(color(p.surface_panel))
        .corner_radius(layout::ISLAND_RADIUS)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                vec2(width, HEADER),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add_space(PAD - 6.0);
                    ui.label(
                        RichText::new(title)
                            .font(eng_ui::panel_title())
                            .color(color(p.text_primary)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(8.0 - 6.0);
                        trailing(ui);
                    });
                },
            );
            let (line, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
            ui.painter().rect_filled(line, 0.0, color(p.border_subtle));
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(PAD as i8 - 2, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    body(ui);
                });
        });
}

fn say(ui: &mut Ui, look: &Look, text: &str, wrong: bool) {
    let p = &look.palette;
    let ink = if wrong {
        p.status_danger_fg
    } else {
        p.text_secondary
    };
    ui.add(
        egui::Label::new(RichText::new(text).font(eng_ui::body()).color(color(ink)))
            .wrap()
            .selectable(false),
    );
}

/// An analysis with no result: why, or how far it is.
fn waiting(ui: &mut Ui, look: &Look, state: &RunState, progress: Option<f32>) {
    let p = &look.palette;
    match state {
        RunState::Failed(m) => say(ui, look, &trf("The simulation failed: {}", &[m]), true),
        RunState::Cancelled => say(ui, look, tr("Stopped before it finished."), false),
        RunState::Queued(_) | RunState::Running(_) => {
            say(ui, look, tr("Simulating…"), false);
            ui.add_space(8.0);
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
            ui.painter().rect_filled(bar, 3.0, color(p.control_track));
            let f = progress.unwrap_or(0.0).clamp(0.02, 1.0);
            let done = Rect::from_min_size(bar.min, vec2(bar.width() * f, bar.height()));
            ui.painter().rect_filled(done, 3.0, color(p.accent_default));
        }
        _ => say(
            ui,
            look,
            tr("Not measured yet. Press Simulate (F5)."),
            false,
        ),
    }
}

/// The screen is dark in both themes, as a screen is.
fn screen_look() -> Look {
    Look::new(eng_ui::palette(Mode::Dark, Accent::Circuito))
}

fn oscilloscope(
    ui: &mut Ui,
    look: &Look,
    doc: &Open,
    s: &Scope,
    settings: &Settings,
    asked: &mut Asked,
) {
    let dark = screen_look();
    let width = ui.available_width();
    let (screen, response) =
        ui.allocate_exact_size(vec2(width, (width * 0.5).round()), Sense::hover());
    draw_screen(ui, &dark, screen, s, settings);
    if let Some(at) = response.hover_pos() {
        read_screen(ui, look, screen, s, at, &response);
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for c in Channel::ALL {
            let value = s.trace(c).map_or_else(
                || "—".to_owned(),
                |t| {
                    let step = short(t.division, "V/div");
                    // The sign of an input that leaves out what does not change.
                    if t.coupled() && width > 350.0 {
                        format!("{step} AC")
                    } else {
                        step
                    }
                },
            );
            let chip = readout(
                ui,
                look,
                Some(canvas::probe_ink(&dark, c)),
                c.letter(),
                &value,
            );
            let chip = chip.on_hover_text(trf("Net of probe {}", &[c.letter()]));
            nets_menu(ui, look, doc, c, &chip, asked);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            readout(ui, look, None, "", &short(s.division(), "s/div"));
        });
    });
    ui.add_space(10.0);
    readings(ui, look, s);
}

fn draw_screen(ui: &Ui, dark: &Look, rect: Rect, s: &Scope, settings: &Settings) {
    let p = &dark.palette;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 8.0, color(p.surface_sunken));
    let (dx, dy) = (
        rect.width() / scope::ACROSS as f32,
        rect.height() / scope::UP as f32,
    );
    let line = |middle: bool| {
        let ink = if middle {
            p.border_strong
        } else {
            p.border_subtle
        };
        Stroke::new(1.0, color(ink))
    };
    for i in 1..scope::ACROSS {
        let x = rect.left() + dx * i as f32;
        painter.vline(x, rect.y_range(), line(i * 2 == scope::ACROSS));
    }
    for i in 1..scope::UP {
        let y = rect.top() + dy * i as f32;
        painter.hline(rect.x_range(), y, line(i * 2 == scope::UP));
    }
    let span = (s.time.1 - s.time.0).max(f64::MIN_POSITIVE);
    for c in Channel::ALL {
        let Some(t) = s.trace(c) else {
            continue;
        };
        let points: Vec<_> = t
            .points
            .iter()
            .map(|(x, y)| {
                pos2(
                    rect.left() + rect.width() * ((x - s.time.0) / span) as f32,
                    rect.center().y - dy * t.height(*y) as f32,
                )
            })
            .collect();
        let width = chart::TRACE * settings.trace_weight.factor();
        painter.add(egui::Shape::line(
            points,
            Stroke::new(width, canvas::probe_ink(dark, c)),
        ));
    }
}

/// The instant under the pointer and the volts of each trace there.
fn read_screen(
    ui: &Ui,
    look: &Look,
    rect: Rect,
    s: &Scope,
    at: egui::Pos2,
    response: &egui::Response,
) {
    let f = f64::from((at.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
    let t = s.time.0 + (s.time.1 - s.time.0) * f;
    let dark = screen_look();
    let across = Stroke::new(1.0, color(dark.palette.text_tertiary));
    ui.painter_at(rect).vline(at.x, rect.y_range(), across);
    response.clone().on_hover_ui_at_pointer(|ui| {
        let row = |ui: &mut Ui, name: &str, value: String| {
            ui.label(
                RichText::new(format!("{name}  {value}"))
                    .font(eng_ui::value_font())
                    .color(color(look.palette.text_primary)),
            );
        };
        row(ui, "t", eng(t, "s"));
        for c in Channel::ALL {
            if let Some((_, v)) = s.trace(c).and_then(|x| plot::nearest(&x.points, t)) {
                row(ui, c.letter(), eng(v, "V"));
            }
        }
    });
}

/// A setting of the screen, on a plate of its own.
fn readout(
    ui: &mut Ui,
    look: &Look,
    dot: Option<Color32>,
    name: &str,
    value: &str,
) -> egui::Response {
    let p = &look.palette;
    let font = FontId::new(11.5, FontFamily::Monospace);
    let galley = |text: &str, ink| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font.clone(), color(ink))
    };
    let name = galley(name, p.text_secondary);
    let value = galley(value, p.text_primary);
    let lead = if dot.is_some() {
        20.0 + name.size().x + 6.0
    } else {
        10.0
    };
    let size = vec2(lead + value.size().x + 10.0, 28.0);
    let sense = if dot.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let fill = if dot.is_some() && response.hovered() {
        p.control_bg_hover
    } else {
        p.control_bg
    };
    ui.painter().rect_filled(rect, 7.0, color(fill));
    let y = |g: &egui::Galley| rect.center().y - g.size().y / 2.0;
    if let Some(dot) = dot {
        ui.painter()
            .circle_filled(pos2(rect.left() + 11.0, rect.center().y), 3.5, dot);
        let at = pos2(rect.left() + 20.0, y(&name));
        ui.painter().galley(at, name, color(p.text_secondary));
    }
    let at = pos2(rect.left() + lead, y(&value));
    ui.painter().galley(at, value, color(p.text_primary));
    response
}

/// The nets a probe can be put on.
fn nets_menu(
    ui: &Ui,
    look: &Look,
    doc: &Open,
    channel: Channel,
    chip: &egui::Response,
    asked: &mut Asked,
) {
    let _ = ui;
    let now = doc.probes.get(channel).map(|p| p.net.clone());
    menu::popup(egui::Popup::menu(chip), look).show(|ui| {
        ui.set_width(200.0);
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show(ui, |ui| {
                for net in doc.probe_nets() {
                    let mut row = menu::Item::new(&net).gutter();
                    if now.as_deref() == Some(net.as_str()) {
                        row = row.icon("check");
                    }
                    if menu::item(ui, look, &row).clicked() {
                        asked.probe = Some((channel, net.clone()));
                        ui.close();
                    }
                }
            });
    });
}

/// What is read on the two traces, in a table.
fn readings(ui: &mut Ui, look: &Look, s: &Scope) {
    let p = &look.palette;
    let read = |c: Channel| s.trace(c).map(|t| t.reading);
    let none = || "—".to_owned();
    let of = |f: &dyn Fn(circuito_app::measure::Reading) -> String| {
        Channel::ALL.map(|c| read(c).map_or_else(none, f))
    };
    let head = Channel::ALL.map(|c| {
        s.trace(c)
            .map_or_else(none, |t| format!("{} {}", c.letter(), t.net))
    });
    let (gain, phase) = s.transfer.map_or_else(
        || (none(), none()),
        |(g, d)| (circuito_app::region::shown(&three(g)), half_turn(d)),
    );
    let rows = [
        ("", head),
        (tr("Peak"), of(&|r| eng(r.peak, "V"))),
        (
            tr("Frequency"),
            of(&|r| r.frequency.map_or_else(none, |f| eng(f, "Hz"))),
        ),
        (tr("Gain and phase"), [gain, phase]),
    ];
    let width = ui.available_width();
    for (i, (name, values)) in rows.iter().enumerate() {
        let (r, response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
        let painter = ui.painter_at(r);
        painter.text(
            r.left_center() + vec2(2.0, 0.0),
            Align2::LEFT_CENTER,
            *name,
            eng_ui::body(),
            color(p.text_secondary),
        );
        for (value, x) in values
            .iter()
            .zip([r.right() - width * 0.27, r.right() - 2.0])
        {
            painter.text(
                pos2(x, r.center().y),
                Align2::RIGHT_CENTER,
                value,
                eng_ui::value_font(),
                color(if i == 0 {
                    p.text_secondary
                } else {
                    p.text_primary
                }),
            );
        }
        response.widget_info(|| {
            let said = format!("{name} {}", values.join(" "));
            egui::WidgetInfo::labeled(egui::Role::Label, true, said)
        });
    }
}

/// A phase in whole degrees. Half a turn is the same forwards and backwards, and is said forwards.
fn half_turn(degrees: f64) -> String {
    let whole = degrees.round();
    format!(
        "{:.0}°",
        if whole <= -180.0 {
            whole + 360.0
        } else {
            whole
        }
    )
}

/// A pure number with three figures.
fn three(v: f64) -> String {
    let digits = match v.abs() {
        a if a >= 100.0 => 0,
        a if a >= 10.0 => 1,
        a if a >= 0.01 => 2,
        _ => 4,
    };
    format!("{v:.digits$}")
}

fn eng_db(v: f64) -> String {
    // No minus before a zero.
    let v = if v.abs() < 0.05 { 0.0 } else { v };
    circuito_app::region::shown(&format!("{v:.1} dB"))
}

fn response(ui: &mut Ui, look: &Look, g: &Gain, settings: &Settings) {
    let p = &look.palette;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 158.0), Sense::hover());
    let plot = Rect::from_min_max(rect.min + vec2(30.0, 4.0), rect.max - vec2(4.0, 20.0));
    let (Some(first), Some(last)) = (g.points.first(), g.points.last()) else {
        return;
    };
    let (f0, f1) = (first.0.log10(), last.0.log10().max(first.0.log10() + 1e-9));
    let (lo, hi) = g.range();
    let x = |f: f64| plot.left() + plot.width() * ((f.log10() - f0) / (f1 - f0)) as f32;
    let y = |db: f64| plot.bottom() - plot.height() * ((db - lo) / (hi - lo)) as f32;
    let painter = ui.painter_at(rect);
    let hair = Stroke::new(1.0, color(p.border_subtle));
    let label = |at, align, text: String| {
        painter.text(
            at,
            align,
            text,
            FontId::new(10.5, FontFamily::Monospace),
            color(p.text_secondary),
        );
    };
    painter.rect_stroke(plot, 0.0, hair, egui::StrokeKind::Inside);
    let decades = (f0.ceil() as i32)..=(f1.floor() as i32);
    // A label every decade, or every other one when there are many.
    let every = if decades.clone().count() > 5 { 2 } else { 1 };
    for (i, d) in decades.enumerate() {
        let f = 10f64.powi(d);
        if settings.plot_grid {
            painter.vline(x(f), plot.y_range(), hair);
        }
        let at = pos2(x(f), plot.bottom() + 5.0);
        if i % every == 0 && at.x < plot.right() - 26.0 && at.x > plot.left() - 1.0 {
            // The first one starts at the edge, clear of the lowest level beside it.
            let align = if at.x < plot.left() + 8.0 {
                Align2::LEFT_TOP
            } else {
                Align2::CENTER_TOP
            };
            label(at, align, axis_label(f));
        }
    }
    label(
        plot.right_bottom() + vec2(0.0, 5.0),
        Align2::RIGHT_TOP,
        "Hz".to_owned(),
    );
    let step = if hi - lo > 80.0 {
        40.0
    } else if hi - lo > 40.0 {
        20.0
    } else {
        10.0
    };
    let mut db = lo;
    while db <= hi + 1e-9 {
        if settings.plot_grid {
            painter.hline(plot.x_range(), y(db), hair);
        }
        label(
            pos2(plot.left() - 6.0, y(db)),
            Align2::RIGHT_CENTER,
            format!("{db:.0}"),
        );
        db += step;
    }
    // Which gain it is, in the corner a response leaves free: over the end of the low ones.
    let of = match &g.from {
        Some(a) => trf("From {} to {}", &[a, &g.net]),
        None => trf("Level at {}", &[&g.net]),
    };
    let sinks = last.1 < (lo + hi) / 2.0;
    painter.text(
        if sinks {
            plot.left_bottom() + vec2(8.0, -6.0)
        } else {
            plot.right_bottom() - vec2(8.0, 6.0)
        },
        if sinks {
            Align2::LEFT_BOTTOM
        } else {
            Align2::RIGHT_BOTTOM
        },
        of,
        eng_ui::caption(),
        color(p.text_secondary),
    );
    let inside = painter.with_clip_rect(plot);
    let points = g.points.iter().map(|(f, db)| pos2(x(*f), y(*db))).collect();
    let trace = Stroke::new(
        chart::TRACE * settings.trace_weight.factor(),
        color(p.accent_default),
    );
    inside.add(egui::Shape::line(points, trace));
    if let Some(band) = g.band {
        let level = band.top - circuito_app::measure::HALF_POWER_DB;
        for (f, high) in [(band.low, false), (band.high, true)] {
            let Some(f) = f else {
                continue;
            };
            let at = pos2(x(f), y(level));
            for dash in egui::Shape::dashed_line(
                &[at, pos2(at.x, plot.bottom())],
                Stroke::new(1.0, color(p.text_tertiary)),
                3.0,
                3.0,
            ) {
                painter.add(dash);
            }
            painter.circle(
                at,
                4.5,
                color(p.surface_panel),
                Stroke::new(2.0, color(p.accent_default)),
            );
            let align = if high || at.x > plot.center().x {
                Align2::RIGHT_TOP
            } else {
                Align2::LEFT_TOP
            };
            let side = if align == Align2::LEFT_TOP { 8.0 } else { -8.0 };
            painter.text(
                at + vec2(side, 8.0),
                align,
                format!("−3 dB, {}", short(f, "Hz")),
                FontId::new(11.0, FontFamily::Monospace),
                color(p.text_primary),
            );
        }
    }
    let over = resp.hover_pos().filter(|at| plot.contains(*at));
    if let Some(at) = over {
        let f = 10f64.powf(f0 + (f1 - f0) * f64::from((at.x - plot.left()) / plot.width()));
        if let Some((f, db)) = plot::nearest(&g.points, f) {
            painter.vline(
                x(f),
                plot.y_range(),
                Stroke::new(1.0, color(p.text_tertiary)),
            );
            painter.circle_filled(pos2(x(f), y(db)), 3.5, color(p.accent_default));
            resp.on_hover_text_at_pointer(format!("{}  {}", eng(f, "Hz"), eng_db(db)));
        }
    }
}

/// The part whose operating point is shown: the selected one, else the first transistor.
fn point_shown(doc: &Open, result: &AnalysisResult) -> Option<(String, operating::Point)> {
    let netlist = doc.circuit.netlist.as_deref()?;
    let picked = match doc.items.iter().collect::<Vec<_>>().as_slice() {
        [Item::Part(k)] => doc
            .current_sheet()
            .and_then(|s| s.parts.get(*k))
            .map(|p| p.refdes.clone()),
        _ => None,
    };
    let of = |name: String| {
        operating::point_of(netlist, result, &name).map(|point| (name.clone(), point))
    };
    picked
        .and_then(of)
        .or_else(|| operating::first_transistor(netlist).and_then(|n| of(n.to_owned())))
}

fn region_text(r: Region) -> &'static str {
    match r {
        Region::Active => tr("active region"),
        Region::Saturation => tr("saturation"),
        Region::CutOff => tr("cut off"),
    }
}

/// The current, the voltage and the power of a part, in large figures.
fn operating_point(ui: &mut Ui, look: &Look, point: &operating::Point) {
    let (current, voltage) = match point.family {
        Family::Plain => ("", ""),
        Family::Bipolar => ("C", "CE"),
        Family::Mosfet => ("D", "DS"),
    };
    let columns = [
        (tr("Current"), "I", current, point.amps.map(|v| eng(v, "A"))),
        (tr("Voltage"), "V", voltage, Some(eng(point.volts, "V"))),
        (tr("Power"), "", "", point.watts.map(|v| eng(v, "W"))),
    ];
    let p = &look.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let each = rect.width() / 3.0;
    for (i, (name, letter, sub, value)) in columns.iter().enumerate() {
        let left = rect.left() + 2.0 + each * i as f32;
        let quiet = color(p.text_secondary);
        let title = if sub.is_empty() {
            (*name).to_owned()
        } else {
            format!("{name} {letter}")
        };
        let end = painter.text(
            pos2(left, rect.top() + 9.0),
            Align2::LEFT_CENTER,
            title,
            eng_ui::body(),
            quiet,
        );
        painter.text(
            pos2(end.right() + 1.0, rect.top() + 13.0),
            Align2::LEFT_CENTER,
            sub,
            FontId::new(9.0, FontFamily::Proportional),
            quiet,
        );
        let value = value.clone().unwrap_or_else(|| "—".to_owned());
        let (number, unit) = value.split_once(' ').unwrap_or((&value, ""));
        let end = painter.text(
            pos2(left, rect.top() + 34.0),
            Align2::LEFT_CENTER,
            number,
            FontId::new(20.0, FontFamily::Monospace),
            color(p.text_primary),
        );
        painter.text(
            pos2(end.right() + 5.0, rect.top() + 36.5),
            Align2::LEFT_CENTER,
            unit,
            FontId::new(12.0, FontFamily::Monospace),
            quiet,
        );
        let at = Rect::from_min_size(pos2(left, rect.top()), vec2(each - 4.0, rect.height()));
        ui.interact(at, ui.scope_id().with(("op-value", i)), Sense::hover())
            .widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{name} {value}"))
            });
    }
}
