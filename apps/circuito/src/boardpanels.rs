// SPDX-License-Identifier: MIT OR Apache-2.0
//! The panels around a board: its layers, nets and footprints on the left, what is picked and the
//! board's numbers on the right, and the design rules findings underneath.

use circuito_app::boardedit::BoardAction;
use circuito_app::commands::Cmd;
use circuito_app::geometry::View;
use circuito_app::i18n::{tr, trf};
use circuito_app::pcbview::{self, BoardTool, Panel};
use circuito_app::region::{pair, shown};
use circuito_app::workspace::{Open, Workspace};
use circuito_pcb::board::{Board, NetId, TrackGeom};
use circuito_pcb::drc::Severity;
use circuito_pcb::layer::Layer;
use egui::{vec2, Align2, Color32, CornerRadius, RichText, Sense, Ui};
use nodalia_theme::engineering::{self as eng_ui, layout, Look, TreeHit, TreeRow};
use nodalia_theme::for_egui::color;

use crate::inspector::{text, Asked};
use crate::widgets::{field, icon, icon_button};

fn caption(look: &Look, text: impl Into<String>) -> RichText {
    RichText::new(text.into())
        .font(eng_ui::caption())
        .color(color(look.palette.text_secondary))
}

fn read_only(ui: &mut Ui, look: &Look, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(eng_ui::value_font())
                .color(color(look.palette.text_primary)),
        )
        .truncate(),
    )
    .on_hover_text(text);
}

fn centred(ui: &mut Ui, look: &Look, text: &str) {
    let room = ui.available_size_before_wrap();
    let (rect, _) = ui.allocate_exact_size(vec2(room.x, room.y.min(56.0)), Sense::hover());
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        eng_ui::body(),
        color(look.palette.text_secondary),
    );
}

/// The colour a layer's swatch shows: the same the canvas paints with.
pub fn layer_ink(look: &Look, layer: Layer) -> Color32 {
    let p = &look.palette;
    color(match layer {
        Layer::FCu => p.status_danger_fg,
        Layer::BCu => p.status_info_fg,
        Layer::InnerCu(n) => match n % 4 {
            1 => p.status_success_fg,
            2 => p.status_warning_fg,
            3 => p.text_link,
            _ => p.accent_default,
        },
        Layer::FSilk => p.text_primary,
        Layer::BSilk => p.text_secondary,
        Layer::FFab | Layer::BFab => p.text_tertiary,
        Layer::FCourtyard | Layer::BCourtyard => p.accent_text,
        Layer::EdgeCuts => p.status_warning_fg,
        _ => p.text_tertiary,
    })
}

// --- Left ---------------------------------------------------------------------------------------

/// The left panel of a board: layers, nets or footprints.
pub fn side(ui: &mut Ui, look: &Look, doc: &mut Open) -> Option<String> {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (panel, name) in [
            (Panel::Layers, tr("Layers")),
            (Panel::Nets, tr("Nets")),
            (Panel::Parts, tr("Footprints")),
        ] {
            if eng_ui::ribbon_tab(ui, look, name, doc.pcb.panel == panel).clicked() {
                doc.pcb.panel = panel;
            }
        }
    });
    ui.add_space(4.0);
    let board = doc.circuit.board.clone()?;
    match doc.pcb.panel {
        Panel::Layers => layers(ui, look, doc, &board),
        Panel::Nets => return nets(ui, look, doc, &board),
        Panel::Parts => parts(ui, look, doc, &board),
    }
    None
}

