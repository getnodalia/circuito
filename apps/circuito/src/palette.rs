// SPDX-License-Identifier: MIT OR Apache-2.0
//! The parts palette: the library's parts as tiles with their symbol, grouped, searchable and
//! draggable onto the drawing.

use circuito_app::editing::Tool;
use circuito_app::i18n::tr;
use circuito_app::parts::{self, Payload};
use circuito_app::workspace::Workspace;
use egui::text::LayoutJob;
use egui::{vec2, Align, Color32, Rect, RichText, Sense, Ui, Vec2};
use nodalia_theme::engineering::{self as eng, Look};
use nodalia_theme::for_egui::color;

use crate::canvas;
use crate::widgets::{field, icon};

const COLUMNS: usize = 3;
const GAP: f32 = 2.0;
const SYMBOL_H: f32 = 34.0;
const TILE_H: f32 = 72.0;

/// Draw the palette. `filter` is what is typed in its search field.
pub fn show(ui: &mut Ui, look: &Look, ws: &mut Workspace, filter: &mut String, zigzag: bool) {
    let p = look.palette;
    let editable = ws.active().is_some_and(|d| d.editable());
    if !editable {
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, Sense::hover());
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            tr("A SPICE deck has no drawing to edit."),
            eng::body(),
            color(p.text_secondary),
        );
        return;
    }
    field(look).show(ui, |ui| {
        ui.spacing_mut().interact_size.y = 16.0;
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.horizontal(|ui| {
            icon(ui, "search", 15.0, color(p.text_tertiary));
            ui.add(
                egui::TextEdit::singleline(filter)
                    .frame(egui::Frame::NONE)
                    .font(eng::body())
                    .hint_text(tr("Name or symbol"))
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width(f32::INFINITY),
            );
        });
    });
    ui.add_space(8.0);
    let needle = filter.trim().to_lowercase();
    egui::ScrollArea::vertical()
        .id_salt("palette-scroll")
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            let mut any = false;
            for group in parts::GROUPS {
                let entries: Vec<_> = group
                    .entries
                    .iter()
                    .filter(|e| e.matches(&needle))
                    .collect();
                if entries.is_empty() {
                    continue;
                }
                any = true;
                heading(ui, look, group.label());
                tiles(ui, &entries, |ui, size, entry| {
                    let active = ws.tool == Tool::Part(entry.id.to_owned());
                    let r = tile(ui, look, size, entry.label(), active, |painter, rect| {
                        canvas::tile(painter, look, rect, entry.id, zigzag);
                    });
                    if r.clicked() {
                        ws.tool = Tool::Part(entry.id.to_owned());
                    }
                    if r.clicked() || r.drag_started() {
                        ws.used(entry.id);
                    }
                    r.dnd_set_drag_payload(Payload::Part(entry.id));
                });
                ui.add_space(6.0);
            }
            let ports: Vec<&str> = parts::POWER_PORTS
                .iter()
                .copied()
                .filter(|n| {
                    needle.is_empty()
                        || n.to_lowercase().contains(&needle)
                        || parts::power_label(n).to_lowercase().contains(&needle)
                })
                .collect();
            if !ports.is_empty() {
                any = true;
                heading(ui, look, tr("Power and ground"));
                tiles(ui, &ports, |ui, size, name| {
                    let active = ws.tool == Tool::Power((*name).to_owned());
                    let label = parts::power_label(name);
                    let r = tile(ui, look, size, &label, active, |painter, rect| {
                        canvas::thumbnail_power(painter, rect, name, color(p.accent_default));
                    });
                    if r.clicked() {
                        ws.tool = Tool::Power((*name).to_owned());
                    }
                    r.dnd_set_drag_payload(Payload::Power((*name).to_owned()));
                });
            }
            if needle.is_empty() && !ws.recent_parts.is_empty() {
                ui.add_space(6.0);
                heading(ui, look, tr("Used lately"));
                let mut again = None;
                for id in &ws.recent_parts {
                    let active = matches!(&ws.tool, Tool::Part(t) if t == id);
                    if recent(ui, look, id, active, zigzag) {
                        again = Some(id.clone());
                    }
                }
                if let Some(id) = again {
                    ws.tool = Tool::Part(id);
                }
            }
            if !any {
                ui.label(
                    RichText::new(tr("No part matches."))
                        .font(eng::body())
                        .color(color(p.text_secondary)),
                );
            }
        });
}

