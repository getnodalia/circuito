// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a part is changed by most, right above it on the drawing: its value, how it is turned, and
//! the way to everything else it has.

use circuito_app::commands::Cmd;
use circuito_app::editing::{Action, Gesture};
use circuito_app::format::unit_of;
use circuito_app::geometry::{self, Insets};
use circuito_app::i18n::tr;
use circuito_app::region::typed_value;
use circuito_app::workspace::Open;
use circuito_core::edit::Item;
use egui::{pos2, vec2, Align2, FontFamily, FontId, Id, Key, Rect, RichText, Sense, Stroke, Ui};
use nodalia_theme::engineering::{self as eng, layout, Look};
use nodalia_theme::for_egui::color;

use crate::widgets::icon_button;

/// What was asked for.
#[derive(Default)]
pub struct Asked {
    pub actions: Vec<Action>,
    pub cmds: Vec<Cmd>,
}

const HEIGHT: f32 = 42.0;
const VALUE_W: f32 = 104.0;
/// How far the editor is from the part.
const AWAY: f32 = 12.0;

/// Draws the editor of the selected part when there is just one. `sheet` is where the drawing is
/// and `clear` what the panels cover of it.
pub fn show(ui: &Ui, look: &Look, doc: &Open, sheet: Rect, clear: Insets) -> Asked {
    let mut asked = Asked::default();
    let k = match doc.items.iter().collect::<Vec<_>>().as_slice() {
        [Item::Part(k)] => *k,
        _ => return asked,
    };
    if doc.gesture != Gesture::Idle || !doc.editable() {
        return asked;
    }
    let lib = doc.library();
    let Some(part) = doc.current_sheet().and_then(|s| s.parts.get(k)) else {
        return asked;
    };
    let Some(bounds) = geometry::part_bounds(&lib, part) else {
        return asked;
    };
    let size = (sheet.width().max(1.0), sheet.height().max(1.0));
    let at = |p| {
        let (x, y) = doc.view.to_screen(p, size);
        pos2(sheet.left() + x, sheet.top() + y)
    };
    let around = Rect::from_two_pos(at(bounds.min), at(bounds.max));
    let free = Rect::from_min_max(
        sheet.min + vec2(clear.left, clear.top),
        sheet.max - vec2(clear.right, clear.bottom),
    );
    // A part that is out of sight has no editor either.
    if !free.intersects(around) {
        return asked;
    }
    let above = around.top() - AWAY - HEIGHT >= free.top();
    let (anchor, pivot) = if above {
        (
            pos2(around.center().x, around.top() - AWAY),
            Align2::CENTER_BOTTOM,
        )
    } else {
        (
            pos2(around.center().x, around.bottom() + AWAY),
            Align2::CENTER_TOP,
        )
    };
    let unit = lib
        .get(&part.lib_id)
        .and_then(|d| unit_of(d.device))
        .unwrap_or("");
    let model = part.model.clone().filter(|_| part.value.is_empty());
    egui::Area::new(Id::unique("circuito-quick"))
        .order(egui::Order::Middle)
        .fixed_pos(anchor)
        .pivot(pivot)
        .constrain_to(free)
        .show(ui.ctx(), |ui| {
            let p = &look.palette;
            egui::Frame::NONE
                .fill(color(p.surface_overlay))
                .corner_radius(layout::ISLAND_RADIUS)
                .shadow(ui.visuals().popup_shadow)
                .inner_margin(egui::Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_height(HEIGHT - 10.0);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new(&part.refdes)
                                    .font(FontId::new(13.0, FontFamily::Name(eng::SEMIBOLD.into())))
                                    .color(color(p.text_primary)),
                            )
                            .selectable(false),
                        );
                        let id = Id::NULL.with(("circuito-quick-value", doc.id, &part.refdes));
                        let shown = model.as_deref().unwrap_or(&part.value);
                        if let Some(v) = value(ui, look, id, shown, unit) {
                            asked.actions.push(if model.is_some() {
                                Action::Model(Some(v))
                            } else {
                                Action::Value(typed_value(&v))
                            });
                        }
                        for (_, text) in part.fields.iter().take(2) {
                            let text: String = text.chars().take(18).collect();
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text)
                                        .font(eng::value_font())
                                        .color(color(p.text_secondary)),
                                )
                                .selectable(false),
                            );
                        }
                        rule(ui, look);
                        ui.add_space(-2.0);
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (cmd, icon) in [
                            (Cmd::RotateRight, "rotate"),
                            (Cmd::MirrorHorizontal, "flip"),
                            (Cmd::Delete, "delete"),
                            (Cmd::ToggleProperties, "more-horizontal"),
                        ] {
                            let name = if cmd == Cmd::ToggleProperties {
                                tr("All its properties").to_owned()
                            } else {
                                crate::frame::hint(cmd)
                            };
                            if icon_button(ui, look, icon, &name, 28.0, false).clicked() {
                                asked.cmds.push(cmd);
                            }
                        }
                    });
                });
        });
    asked
}

fn rule(ui: &mut Ui, look: &Look) {
    let (r, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
    ui.painter()
        .rect_filled(r, 0.0, color(look.palette.border_subtle));
}

/// The value, with its unit at the right of the field. Hands back what was typed when the field is
/// left; Escape gives it up.
fn value(ui: &mut Ui, look: &Look, id: Id, current: &str, unit: &str) -> Option<String> {
    let p = &look.palette;
    let focused = ui.memory(|m| m.has_focus(id));
    let mut text = if focused {
        ui.data(|d| d.get_temp::<String>(id))
            .unwrap_or_else(|| current.to_owned())
    } else {
        current.to_owned()
    };
    let (rect, _) = ui.allocate_exact_size(vec2(VALUE_W, 30.0), Sense::hover());
    ui.painter().rect_filled(rect, 7.0, color(p.control_bg));
    if focused {
        ui.painter().rect_stroke(
            rect,
            7.0,
            Stroke::new(1.5, color(p.accent_default)),
            egui::StrokeKind::Inside,
        );
    }
    let room = if unit.is_empty() { 8.0 } else { 24.0 };
    let inner = Rect::from_min_max(rect.min + vec2(9.0, 0.0), rect.max - vec2(room, 0.0));
    // In a child, so that what follows starts after the whole field and not after its text.
    let mut within = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    let response = within.add_sized(
        inner.size(),
        egui::TextEdit::singleline(&mut text)
            .id(id)
            .frame(egui::Frame::NONE)
            .font(eng::value_font())
            .hint_text(tr("Value"))
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(inner.width()),
    );
    ui.painter().text(
        rect.right_center() - vec2(9.0, 0.0),
        Align2::RIGHT_CENTER,
        unit,
        eng::body(),
        color(p.text_tertiary),
    );
    if response.changed() {
        ui.data_mut(|d| d.insert_temp(id, text.clone()));
    }
    if response.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        let gave_up = ui.input(|i| i.key_pressed(Key::Escape));
        if !gave_up && text != current {
            return Some(text);
        }
    }
    None
}