fn layers(ui: &mut Ui, look: &Look, doc: &mut Open, board: &Board) {
    let p = &look.palette;
    eng_ui::panel_header(ui, look, tr("Layers"), |ui| {
        if icon_button(ui, look, "view", tr("Show every layer"), 26.0, false).clicked() {
            doc.pcb.show_all();
        }
    });
    egui::ScrollArea::vertical()
        .id_salt("board-layers")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            editing_controls(ui, look, doc, board);
            ui.add_space(6.0);
            for layer in pcbview::drawn_layers(board) {
                let hidden = doc.pcb.hidden.contains(&layer);
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), layout::TREE_ROW), Sense::click());
                if response.hovered() {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(7), color(p.control_bg_hover));
                }
                let swatch = egui::Rect::from_center_size(
                    rect.left_center() + vec2(16.0, 0.0),
                    vec2(12.0, 12.0),
                );
                let ink = layer_ink(look, layer);
                ui.painter().rect_filled(
                    swatch,
                    CornerRadius::same(3),
                    if hidden { ink.gamma_multiply(0.25) } else { ink },
                );
                ui.painter().text(
                    rect.left_center() + vec2(32.0, 0.0),
                    Align2::LEFT_CENTER,
                    pcbview::layer_name(layer),
                    eng_ui::body(),
                    if hidden {
                        color(p.text_tertiary)
                    } else {
                        color(p.text_primary)
                    },
                );
                let eye = egui::Rect::from_center_size(
                    rect.right_center() - vec2(16.0, 0.0),
                    vec2(16.0, 16.0),
                );
                if let Some(glyph) = nodalia_theme::icons::get(if hidden { "eye-off" } else { "view" }) {
                    // A hidden layer's eye is faint all over.
                    let (ink, accent) = if hidden {
                        (color(p.text_tertiary), color(p.text_tertiary))
                    } else {
                        (color(p.text_secondary), color(p.accent_default))
                    };
                    nodalia_theme::icons::suite::paint_color_tool(
                        ui.painter(),
                        eye,
                        glyph,
                        ink,
                        accent,
                    );
                }
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, pcbview::layer_name(layer))
                });
                if response.clicked() {
                    doc.pcb.toggle_layer(layer);
                }
                if response.secondary_clicked() && layer.is_copper() {
                    doc.pcb.solo_copper(layer, board);
                }
            }
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(caption(
                    look,
                    tr("Click a layer to show or hide it. Right-click a copper layer to see only that one."),
                ))
                .wrap(),
            );
        });
}

/// The copper layer new tracks go on and the grid the pointer snaps to.
fn editing_controls(ui: &mut Ui, look: &Look, doc: &mut Open, board: &Board) {
    ui.label(caption(look, tr("Route on")));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for layer in pcbview::drawn_layers(board)
            .into_iter()
            .filter(|l| l.is_copper())
        {
            let on = doc.pcb.layer == layer;
            // A track going stays on its layer until a via takes it to the other.
            let name = pcbview::layer_name(layer);
            if eng_ui::ribbon_tab(ui, look, &name, on).clicked() {
                doc.set_route_layer(layer);
            }
        }
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(caption(look, tr("Grid")));
        let grids = circuito_pcb::edit::GRIDS;
        let at = grids.iter().position(|g| *g == doc.pcb.grid);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let next = at.map_or(0, |i| (i + 1).min(grids.len() - 1));
            let prev = at.map_or(0, |i| i.saturating_sub(1));
            if icon_button(ui, look, "plus", tr("A coarser grid"), 24.0, false).clicked() {
                doc.pcb.grid = grids.get(next).copied().unwrap_or(doc.pcb.grid);
            }
            ui.label(
                RichText::new(format!("{} mm", mm_grid(doc.pcb.grid)))
                    .font(eng_ui::value_font())
                    .color(color(look.palette.text_primary)),
            );
            if icon_button(ui, look, "minus", tr("A finer grid"), 24.0, false).clicked() {
                doc.pcb.grid = grids.get(prev).copied().unwrap_or(doc.pcb.grid);
            }
        });
    });
    ui.add_space(4.0);
    ui.label(caption(look, tr("Appearance")));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (shown, name) in [
            (circuito_app::boardlook::Look::Realistic, tr("Realistic")),
            (circuito_app::boardlook::Look::Layers, tr("Layers")),
        ] {
            if eng_ui::ribbon_tab(ui, look, name, doc.pcb.look == shown).clicked() {
                doc.pcb.look = shown;
            }
        }
    });
    if doc.pcb.look == circuito_app::boardlook::Look::Realistic {
        ui.add_space(4.0);
        ui.label(caption(look, tr("Board colour")));
        mask_swatches(ui, look, doc);
    }
}

