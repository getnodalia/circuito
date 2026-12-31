// SPDX-License-Identifier: MIT OR Apache-2.0
//! Plots of a result: one chart per quantity, stacked over one shared x axis. The drawing (SI
//! unit ticks, logarithmic axis, zoom and pan, crosshair) is `nodalia_theme::engineering::chart`;
//! this file only turns a result panel into a chart.

use circuito_app::i18n::tr;
use circuito_app::plot::{Panel, Plot};
use circuito_app::settings::Settings;
use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Ui, UiBuilder};
use nodalia_theme::engineering::chart::{self, Chart, ChartView, Series};
use nodalia_theme::engineering::{self as eng_ui, Look};
use nodalia_theme::for_egui::color;

/// The colour of the signal in `slot`: it keeps it whatever else is shown.
pub fn series_color(look: &Look, slot: usize) -> Color32 {
    chart::series_color(look, slot)
}

fn chart_of(plot: &Plot, panel: &Panel, last: bool, settings: &Settings) -> Chart {
    let log = plot.x_log && panel.x.0 > 0.0;
    Chart {
        title: tr(panel.title()).to_string(),
        x_unit: plot.x_unit.to_string(),
        y_unit: panel.y_unit().to_string(),
        x_log: log,
        series: panel
            .series
            .iter()
            .map(|s| Series::new(s.name.clone(), s.slot, s.points.clone()))
            .collect(),
        x_range: Some(if plot.x_log && !log {
            (1.0, 10.0)
        } else {
            panel.x
        }),
        y_range: Some(panel.y),
        hide_x_labels: !last,
        trace: chart::TRACE * settings.trace_weight.factor(),
        hide_grid: !settings.plot_grid,
        ..Chart::default()
    }
}

/// Draw `plot` in the room `ui` has. Each panel's zoom is kept between frames.
/// `place` tells apart two plots that are open at once.
pub fn show(ui: &mut Ui, look: &Look, plot: &Plot, settings: &Settings, place: &str) {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    if plot.panels.is_empty() {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            tr("Nothing to plot: every signal is hidden."),
            eng_ui::body(),
            color(look.palette.text_secondary),
        );
        return;
    }
    let key = Id::unique(("circuito-plot-views", place));
    let mut views: Vec<ChartView> = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    views.resize(plot.panels.len(), ChartView::default());
    let n = plot.panels.len() as f32;
    let each = (rect.height() / n).floor();
    for (i, (panel, view)) in plot.panels.iter().zip(views.iter_mut()).enumerate() {
        let r = Rect::from_min_size(
            pos2(rect.left(), rect.top() + each * i as f32),
            vec2(rect.width(), each),
        );
        let last = i + 1 == plot.panels.len();
        let chart = chart_of(plot, panel, last, settings);
        ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
            chart::show(
                ui,
                look,
                &chart,
                view,
                Id::unique(("circuito-plot", place, i)),
            );
        });
    }
    ui.data_mut(|d| d.insert_temp(key, views));
}
