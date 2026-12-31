// SPDX-License-Identifier: MIT OR Apache-2.0
//! The panels around the drawing: the navigator, the properties, the rules check, the simulation
//! panel, the netlist, the status bar and Home. They draw and collect what the person did; the
//! workspace carries it out.

use std::time::Duration;

use circuito_app::commands::Cmd;
use circuito_app::findings;
use circuito_app::format::eng;
use circuito_app::geometry::{Selection, View};
use circuito_app::i18n::{tr, trf};
use circuito_app::plot;
use circuito_app::region::shown;
use circuito_app::settings::Settings;
use circuito_app::workspace::{describe, short_names, Open, RunState, Workspace};
use circuito_erc::Severity;
use circuito_sim::Unit;
use egui::{vec2, Align2, Color32, Rect, RichText, Sense, Stroke, Ui};
use nodalia_theme::engineering::{self as eng_ui, Look, TreeHit, TreeRow};
use nodalia_theme::for_egui::color;

use crate::plotview;
use crate::tree;
use crate::widgets::{action_button, icon_button};

/// The most parts the navigator lists; a bigger sheet says how many more there are.
const MAX_LISTED: usize = 500;

fn top_down() -> egui::Layout {
    egui::Layout::top_down(egui::Align::Min)
}

fn caption(look: &Look, text: impl Into<String>) -> RichText {
    RichText::new(text.into())
        .font(eng_ui::caption())
        .color(color(look.palette.text_secondary))
}

/// A read-only value in the monospaced face, cut at the panel's edge (the whole text is its
/// tooltip) instead of running out of the window.
fn value(ui: &mut Ui, look: &Look, text: &str) -> egui::Response {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(eng_ui::value_font())
                .color(color(look.palette.text_primary)),
        )
        .truncate(),
    )
    .on_hover_text(text)
}

fn centred_message(ui: &mut Ui, look: &Look, text: &str) {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        eng_ui::body(),
        color(look.palette.text_secondary),
    );
}

// --- Navigator ----------------------------------------------------------------------------------

pub fn navigator(ui: &mut Ui, look: &Look, ws: &mut Workspace, zigzag: bool) {
    let Some(doc) = ws.active() else {
        eng_ui::panel_header(ui, look, tr("Navigator"), |_| {});
        centred_message(ui, look, tr("No circuit is open."));
        return;
    };
    let lib = doc.library();
    let mut pick_sheet: Option<usize> = None;
    let mut pick_part: Option<usize> = None;
    let mut pick_analysis: Option<usize> = None;
    let bounds = ui.available_rect_before_wrap();
    ui.set_clip_rect(ui.clip_rect().intersect(bounds));
    egui::ScrollArea::vertical()
        .id_salt("navigator-scroll")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if let Some(schematic) = &doc.circuit.schematic {
                eng_ui::panel_header(ui, look, tr("Sheets"), |ui| {
                    ui.label(caption(look, schematic.sheets.len().to_string()));
                });
                for (i, sheet) in schematic.sheets.iter().enumerate() {
                    let (_, hit) = eng_ui::tree_row(
                        ui,
                        look,
                        &TreeRow {
                            depth: 0,
                            expanded: Some(i == doc.sheet),
                            icon: "file",
                            label: &sheet.name,
                            selected: i == doc.sheet,
                            muted: false,
                        },
                    );
                    if hit != TreeHit::None {
                        pick_sheet = Some(i);
                    }
                    if i == doc.sheet {
                        for (k, part) in sheet.parts.iter().take(MAX_LISTED).enumerate() {
                            let selected =
                                doc.selection == Some(Selection::Part { sheet: i, part: k });
                            if tree::part_row(ui, look, &lib, part, selected, zigzag).clicked() {
                                pick_part = Some(k);
                            }
                        }
                        if sheet.parts.len() > MAX_LISTED {
                            let more = sheet.parts.len() - MAX_LISTED;
                            ui.label(caption(
                                look,
                                trf("and {} more parts", &[&more.to_string()]),
                            ));
                        }
                    }
                }
                ui.add_space(8.0);
            }
            eng_ui::panel_header(ui, look, tr("Analyses"), |ui| {
                ui.label(caption(look, doc.runs.len().to_string()));
            });
            if doc.runs.is_empty() {
                ui.label(caption(look, tr("The circuit asks for no analysis.")));
            }
            for (i, (run, analysis)) in doc.runs.iter().zip(doc.circuit.analyses()).enumerate() {
                let progress = ws.progress(i);
                let selected = i == doc.analysis;
                if tree::analysis_row(ui, look, analysis, run, progress, selected).clicked() {
                    pick_analysis = Some(i);
                }
            }
            let notices: Vec<&String> = doc.circuit.warnings.iter().collect();
            if !notices.is_empty() || doc.circuit.blocked.is_some() {
                ui.add_space(8.0);
                eng_ui::panel_header(ui, look, tr("Notices"), |_| {});
                if let Some(reason) = &doc.circuit.blocked {
                    ui.add(
                        egui::Label::new(
                            RichText::new(reason)
                                .font(eng_ui::caption())
                                .color(color(look.palette.status_danger_fg)),
                        )
                        .wrap(),
                    );
                }
                for w in notices.iter().take(20) {
                    ui.add(egui::Label::new(caption(look, w.as_str())).wrap());
                }
            }
        });
    if let Some(i) = pick_sheet {
        if let Some(doc) = ws.active_mut() {
            if doc.sheet != i {
                doc.sheet = i;
                doc.selection = None;
                doc.fit_pending = true;
            }
        }
    }
    if let Some(part) = pick_part {
        let sheet = ws.active().map_or(0, |d| d.sheet);
        ws.select(Some(Selection::Part { sheet, part }));
    }
    if let Some(i) = pick_analysis {
        ws.choose_analysis(i);
    }
}