/// A grid step as millimetres without trailing zeros (`0.1`, `1.27`).
fn mm_grid(nm: i64) -> String {
    let text = format!("{:.2}", nm as f64 / 1e6);
    shown(text.trim_end_matches('0').trim_end_matches('.'))
}

/// The filter box of the nets and footprints lists.
fn filter_box(ui: &mut Ui, look: &Look, text: &mut String, hint: &str) {
    field(look).show(ui, |ui| {
        ui.add(
            egui::TextEdit::singleline(text)
                .hint_text(hint)
                .frame(egui::Frame::NONE)
                .align(Align2::LEFT_CENTER)
                .desired_width(f32::INFINITY),
        );
    });
    ui.add_space(4.0);
}

fn matches(text: &str, filter: &str) -> bool {
    filter.is_empty() || text.to_lowercase().contains(&filter.to_lowercase())
}

fn nets(ui: &mut Ui, look: &Look, doc: &mut Open, board: &Board) -> Option<String> {
    let mut said = None;
    eng_ui::panel_header(ui, look, tr("Nets"), |ui| {
        ui.label(caption(look, board.nets.len().to_string()));
    });
    filter_box(ui, look, &mut doc.pcb.filter, tr("Filter nets"));
    let new_id = egui::Id::NULL.with("board-new-net");
    if let Some(name) = text(ui, look, new_id, "", tr("New net")) {
        if !name.trim().is_empty() {
            said = doc.apply_board(BoardAction::NewNet(name)).err();
        }
    }
    ui.add_space(4.0);
    let shown: Vec<NetId> = board
        .nets
        .iter()
        .filter(|n| matches(&n.name, &doc.pcb.filter))
        .map(|n| n.id)
        .collect();
    if shown.is_empty() {
        centred(ui, look, tr("No net matches."));
        return said;
    }
    let mut picked: Option<NetId> = None;
    egui::ScrollArea::vertical()
        .id_salt("board-nets")
        .auto_shrink([false, true])
        .show_rows(ui, layout::TREE_ROW, shown.len(), |ui, range| {
            for i in range {
                let Some(id) = shown.get(i).copied() else {
                    continue;
                };
                let name = board.net_name(Some(id));
                let (_, hit) = eng_ui::tree_row(
                    ui,
                    look,
                    &TreeRow {
                        depth: 0,
                        expanded: None,
                        icon: "network",
                        label: &name,
                        selected: doc.pcb.net == Some(id),
                        muted: false,
                    },
                );
                if hit != TreeHit::None {
                    picked = Some(id);
                }
            }
        });
    if let Some(id) = picked {
        doc.pcb.toggle_net(id);
    }
    said
}

/// The readable, translated name of a library package.
fn package_label(name: &str) -> &'static str {
    match name {
        "R_0402" => tr("Resistor 0402"),
        "R_0603" => tr("Resistor 0603"),
        "R_0805" => tr("Resistor 0805"),
        "R_1206" => tr("Resistor 1206"),
        "C_0402" => tr("Capacitor 0402"),
        "C_0603" => tr("Capacitor 0603"),
        "C_0805" => tr("Capacitor 0805"),
        "SOT-23" => tr("Transistor SOT-23"),
        "SOIC-8" => tr("IC SOIC-8 (1.27 mm)"),
        "DIP-8" => tr("IC DIP-8 (7.62 mm)"),
        "PinHeader_1x02" => tr("Pin header 1x2 (2.54 mm)"),
        "PinHeader_1x04" => tr("Pin header 1x4 (2.54 mm)"),
        "SolderJumper_2_Bridged" => tr("Solder jumper, bridged"),
        "NetTie_2" => tr("Net tie, two pads"),
        _ => tr("Footprint"),
    }
}

fn library_chooser(ui: &mut Ui, look: &Look, doc: &mut Open) {
    ui.label(caption(look, tr("Add a footprint")));
    let mut chosen: Option<&'static str> = None;
    egui::ComboBox::from_id_salt("board-package")
        .selected_text(package_label(&doc.pcb.package))
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for info in circuito_pcb::library::PACKAGES {
                if ui
                    .selectable_label(doc.pcb.package == info.name, package_label(info.name))
                    .clicked()
                {
                    chosen = Some(info.name);
                }
            }
        });
    if let Some(name) = chosen {
        doc.pcb.package = name.to_owned();
        doc.set_board_tool(BoardTool::Place);
    }
    ui.add_space(6.0);
}

