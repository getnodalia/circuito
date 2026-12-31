// SPDX-License-Identifier: MIT OR Apache-2.0
//! Small pieces drawn with the NDL palette: icons, icon buttons and the text buttons of dialogs.

use egui::{vec2, Color32, CornerRadius, Rect, Response, Sense, Stroke, Ui};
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

/// Whether `name` is one of the tools drawn as the drafting ones are.
pub fn drafted(name: &str) -> bool {
    name.starts_with("circuit-") || name.starts_with("signal-")
}

/// Paints the icon called `name`: a tool of electronics or a signal as the drafting tools are
/// drawn, and anything else as the system's icon with its node in `accent`.
pub fn paint_icon(
    painter: &egui::Painter,
    look: &Look,
    rect: Rect,
    name: &str,
    ink: Color32,
    accent: Color32,
) {
    if drafted(name)
        && nodalia_theme::engineering::paint_drafting(painter, rect.expand(1.0), look, name)
    {
        return;
    }
    if let Some(i) = icons::get(name) {
        icons::suite::paint_color_tool(painter, rect, i, ink, accent);
    } else if let Some(drawing) = icons::suite::get(name) {
        icons::suite::paint_color_drawing(painter, rect, drawing, ink, accent);
    }
}

/// Paint an NDL icon in a square of `size` points: its suite drawing with the node in the accent,
/// like the title bar's.
pub fn icon(ui: &mut Ui, name: &str, size: f32, ink: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let accent = ui.visuals().selection.stroke.color;
    if let Some(i) = icons::get(name) {
        icons::suite::paint_tool(ui.painter(), rect, i, ink, accent);
    } else if let Some(drawing) = icons::suite::get(name) {
        icons::suite::paint_color_drawing(ui.painter(), rect, drawing, ink, accent);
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
    let inset = (rect.width() * 0.24).round();
    // A disabled button is all in its faint ink.
    let accent = if enabled {
        color(p.accent_default)
    } else {
        ink
    };
    paint_icon(ui.painter(), look, rect.shrink(inset), name, ink, accent);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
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
    let at = Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), vec2(14.0, 14.0));
    paint_icon(ui.painter(), look, at, name, ink, ink);
    let at = rect.left_center() + vec2(30.0, -galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response
}

/// The frame of a text field: the engineering suite's.
pub use nodalia_theme::engineering::field;

/// Whether `name` is in one of the sets [`paint_icon`] draws from.
#[cfg(test)]
pub fn has_icon(name: &str) -> bool {
    if drafted(name) {
        return nodalia_theme::icons::drafting::get(name).is_some();
    }
    nodalia_theme::icons::suite::get(name).is_some() || nodalia_theme::icons::get(name).is_some()
}