// --- Rules check --------------------------------------------------------------------------------

fn severity_style(look: &Look, s: Severity) -> (&'static str, Color32) {
    let p = &look.palette;
    match s {
        Severity::Error => ("error", color(p.status_danger_fg)),
        Severity::Warning => ("warning", color(p.status_warning_fg)),
        Severity::Info => ("info", color(p.status_info_fg)),
    }
}

pub fn rules(ui: &mut Ui, look: &Look, ws: &mut Workspace, cmds: &mut Vec<Cmd>) {
    let Some(doc) = ws.active() else {
        centred_message(ui, look, tr("No circuit is open."));
        return;
    };
    let Some(report) = &doc.circuit.report else {
        centred_message(
            ui,
            look,
            tr("The rules check reads schematics. A SPICE deck has no drawing to check."),
        );
        return;
    };
    let (errors, warnings, notes) = doc.counts();
    let p = &look.palette;
    let mut picked: Option<usize> = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        for (n, icon, text, s) in [
            (errors, "error", tr("errors"), Severity::Error),
            (warnings, "warning", tr("warnings"), Severity::Warning),
            (notes, "info", tr("notes"), Severity::Info),
        ] {
            let (_, ink) = severity_style(look, s);
            crate::widgets::icon(
                ui,
                icon,
                16.0,
                if n > 0 { ink } else { color(p.text_tertiary) },
            );
            ui.label(
                RichText::new(format!("{n} {text}"))
                    .font(eng_ui::body())
                    .color(if n > 0 {
                        color(p.text_primary)
                    } else {
                        color(p.text_tertiary)
                    }),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(!report.violations.is_empty(), |ui| {
                if icon_button(ui, look, "arrow-down", tr("Next finding"), 28.0, false).clicked() {
                    cmds.push(Cmd::NextProblem);
                }
                if icon_button(ui, look, "arrow-up", tr("Previous finding"), 28.0, false).clicked()
                {
                    cmds.push(Cmd::PreviousProblem);
                }
            });
        });
    });
    ui.add_space(4.0);
    if report.violations.is_empty() {
        centred_message(ui, look, tr("No findings. The rules check passed."));
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("rules-scroll")
        .auto_shrink([false, true])
        .show_rows(ui, 44.0, report.violations.len(), |ui, range| {
            for i in range {
                let Some(v) = report.violations.get(i) else {
                    continue;
                };
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                let selected = doc.finding == Some(i);
                if selected {
                    ui.painter().rect_filled(rect, 7.0, color(p.accent_subtle));
                } else if response.hovered() {
                    ui.painter()
                        .rect_filled(rect, 7.0, color(p.control_bg_hover));
                }
                let (icon, ink) = severity_style(look, v.severity);
                let icon_rect =
                    Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), vec2(18.0, 18.0));
                if let Some(glyph) = nodalia_theme::icons::get(icon) {
                    nodalia_theme::icons::suite::paint_tool(
                        ui.painter(),
                        icon_rect,
                        glyph,
                        ink,
                        ink,
                    );
                }
                let clip = ui.painter().with_clip_rect(rect.shrink2(vec2(0.0, 0.0)));
                clip.text(
                    rect.left_top() + vec2(36.0, 7.0),
                    Align2::LEFT_TOP,
                    format!(
                        "{}  ·  {}",
                        findings::title(v.rule),
                        findings::severity_word(v.severity)
                    ),
                    eng_ui::body(),
                    if selected {
                        color(p.accent_text)
                    } else {
                        color(p.text_primary)
                    },
                );
                let detail = if v.message.is_empty() {
                    findings::items(v)
                } else {
                    v.message.clone()
                };
                let mut job = egui::text::LayoutJob::simple_singleline(
                    detail,
                    eng_ui::caption(),
                    color(p.text_secondary),
                );
                job.wrap.max_width = (rect.width() - 56.0).max(40.0);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                let galley = ui.fonts_mut(|f| f.layout_job(job));
                clip.galley(
                    rect.left_top() + vec2(36.0, 25.0),
                    galley,
                    color(p.text_secondary),
                );
                clip.text(
                    rect.right_top() + vec2(-10.0, 7.0),
                    Align2::RIGHT_TOP,
                    v.code,
                    eng_ui::value_font(),
                    color(p.text_tertiary),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, findings::title(v.rule))
                });
                if response.clicked() {
                    picked = Some(i);
                }
            }
        });
    if let Some(i) = picked {
        ws.select_finding(i);
    }
}