fn parts(ui: &mut Ui, look: &Look, doc: &mut Open, board: &Board) {
    eng_ui::panel_header(ui, look, tr("Footprints"), |ui| {
        ui.label(caption(look, board.footprints.len().to_string()));
    });
    library_chooser(ui, look, doc);
    filter_box(ui, look, &mut doc.pcb.filter, tr("Filter footprints"));
    let shown: Vec<usize> = board
        .footprints
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            matches(&f.reference, &doc.pcb.filter)
                || matches(&f.value, &doc.pcb.filter)
                || matches(&f.package, &doc.pcb.filter)
        })
        .map(|(i, _)| i)
        .collect();
    if shown.is_empty() {
        centred(ui, look, tr("No footprint matches."));
        return;
    }
    let mut picked: Option<usize> = None;
    egui::ScrollArea::vertical()
        .id_salt("board-parts")
        .auto_shrink([false, true])
        .show_rows(ui, layout::TREE_ROW, shown.len(), |ui, range| {
            for k in range {
                let Some(i) = shown.get(k).copied() else {
                    continue;
                };
                let Some(f) = board.footprints.get(i) else {
                    continue;
                };
                let label = format!("{}  {}", f.reference, f.value);
                let (_, hit) = eng_ui::tree_row(
                    ui,
                    look,
                    &TreeRow {
                        depth: 0,
                        expanded: None,
                        icon: "symbol",
                        label: &label,
                        selected: doc.pcb.footprint == Some(i),
                        muted: false,
                    },
                );
                if hit != TreeHit::None {
                    picked = Some(i);
                }
            }
        });
    if let Some(i) = picked {
        doc.pcb.footprint = Some(i);
        let centre = doc
            .circuit
            .scene
            .as_ref()
            .and_then(|s| s.place_of(i))
            .map(|p| ((p.min.0 + p.max.0) / 2.0, (p.min.1 + p.max.1) / 2.0));
        if let Some(centre) = centre {
            doc.view = View {
                centre,
                zoom: doc.view.zoom.max(20.0),
            };
        }
    }
}

// --- Right --------------------------------------------------------------------------------------

fn mm_text(nm: i64) -> String {
    shown(&format!("{:.3}", nm as f64 / 1e6))
}

fn length_mm(board: &Board, net: NetId) -> f64 {
    board
        .tracks
        .iter()
        .filter(|t| t.net == Some(net))
        .map(|t| match &t.geom {
            TrackGeom::Segment { start, end } => (start.dist2(*end) as f64).sqrt(),
            TrackGeom::Arc(a) => (a.radius() * a.sweep().abs()).abs(),
        })
        .sum::<f64>()
        / 1e6
}

