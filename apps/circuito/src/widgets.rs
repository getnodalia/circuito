// SPDX-License-Identifier: MIT OR Apache-2.0
//! Small pieces drawn with the NDL palette: icons, icon buttons and the text buttons of dialogs.

use egui::{vec2, Color32, CornerRadius, Response, Sense, Stroke, Ui};
use nodalia_theme::engineering::Look;
use nodalia_theme::for_egui::color;
use nodalia_theme::icons;

/// The creator suite's look for the same palette: About and dialog headings are drawn by it.
pub fn creator(look: &Look) -> nodalia_theme::creator::Look {
    use nodalia_theme::engineering::{BOLD, MEDIUM, SEMIBOLD};
    let _ = BOLD;
    nodalia_theme::creator::Look::new(look.palette)
        .strong_family(egui::FontFamily::Name(SEMIBOLD.into()))
        .medium_family(egui::FontFamily::Name(MEDIUM.into()))
}

/// Paint an NDL icon in a square of `size` points: its suite drawing with the node in the accent,
/// like the title bar's.
pub fn icon(ui: &mut Ui, name: &str, size: f32, ink: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if let Some(i) = icons::get(name) {
        let accent = ui.visuals().selection.stroke.color;
        icons::suite::paint_tool(ui.painter(), rect, i, ink, accent);
    }
    response
}

/// A borderless icon button with an accessible label and a tooltip.
pub fn icon_button(
    ui: &mut Ui,
    look: &Look,
    name: &str,
    label: &str,
    size: f32,
    active: bool,
) -> Response {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let enabled = ui.is_enabled();
    let fill = if active {
        color(p.accent_subtle)
    } else if response.hovered() && enabled {
        color(p.control_bg_hover)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(8),
            Stroke::new(2.0, color(p.border_focus)),
            egui::StrokeKind::Outside,
        );
    }
    let ink = if !enabled {
        color(p.text_disabled)
    } else if active {
        color(p.accent_text)
    } else {
        color(p.text_secondary)
    };
    if let Some(i) = icons::get(name) {
        let inset = (rect.width() * 0.24).round();
        // A disabled button is all in its faint ink.
        let accent = if enabled {
            color(p.accent_default)
        } else {
            ink
        };
        icons::suite::paint_color_tool(ui.painter(), rect.shrink(inset), i, ink, accent);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response.on_hover_text(label)
}

/// The switch of a panel: the icon in full ink while the panel shows and faint while it does not.
/// It has no fill, so a row of panels that are all open does not shout.
pub fn panel_switch(ui: &mut Ui, look: &Look, name: &str, label: &str, on: bool) -> Response {
    let p = &look.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 26.0), Sense::click());
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), color(p.control_bg_hover));
    }
    let ink = color(if on { p.text_primary } else { p.text_disabled });
    if let Some(i) = icons::get(name) {
        let at = egui::Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
        let accent = if on { color(p.accent_default) } else { ink };
        icons::suite::paint_color_tool(ui.painter(), at, i, ink, accent);
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
    response.on_hover_text(label)
}

/// The one button a panel is for: the accent's fill, an icon and its name.
pub fn action_button(ui: &mut Ui, look: &Look, name: &str, label: &str) -> Response {
    let p = &look.palette;
    let enabled = ui.is_enabled();
    let ink = if enabled {
        color(p.text_on_accent)
    } else {
        color(p.text_disabled)
    };
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), nodalia_theme::engineering::label(), ink);
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 42.0, 28.0), Sense::click());
    let fill = if !enabled {
        p.control_bg
    } else if response.is_pointer_button_down_on() {
        p.accent_pressed
    } else if response.hovered() {
        p.accent_hover
    } else {
        p.accent_default
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(7), color(fill));
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(9),
            Stroke::new(2.0, color(p.border_focus)),
            egui::StrokeKind::Outside,
        );
    }
    if let Some(i) = icons::get(name) {
        let at =
            egui::Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), vec2(14.0, 14.0));
        icons::suite::paint_color_tool(ui.painter(), at, i, ink, ink);
    }
    let at = rect.left_center() + vec2(30.0, -galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response
}

/// The frame of a text field: the engineering suite's.
pub use nodalia_theme::engineering::field;