// --- Simulation ---------------------------------------------------------------------------------

pub fn simulation(
    ui: &mut Ui,
    look: &Look,
    ws: &mut Workspace,
    settings: &Settings,
    cmds: &mut Vec<Cmd>,
) {
    let p = &look.palette;
    let Some(i) = ws.active_index() else {
        centred_message(ui, look, tr("No circuit is open."));
        return;
    };
    let busy = ws.busy();
    let progress = ws.progress(ws.active().map_or(0, |d| d.analysis));
    let (blocked, count, chosen) = match ws.active() {
        Some(d) => (d.circuit.blocked.clone(), d.runs.len(), d.analysis),
        None => return,
    };
    let _ = i;
    let mut pick: Option<usize> = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if busy {
            if action_button(ui, look, "stop", tr("Stop")).clicked() {
                cmds.push(Cmd::Stop);
            }
        } else {
            ui.add_enabled_ui(blocked.is_none() && count > 0, |ui| {
                if action_button(ui, look, "run", tr("Run")).clicked() {
                    cmds.push(Cmd::Run);
                }
            });
        }
        ui.add_space(8.0);
        if let Some(doc) = ws.active() {
            let analyses = doc.circuit.analyses();
            for (k, (name, a)) in short_names(analyses).iter().zip(analyses).enumerate() {
                let tab = eng_ui::ribbon_tab(ui, look, name, k == chosen);
                if tab.on_hover_text(describe(a)).clicked() {
                    pick = Some(k);
                }
            }
        }
    });
    if let Some(k) = pick {
        ws.choose_analysis(k);
    }
    ui.add_space(4.0);

    if let Some(reason) = &blocked {
        ui.add(
            egui::Label::new(
                RichText::new(trf("This circuit cannot be simulated: {}", &[reason]))
                    .font(eng_ui::body())
                    .color(color(p.status_danger_fg)),
            )
            .wrap(),
        );
        return;
    }
    if count == 0 {
        centred_message(
            ui,
            look,
            tr("This circuit asks for no analysis. Add a .op, .dc, .ac or .tran line."),
        );
        return;
    }

    let Some(doc) = ws.active_mut() else {
        return;
    };
    let state = doc
        .runs
        .get(doc.analysis)
        .cloned()
        .unwrap_or(RunState::Idle);
    match state {
        RunState::Idle => centred_message(ui, look, tr("Not run yet. Press Run (F5).")),
        RunState::Queued(_) | RunState::Running(_) => {
            let rect = ui.available_rect_before_wrap();
            ui.allocate_rect(rect, Sense::hover());
            let w = 280.0_f32.min(rect.width() - 40.0).max(80.0);
            let bar = Rect::from_center_size(rect.center(), vec2(w, 6.0));
            ui.painter().rect_filled(bar, 3.0, color(p.control_track));
            let f = progress.unwrap_or(0.0).clamp(0.0, 1.0);
            let fill = Rect::from_min_size(bar.min, vec2(bar.width() * f.max(0.02), bar.height()));
            ui.painter().rect_filled(fill, 3.0, color(p.accent_default));
            ui.painter().text(
                bar.center_top() - vec2(0.0, 12.0),
                Align2::CENTER_BOTTOM,
                format!("{}  {:.0}%", tr("Simulating…"), f * 100.0),
                eng_ui::body(),
                color(p.text_primary),
            );
        }
        RunState::Failed(m) => {
            ui.add(
                egui::Label::new(
                    RichText::new(trf("The simulation failed: {}", &[&m]))
                        .font(eng_ui::body())
                        .color(color(p.status_danger_fg)),
                )
                .wrap(),
            );
        }
        RunState::Cancelled => centred_message(ui, look, tr("Stopped before it finished.")),
        RunState::Done { result, elapsed } => {
            let footer = footer_text(&result, elapsed);
            let footed = footer_height(ui) > 0.0;
            if result.kind == circuito_sim::Kind::Pz {
                pole_zero_list(ui, look, &result);
            } else if matches!(
                result.kind,
                circuito_sim::Kind::Op | circuito_sim::Kind::Tf | circuito_sim::Kind::Sens
            ) {
                values(ui, look, &result);
            } else {
                let signals = plot::signals(&result);
                let hidden = doc.hidden.clone();
                let plot = doc.plot();
                let mut toggled: Option<String> = None;
                ui.horizontal_top(|ui| {
                    let side = 196.0;
                    let plot_w = (ui.available_width() - side - 8.0).max(120.0);
                    let h = (ui.available_height() - footer_height(ui)).max(60.0);
                    ui.allocate_ui_with_layout(vec2(plot_w, h), top_down(), |ui| {
                        if let Some(plot) = &plot {
                            plotview::show(ui, look, plot, settings, "wide");
                        }
                    });
                    ui.allocate_ui_with_layout(vec2(side, h), top_down(), |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("signals-scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.label(caption(look, tr("Signals")));
                                for s in &signals {
                                    let shown = !hidden.contains(&s.name);
                                    if signal_row(ui, look, &s.name, s.slot, shown).clicked() {
                                        toggled = Some(s.name.clone());
                                    }
                                }
                            });
                    });
                });
                if let Some(name) = toggled {
                    ws.toggle_signal(&name);
                }
            }
            if footed {
                ui.label(caption(look, footer));
            }
        }
    }
}