/// The properties panel of a board.
pub fn inspector(ui: &mut Ui, look: &Look, doc: &Open, asked: &mut Asked) {
    let (Some(board), Some(scene)) = (&doc.circuit.board, &doc.circuit.scene) else {
        return;
    };
    egui::ScrollArea::vertical()
        .id_salt("board-properties")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if let Some(f) = doc.pcb.footprint.and_then(|i| board.footprints.get(i)) {
                eng_ui::panel_header(ui, look, tr("Footprint"), |_| {});
                eng_ui::properties(ui, "footprint-props", |ui| {
                    eng_ui::property(ui, look, tr("Reference"), |ui| {
                        let id = egui::Id::NULL.with(("board-ref", f.id.0));
                        if let Some(new) = text(ui, look, id, &f.reference, "") {
                            asked.board.push(BoardAction::Fields {
                                footprint: f.id,
                                reference: new,
                                value: f.value.clone(),
                            });
                        }
                    });
                    eng_ui::property(ui, look, tr("Value"), |ui| {
                        let id = egui::Id::NULL.with(("board-value", f.id.0));
                        if let Some(new) = text(ui, look, id, &f.value, "") {
                            asked.board.push(BoardAction::Fields {
                                footprint: f.id,
                                reference: f.reference.clone(),
                                value: new,
                            });
                        }
                    });
                    eng_ui::property(ui, look, tr("Package"), |ui| read_only(ui, look, &f.package));
                    eng_ui::property(ui, look, tr("Position"), |ui| {
                        read_only(
                            ui,
                            look,
                            &format!("{} mm", pair(&mm_text(f.position.x), &mm_text(f.position.y))),
                        );
                    });
                    eng_ui::property(ui, look, tr("Rotation"), |ui| {
                        read_only(ui, look, &format!("{}°", f.rotation as f64 / 1000.0));
                    });
                    eng_ui::property(ui, look, tr("Side"), |ui| {
                        read_only(
                            ui,
                            look,
                            match f.side {
                                circuito_pcb::layer::Side::Front => tr("Top"),
                                circuito_pcb::layer::Side::Back => tr("Bottom"),
                            },
                        );
                    });
                    eng_ui::property(ui, look, tr("Pads"), |ui| {
                        read_only(ui, look, &f.pads.len().to_string());
                    });
                    if f.dnp {
                        eng_ui::property(ui, look, tr("Fitted"), |ui| {
                            read_only(ui, look, tr("No"));
                        });
                    }
                });
                ui.add_space(6.0);
                ui.label(caption(look, tr("Pad nets")));
                eng_ui::properties(ui, "footprint-pads", |ui| {
                    for pad in f.pads.iter().take(64) {
                        let label = trf("Pad {}", &[&pad.number]);
                        eng_ui::property(ui, look, &label, |ui| {
                            let shown = pad
                                .net
                                .map_or_else(|| tr("(no net)").to_owned(), |n| board.net_name(Some(n)));
                            egui::ComboBox::from_id_salt(("board-pad-net", f.id.0, pad.id.0))
                                .selected_text(shown)
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(pad.net.is_none(), tr("(no net)"))
                                        .clicked()
                                    {
                                        asked.board.push(BoardAction::PadNet {
                                            footprint: f.id,
                                            pad: pad.id,
                                            net: None,
                                        });
                                    }
                                    for n in board.nets.iter().take(500) {
                                        if ui
                                            .selectable_label(pad.net == Some(n.id), n.name.as_str())
                                            .clicked()
                                        {
                                            asked.board.push(BoardAction::PadNet {
                                                footprint: f.id,
                                                pad: pad.id,
                                                net: Some(n.id),
                                            });
                                        }
                                    }
                                });
                        });
                    }
                });
                ui.add_space(10.0);
            }
            match doc.pcb.picked {
                Some(circuito_pcb::edit::Target::Track(id)) => {
                    if let Some(t) = board.tracks.iter().find(|t| t.id == id) {
                        eng_ui::panel_header(ui, look, tr("Track"), |_| {});
                        eng_ui::properties(ui, "track-props", |ui| {
                            eng_ui::property(ui, look, tr("Net"), |ui| {
                                read_only(ui, look, &board.net_name(t.net));
                            });
                            eng_ui::property(ui, look, tr("Layer"), |ui| {
                                read_only(ui, look, &pcbview::layer_name(t.layer));
                            });
                            eng_ui::property(ui, look, tr("Width"), |ui| {
                                read_only(ui, look, &format!("{} mm", mm_text(t.width)));
                            });
                            if let TrackGeom::Segment { start, end } = &t.geom {
                                eng_ui::property(ui, look, tr("Length"), |ui| {
                                    let len = (start.dist2(*end) as f64).sqrt() / 1e6;
                                    read_only(ui, look, &format!("{len:.3} mm"));
                                });
                            }
                        });
                        ui.add_space(10.0);
                    }
                }
                Some(circuito_pcb::edit::Target::Via(id)) => {
                    if let Some(v) = board.vias.iter().find(|v| v.id == id) {
                        eng_ui::panel_header(ui, look, tr("Via"), |_| {});
                        eng_ui::properties(ui, "via-props", |ui| {
                            eng_ui::property(ui, look, tr("Net"), |ui| {
                                read_only(ui, look, &board.net_name(v.net));
                            });
                            eng_ui::property(ui, look, tr("Position"), |ui| {
                                read_only(
                                    ui,
                                    look,
                                    &format!(
                                        "{} mm",
                                        pair(&mm_text(v.position.x), &mm_text(v.position.y))
                                    ),
                                );
                            });
                            eng_ui::property(ui, look, tr("Pad"), |ui| {
                                read_only(ui, look, &format!("{} mm", mm_text(v.diameter)));
                            });
                            eng_ui::property(ui, look, tr("Drill"), |ui| {
                                read_only(ui, look, &format!("{} mm", mm_text(v.drill)));
                            });
                        });
                        ui.add_space(10.0);
                    }
                }
                _ => {}
            }
            if let Some(net) = doc.pcb.net {
                eng_ui::panel_header(ui, look, tr("Net"), |_| {});
                let pads: usize = board
                    .footprints
                    .iter()
                    .flat_map(|f| f.pads.iter())
                    .filter(|p| p.net == Some(net))
                    .count();
                let tracks = board.tracks.iter().filter(|t| t.net == Some(net)).count();
                let vias = board.vias.iter().filter(|v| v.net == Some(net)).count();
                eng_ui::properties(ui, "net-props", |ui| {
                    eng_ui::property(ui, look, tr("Name"), |ui| {
                        read_only(ui, look, &board.net_name(Some(net)));
                    });
                    eng_ui::property(ui, look, tr("Class"), |ui| {
                        read_only(
                            ui,
                            look,
                            board.net(net).map_or("", |n| n.class.as_str()),
                        );
                    });
                    eng_ui::property(ui, look, tr("Pads"), |ui| read_only(ui, look, &pads.to_string()));
                    eng_ui::property(ui, look, tr("Tracks"), |ui| {
                        read_only(ui, look, &tracks.to_string());
                    });
                    eng_ui::property(ui, look, tr("Vias"), |ui| read_only(ui, look, &vias.to_string()));
                    eng_ui::property(ui, look, tr("Track length"), |ui| {
                        read_only(ui, look, &shown(&format!("{:.2} mm", length_mm(board, net))));
                    });
                });
                ui.add_space(10.0);
            }
            if let Some(v) = doc
                .pcb
                .finding
                .and_then(|i| doc.circuit.drc.as_ref().and_then(|d| d.violations.get(i)))
            {
                eng_ui::panel_header(ui, look, tr("Finding"), |_| {});
                eng_ui::properties(ui, "finding-props", |ui| {
                    eng_ui::property(ui, look, tr("Rule"), |ui| {
                        read_only(ui, look, pcbview::rule_title(v.code));
                    });
                    eng_ui::property(ui, look, tr("Severity"), |ui| {
                        read_only(ui, look, pcbview::severity_word(v.severity));
                    });
                    if let Some(l) = v.layer {
                        eng_ui::property(ui, look, tr("Layer"), |ui| {
                            read_only(ui, look, &pcbview::layer_name(l));
                        });
                    }
                    if let (Some(m), Some(r)) = (v.measured, v.required) {
                        eng_ui::property(ui, look, tr("Measured"), |ui| {
                            read_only(ui, look, &format!("{} mm", mm_text(m)));
                        });
                        eng_ui::property(ui, look, tr("Required"), |ui| {
                            read_only(ui, look, &format!("{} mm", mm_text(r)));
                        });
                    }
                });
                ui.add_space(4.0);
                ui.add(egui::Label::new(caption(look, v.message.clone())).wrap());
                ui.add_space(10.0);
                let fixes = circuito_pcb::drc::fix::suggest(board, v);
                if !fixes.is_empty() {
                    eng_ui::panel_header(ui, look, tr("Suggested fixes"), |_| {});
                    for f in fixes {
                        let label = pcbview::fix_label(&f);
                        if ui.button(&label).clicked() {
                            asked.board.push(BoardAction::Fix(f.clone()));
                        }
                        if f.weakens_rules() {
                            ui.add(
                                egui::Label::new(caption(
                                    look,
                                    tr("This loosens the check on this board; the rules are in Edit, Design rules."),
                                ))
                                .wrap(),
                            );
                        }
                    }
                    ui.add_space(10.0);
                }
            }
            eng_ui::panel_header(ui, look, tr("Board"), |_| {});
            let pads: usize = board.footprints.iter().map(|f| f.pads.len()).sum();
            eng_ui::properties(ui, "board-props", |ui| {
                eng_ui::property(ui, look, tr("Name"), |ui| read_only(ui, look, &board.name));
                if let Some(b) = scene.bounds {
                    eng_ui::property(ui, look, tr("Size"), |ui| {
                        // The scene's box includes half the pen of the edge on each side.
                        read_only(
                            ui,
                            look,
                            &format!(
                                "{} × {} mm",
                                shown(&format!("{:.2}", b.width() - 0.15)),
                                shown(&format!("{:.2}", b.height() - 0.15))
                            ),
                        );
                    });
                }
                eng_ui::property(ui, look, tr("Copper layers"), |ui| {
                    read_only(ui, look, &board.copper_layers.to_string());
                });
                eng_ui::property(ui, look, tr("Footprints"), |ui| {
                    read_only(ui, look, &board.footprints.len().to_string());
                });
                eng_ui::property(ui, look, tr("Pads"), |ui| read_only(ui, look, &pads.to_string()));
                eng_ui::property(ui, look, tr("Tracks"), |ui| {
                    read_only(ui, look, &board.tracks.len().to_string());
                });
                eng_ui::property(ui, look, tr("Vias"), |ui| {
                    read_only(ui, look, &board.vias.len().to_string());
                });
                eng_ui::property(ui, look, tr("Pours"), |ui| {
                    ui.horizontal(|ui| {
                        read_only(ui, look, &board.zones.len().to_string());
                        if !board.zones.is_empty()
                            && icon_button(ui, look, "fill", tr("Fill the pours"), 24.0, false)
                                .clicked()
                        {
                            asked.board.push(BoardAction::FillZones);
                        }
                    });
                });
                eng_ui::property(ui, look, tr("Nets"), |ui| {
                    read_only(ui, look, &board.nets.len().to_string());
                });
                if let Some(path) = &doc.circuit.path {
                    eng_ui::property(ui, look, tr("File"), |ui| {
                        ui.add(egui::Label::new(caption(look, path.display().to_string())).truncate())
                            .on_hover_text(path.display().to_string());
                    });
                }
            });
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(caption(
                    look,
                    if doc.pcb.tool == BoardTool::Route {
                        tr("Click a pad, a via or a track to start; click again to lay each leg and on copper of the same net to finish. / turns the elbow, Shift+V changes layer, Esc lets go.")
                    } else if doc.pcb.tool == BoardTool::Place {
                        tr("Click to put the footprint down; it snaps to the grid and the next click puts another. Pick the package in the Footprints list, connect its pads in the panel on the right, Esc stops.")
                    } else {
                        tr("Click copper to light up its net, or a footprint to pick it. Drag a footprint to move it, R turns it, Delete removes it. Drag the empty board to pan, scroll to zoom.")
                    },
                ))
                .wrap(),
            );
            let notices = doc.notices();
            if !notices.is_empty() {
                ui.add_space(10.0);
                eng_ui::panel_header(ui, look, tr("Notices"), |_| {});
                for w in notices.iter().take(20) {
                    ui.add(egui::Label::new(caption(look, *w)).wrap());
                }
                if notices.len() > 20 {
                    ui.label(caption(
                        look,
                        trf(
                            "and {} more",
                            &[&(notices.len() - 20).to_string()],
                        ),
                    ));
                }
            }
        });
}