/// The name of a run of parts, with a line to the end of the panel.
fn heading(ui: &mut Ui, look: &Look, text: &str) {
    let p = &look.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let said = ui.painter().text(
        rect.left_center() + vec2(4.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::new(12.5, egui::FontFamily::Name(eng::MEDIUM.into())),
        color(p.text_secondary),
    );
    let line = Rect::from_min_max(
        egui::pos2(said.right() + 10.0, rect.center().y),
        egui::pos2(rect.right() - 4.0, rect.center().y + 1.0),
    );
    ui.painter().rect_filled(line, 0.0, color(p.border_subtle));
}

/// A part that was used lately, in one row. Whether it was asked for again.
fn recent(ui: &mut Ui, look: &Look, id: &str, active: bool, zigzag: bool) -> bool {
    let p = &look.palette;
    let name = parts::name_of(id).unwrap_or(id);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if active || response.hovered() {
        let fill = if active {
            p.accent_subtle
        } else {
            p.control_bg_hover
        };
        ui.painter().rect_filled(rect, 7.0, color(fill));
    }
    let picture = Rect::from_min_size(rect.min + vec2(4.0, 3.0), vec2(26.0, 22.0));
    canvas::tile(&ui.painter_at(picture), look, picture, id, zigzag);
    ui.painter_at(rect).text(
        rect.left_center() + vec2(38.0, 0.0),
        egui::Align2::LEFT_CENTER,
        name,
        eng::body(),
        color(p.text_primary),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    response.clicked()
}

/// Lay `entries` out in rows of [`COLUMNS`] tiles as wide as the panel lets them be.
fn tiles<T>(ui: &mut Ui, entries: &[T], mut add: impl FnMut(&mut Ui, Vec2, &T)) {
    let room = ui.available_width() - GAP * (COLUMNS as f32 - 1.0);
    let size = vec2((room / COLUMNS as f32).floor().max(40.0), TILE_H);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        for row in entries.chunks(COLUMNS) {
            ui.horizontal(|ui| {
                for entry in row {
                    add(ui, size, entry);
                }
            });
        }
    });
}

/// The caption face, a little smaller when a word of `label` is wider than `width`: a long name
/// wraps between its words, never inside one.
fn name_font(ui: &Ui, label: &str, width: f32) -> egui::FontId {
    let mut font = eng::caption();
    let widest = ui.fonts_mut(|f| {
        label
            .split_whitespace()
            .map(|word| {
                f.layout_no_wrap(word.to_owned(), font.clone(), Color32::WHITE)
                    .size()
                    .x
            })
            .fold(0.0, f32::max)
    });
    if widest > width {
        font.size *= (width / widest * 0.99).max(0.8);
    }
    font
}

/// One entry: its symbol over its name, highlighted when it is the tool in hand.
fn tile(
    ui: &mut Ui,
    look: &Look,
    size: Vec2,
    label: &str,
    active: bool,
    symbol: impl FnOnce(&egui::Painter, Rect),
) -> egui::Response {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let fill = if active {
        Some(p.accent_subtle)
    } else if response.hovered() {
        Some(p.control_bg_hover)
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, 8.0, color(fill));
    }
    let ink = color(if active {
        p.accent_text
    } else {
        p.text_primary
    });
    let top = Rect::from_min_size(
        rect.min + vec2(6.0, 5.0),
        vec2(rect.width() - 12.0, SYMBOL_H),
    );
    symbol(&ui.painter_at(top), top);
    // The name takes up to two lines and is centred; what does not fit is in the tooltip.
    let mut job = LayoutJob::simple(
        label.to_owned(),
        name_font(ui, label, rect.width() - 4.0),
        color(if active {
            p.accent_text
        } else {
            p.text_secondary
        }),
        rect.width() - 4.0,
    );
    job.halign = Align::Center;
    job.wrap.max_rows = 2;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter()
        .galley(egui::pos2(rect.center().x, top.bottom() + 3.0), galley, ink);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
        .on_hover_cursor(egui::CursorIcon::Grab)
        .on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Potenciómetro" is wider than a tile at the caption size: it was drawn "Potenciómetr" and,
    /// under it, "o".
    #[test]
    fn a_long_word_is_drawn_smaller_instead_of_broken() {
        let ctx = egui::Context::default();
        eng::install_fonts(&ctx);
        // The fonts are there from the second pass on.
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert_eq!(name_font(ui, "LED", 71.0), eng::caption());
                for word in ["Potenciómetro", "Transformador"] {
                    let font = name_font(ui, word, 68.0);
                    let width = ui.fonts_mut(|f| {
                        f.layout_no_wrap(word.to_owned(), font, Color32::WHITE)
                            .size()
                            .x
                    });
                    assert!(width <= 68.0, "{word}: {width}");
                }
            });
            out.textures_delta.clear();
        }
    }
}