/// The room to leave under the results for the line that says how they were worked out: none in a
/// panel so low that the results need it all.
fn footer_height(ui: &Ui) -> f32 {
    if ui.available_height() < 90.0 {
        0.0
    } else {
        22.0
    }
}

fn footer_text(result: &circuito_sim::AnalysisResult, elapsed: Duration) -> String {
    let info = &result.info;
    let mut text = trf(
        "Solved in {} · {} · Newton iterations: {}",
        &[
            &duration_text(elapsed),
            &info.engine,
            &info.newton_iterations.to_string(),
        ],
    );
    if info.accepted_steps > 0 {
        text.push_str(&format!(
            " · {}",
            trf("{} steps", &[&info.accepted_steps.to_string()])
        ));
    }
    text.push_str(&format!(" · reltol {:.0e}", info.reltol));
    if let Some(w) = info.warnings.first() {
        text.push_str(&format!(" · {w}"));
    }
    text
}

fn signal_row(ui: &mut Ui, look: &Look, name: &str, slot: usize, shown: bool) -> egui::Response {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, 6.0, color(p.control_bg_hover));
    }
    let swatch = Rect::from_center_size(rect.left_center() + vec2(12.0, 0.0), vec2(12.0, 12.0));
    let c = plotview::series_color(look, slot);
    if shown {
        ui.painter().rect_filled(swatch, 3.0, c);
    } else {
        ui.painter()
            .rect_stroke(swatch, 3.0, Stroke::new(1.5, c), egui::StrokeKind::Inside);
    }
    ui.painter().text(
        rect.left_center() + vec2(28.0, 0.0),
        Align2::LEFT_CENTER,
        name,
        eng_ui::value_font(),
        if shown {
            color(p.text_primary)
        } else {
            color(p.text_tertiary)
        },
    );
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, shown, name));
    response
}