// --- Findings -----------------------------------------------------------------------------------

fn severity_style(look: &Look, s: Severity) -> (&'static str, Color32) {
    let p = &look.palette;
    match s {
        Severity::Error => ("error", color(p.status_danger_fg)),
        Severity::Warning => ("warning", color(p.status_warning_fg)),
    }
}

/// The design rules findings of the board shown.
pub fn rules(ui: &mut Ui, look: &Look, ws: &mut Workspace, cmds: &mut Vec<Cmd>) {
    let Some(doc) = ws.active() else {
        return;
    };
    let Some(report) = doc.circuit.drc.clone() else {
        centred(
            ui,
            look,
            tr("The design rules check could not run on this board."),
        );
        return;
    };
    let p = &look.palette;
    let (errors, warnings) = pcbview::counts(&report);
    let mut picked: Option<usize> = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        for (n, name, text, s) in [
            (errors, "error", tr("errors"), Severity::Error),
            (warnings, "warning", tr("warnings"), Severity::Warning),
        ] {
            let (_, ink) = severity_style(look, s);
            icon(
                ui,
                name,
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
        if !doc.airwires.is_empty() {
            ui.label(
                RichText::new(trf("{} to route", &[&doc.airwires.len().to_string()]))
                    .font(eng_ui::body())
                    .color(color(p.text_secondary)),
            );
        }
        if doc.drc_rev != doc.rev {
            ui.label(caption(look, tr("Checking…")));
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
        centred(ui, look, tr("No findings. The design rules check passed."));
        return;
    }
    if report.truncated {
        ui.label(caption(
            look,
            tr("There are more findings than are listed here."),
        ));
    }
    egui::ScrollArea::vertical()
        .id_salt("board-rules-scroll")
        .auto_shrink([false, true])
        .show_rows(ui, 44.0, report.violations.len(), |ui, range| {
            for i in range {
                let Some(v) = report.violations.get(i) else {
                    continue;
                };
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                let selected = doc.pcb.finding == Some(i);
                if selected {
                    ui.painter().rect_filled(rect, 7.0, color(p.accent_subtle));
                } else if response.hovered() {
                    ui.painter()
                        .rect_filled(rect, 7.0, color(p.control_bg_hover));
                }
                let (name, ink) = severity_style(look, v.severity);
                let icon_rect = egui::Rect::from_center_size(
                    rect.left_center() + vec2(18.0, 0.0),
                    vec2(18.0, 18.0),
                );
                if let Some(glyph) = nodalia_theme::icons::get(name) {
                    nodalia_theme::icons::suite::paint_tool(
                        ui.painter(),
                        icon_rect,
                        glyph,
                        ink,
                        ink,
                    );
                }
                let clip = ui.painter().with_clip_rect(rect);
                let place = match v.layer {
                    Some(l) => format!(
                        "{}  ·  {}  ·  {}",
                        pcbview::rule_title(v.code),
                        pcbview::severity_word(v.severity),
                        pcbview::layer_name(l)
                    ),
                    None => format!(
                        "{}  ·  {}",
                        pcbview::rule_title(v.code),
                        pcbview::severity_word(v.severity)
                    ),
                };
                clip.text(
                    rect.left_top() + vec2(36.0, 7.0),
                    Align2::LEFT_TOP,
                    place,
                    eng_ui::body(),
                    if selected {
                        color(p.accent_text)
                    } else {
                        color(p.text_primary)
                    },
                );
                let mut job = egui::text::LayoutJob::simple_singleline(
                    v.message.clone(),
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
                    v.code.as_str(),
                    eng_ui::value_font(),
                    color(p.text_tertiary),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, pcbview::rule_title(v.code))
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

/// The colours a board's solder mask comes in, as round swatches; the chosen one has a ring.
fn mask_swatches(ui: &mut Ui, look: &Look, doc: &mut Open) {
    let p = &look.palette;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for mask in circuito_app::boardlook::Mask::ALL {
            let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
            let chosen = doc.pcb.mask == mask;
            let [r, g, b] = mask.mask();
            let fill = Color32::from_rgb(r, g, b);
            let centre = rect.center();
            let painter = ui.painter();
            if chosen {
                painter.circle_stroke(
                    centre,
                    12.5,
                    egui::Stroke::new(2.0, color(p.accent_default)),
                );
            } else if response.hovered() {
                painter.circle_stroke(centre, 12.0, egui::Stroke::new(1.5, color(p.text_tertiary)));
            }
            painter.circle_filled(centre, 9.5, fill);
            // A hairline so a white or black mask does not melt into the panel.
            painter.circle_stroke(
                centre,
                9.5,
                egui::Stroke::new(1.0, Color32::from_black_alpha(60)),
            );
            let name = tr(mask.name());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            if response.on_hover_text(name).clicked() {
                doc.pcb.mask = mask;
            }
        }
    });
}