/// The first `most` values of a result, one under another.
pub fn operating_point(
    ui: &mut Ui,
    look: &Look,
    result: &circuito_sim::AnalysisResult,
    most: usize,
) {
    let rows = plot::operating_point(result);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, (name, v, u)) in rows.iter().take(most).enumerate() {
            result_row(ui, look, name, &eng(*v, unit_text(*u)), i % 2 == 0);
        }
        if rows.len() > most {
            ui.add_space(4.0);
            let more = rows.len() - most;
            ui.label(caption(look, trf("and {} more", &[&more.to_string()])));
        }
    });
}

fn values(ui: &mut Ui, look: &Look, result: &circuito_sim::AnalysisResult) {
    let rows = plot::operating_point(result);
    let is = |want: Unit| move |r: &&(String, f64, Unit)| r.2 == want;
    let groups: [(&str, Vec<_>); 3] = [
        (tr("Voltages"), rows.iter().filter(is(Unit::Volt)).collect()),
        (
            tr("Currents"),
            rows.iter().filter(is(Unit::Ampere)).collect(),
        ),
        (
            tr("Values"),
            rows.iter()
                .filter(|r| !matches!(r.2, Unit::Volt | Unit::Ampere))
                .collect(),
        ),
    ];
    let shown = groups.iter().filter(|(_, r)| !r.is_empty()).count().max(1) as f32;
    let h = (ui.available_height() - footer_height(ui)).max(40.0);
    egui::ScrollArea::vertical()
        .id_salt("op-scroll")
        .max_height(h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 24.0;
                let width = ((ui.available_width() - 24.0 * (shown - 1.0)) / shown)
                    .clamp(120.0, VALUES_WIDTH);
                for (title, rows) in groups.iter().filter(|(_, r)| !r.is_empty()) {
                    ui.allocate_ui_with_layout(vec2(width, 0.0), top_down(), |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(caption(look, *title));
                        ui.add_space(4.0);
                        for (i, (name, v, u)) in rows.iter().enumerate() {
                            result_row(ui, look, name, &eng(*v, unit_text(*u)), i % 2 == 0);
                        }
                    });
                }
            });
        });
}

/// The widest a column of results gets: a name and its value stay close enough to read across.
const VALUES_WIDTH: f32 = 300.0;

fn unit_text(u: Unit) -> &'static str {
    match u {
        Unit::Volt => "V",
        Unit::Ampere => "A",
        Unit::VoltPerRootHz => "V/√Hz",
        Unit::AmpPerRootHz => "A/√Hz",
        Unit::Ratio => "",
        Unit::Ohm => "Ω",
        Unit::RadPerSecond => "rad/s",
        Unit::Hertz => "Hz",
        Unit::VoltPerOhm => "V/Ω",
    }
}

/// A signal and its value at the two ends of a row; every other row is tinted.
fn result_row(ui: &mut Ui, look: &Look, name: &str, value: &str, tinted: bool) {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    if tinted {
        ui.painter()
            .rect_filled(rect, 6.0, color(p.control_bg).gamma_multiply(0.6));
    }
    let painter = ui.painter_at(rect);
    let font = eng_ui::value_font();
    painter.text(
        rect.left_center() + vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        name,
        font.clone(),
        color(p.text_secondary),
    );
    painter.text(
        rect.right_center() - vec2(10.0, 0.0),
        Align2::RIGHT_CENTER,
        value,
        font,
        color(p.text_primary),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{name} {value}"))
    });
}

/// The poles, then the zeros, of a `.pz` result: position in rad/s and the frequency it means.
pub fn pole_zero_list(ui: &mut Ui, look: &Look, result: &circuito_sim::AnalysisResult) {
    let table = &result.table;
    let col = |name: &str, i: usize| table.signal(name).and_then(|s| s.real(i)).unwrap_or(0.0);
    if table.axis.is_empty() {
        centred_message(ui, look, tr("No poles or zeros."));
        return;
    }
    let h = (ui.available_height() - footer_height(ui)).max(40.0);
    egui::ScrollArea::vertical()
        .id_salt("pz-scroll")
        .max_height(h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            eng_ui::properties(ui, "pz-table", |ui| {
                let (mut poles, mut zeros) = (0, 0);
                for i in 0..table.axis.len() {
                    let is_zero = col("zero", i) > 0.5;
                    let label = if is_zero {
                        zeros += 1;
                        trf("Zero {}", &[&zeros.to_string()])
                    } else {
                        poles += 1;
                        trf("Pole {}", &[&poles.to_string()])
                    };
                    let (re, im) = (col("Re(s)", i), col("Im(s)", i));
                    let mut text = eng(re, "rad/s");
                    if im != 0.0 {
                        let sign = if im < 0.0 { "−" } else { "+" };
                        text.push_str(&format!(" {sign} j{}", eng(im.abs(), "rad/s")));
                    }
                    text.push_str(&format!("  ·  {}", eng(col("|s|/2pi", i), "Hz")));
                    eng_ui::property(ui, look, &label, |ui| value(ui, look, &text));
                }
            });
        });
}

pub fn duration_text(d: Duration) -> String {
    let micros = d.as_micros();
    if micros < 1000 {
        format!("{micros} µs")
    } else if micros < 1_000_000 {
        shown(&format!("{:.1} ms", micros as f64 / 1000.0))
    } else {
        shown(&format!("{:.2} s", d.as_secs_f64()))
    }
}

// --- Netlist ------------------------------------------------------------------------------------

pub fn netlist(ui: &mut Ui, look: &Look, doc: &Open) {
    let p = &look.palette;
    let lines = &doc.circuit.netlist_lines;
    if lines.is_empty() {
        centred_message(ui, look, tr("There is no netlist for this circuit."));
        return;
    }
    let row = 18.0;
    let font = eng_ui::value_font();
    let digits = lines.len().to_string().len();
    egui::ScrollArea::both()
        .id_salt("netlist-scroll")
        .auto_shrink([false, false])
        .show_rows(ui, row, lines.len(), |ui, range| {
            for i in range {
                let Some(line) = lines.get(i) else {
                    continue;
                };
                let ink = if line.starts_with('*') {
                    color(p.text_tertiary)
                } else if line.starts_with('.') {
                    color(p.accent_text)
                } else {
                    color(p.text_primary)
                };
                let mut job = egui::text::LayoutJob::default();
                job.append(
                    &format!("{:>digits$}  ", i + 1),
                    0.0,
                    egui::TextFormat::simple(font.clone(), color(p.text_tertiary)),
                );
                job.append(line, 0.0, egui::TextFormat::simple(font.clone(), ink));
                ui.add(egui::Label::new(job).extend());
            }
            if doc.circuit.netlist_cut {
                ui.label(caption(
                    look,
                    tr("The netlist is longer; only the start is shown."),
                ));
            }
        });
}

// --- Status bar ---------------------------------------------------------------------------------

/// What the status bar reports besides the open document.
#[derive(Clone, Copy)]
pub struct StatusInfo {
    pub busy: bool,
    pub lost: bool,
    pub hover: Option<(f32, f32)>,
    /// The open circuit has a text form.
    pub code: bool,
}

/// How the circuit is doing, in a word and the colour of the word.
fn doing(look: &Look, doc: &Open, info: StatusInfo) -> (&'static str, Color32) {
    let p = &look.palette;
    if info.lost {
        return (
            tr("The simulation engine stopped"),
            color(p.status_danger_fg),
        );
    }
    if doc.is_board() {
        return if doc.drc_busy {
            (tr("Checking…"), color(p.accent_text))
        } else {
            (tr("Checked"), color(p.text_primary))
        };
    }
    if info.busy {
        (tr("Simulating…"), color(p.accent_text))
    } else if doc.result().is_some() {
        (tr("Solved"), color(p.text_primary))
    } else if matches!(doc.runs.get(doc.analysis), Some(RunState::Failed(_))) {
        (tr("Simulation failed"), color(p.status_danger_fg))
    } else {
        (tr("Ready"), color(p.text_primary))
    }
}

/// What the document is made of: "8 components, 5 nodes, 10 iterations".
fn made_of(doc: &Open) -> String {
    let counted = |n: usize, one: &'static str, many: &'static str| {
        if n == 1 {
            tr(one).to_owned()
        } else {
            trf(many, &[&n.to_string()])
        }
    };
    if let Some(board) = &doc.circuit.board {
        let mut said = vec![counted(
            board.footprints.len(),
            "1 footprint",
            "{} footprints",
        )];
        if !doc.airwires.is_empty() {
            said.push(trf("{} to route", &[&doc.airwires.len().to_string()]));
        }
        return said.join(", ");
    }
    let mut said = Vec::new();
    match &doc.circuit.schematic {
        Some(s) => {
            let parts: usize = s.sheets.iter().map(|sh| sh.parts.len()).sum();
            said.push(counted(parts, "1 component", "{} components"));
        }
        None => said.push(counted(
            doc.circuit.netlist_lines.len(),
            "1 line",
            "{} lines",
        )),
    }
    if let Some(netlist) = &doc.circuit.netlist {
        // The first node is the ground every voltage is measured from.
        let nodes = netlist.nodes.len().saturating_sub(1);
        said.push(counted(nodes, "1 node", "{} nodes"));
    }
    if let Some(result) = doc.result() {
        let n = result.info.newton_iterations;
        said.push(counted(n, "1 iteration", "{} iterations"));
    }
    said.join(", ")
}

pub fn status(
    ui: &mut Ui,
    look: &Look,
    doc: Option<&Open>,
    settings: &Settings,
    info: StatusInfo,
    cmds: &mut Vec<Cmd>,
) {
    let p = &look.palette;
    let Some(doc) = doc else {
        return;
    };
    eng_ui::status_bar(
        ui,
        |ui| {
            let (word, ink) = doing(look, doc, info);
            ui.label(
                RichText::new(word)
                    .font(egui::FontId::new(
                        13.0,
                        egui::FontFamily::Name(eng_ui::SEMIBOLD.into()),
                    ))
                    .color(ink),
            );
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(RichText::new(made_of(doc)).color(color(p.text_secondary)))
                    .truncate(),
            );
        },
        |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let board = doc.is_board();
            for (cmd, icon, on, shown) in [
                (
                    Cmd::ToggleProperties,
                    "properties",
                    settings.show_properties,
                    !board,
                ),
                (
                    Cmd::ToggleBottomPanel,
                    "panel-right",
                    settings.show_results && !settings.show_properties,
                    true,
                ),
                (
                    Cmd::ToggleScript,
                    "code",
                    settings.show_script && settings.show_navigator,
                    info.code,
                ),
                (
                    Cmd::ToggleNavigator,
                    "sidebar",
                    settings.show_navigator,
                    true,
                ),
            ] {
                if shown
                    && eng_ui::status_toggle(ui, look, icon, &crate::frame::hint(cmd), on)
                        .on_hover_text(crate::frame::hint(cmd))
                        .clicked()
                {
                    cmds.push(cmd);
                }
            }
            if !board && doc.circuit.schematic.is_none() {
                return;
            }
            divider(ui, look);
            let whole = if board { 10.0 } else { View::default().zoom };
            let percent = (doc.view.zoom / whole * 100.0).round().clamp(0.0, 99_999.0);
            crate::frame::zoom(ui, look, percent as u32, cmds);
            divider(ui, look);
            if eng_ui::status_toggle(ui, look, "grid", tr("Show the grid"), settings.show_grid)
                .on_hover_text(tr("Show the grid"))
                .clicked()
            {
                cmds.push(Cmd::ToggleGrid);
            }
            if let Some((x, y)) = info.hover {
                // A grid unit is 1.27 mm (0.05 inch); a board's coordinates are millimetres.
                let k = if board { 1.0 } else { 1.27 };
                divider(ui, look);
                ui.spacing_mut().item_spacing.x = 6.0;
                for (name, at) in [("Y", y * k), ("X", x * k)] {
                    let text = shown(&format!("{at:.1}"));
                    ui.add_sized(
                        vec2(44.0, 18.0),
                        egui::Label::new(
                            RichText::new(text)
                                .font(eng_ui::value_font())
                                .color(color(p.text_primary)),
                        )
                        .selectable(false),
                    );
                    ui.label(RichText::new(name).color(color(p.text_tertiary)));
                }
            }
        },
    );
}

fn divider(ui: &mut Ui, look: &Look) {
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(vec2(1.0, 18.0), Sense::hover());
    ui.painter()
        .rect_filled(r, 0.0, color(look.palette.border_subtle));
    ui.add_space(6.0);
}
