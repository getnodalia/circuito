// SPDX-License-Identifier: MIT OR Apache-2.0
//! Everything that opens over the document: command search, Preferences, Keyboard shortcuts,
//! About and the question about unsaved changes. Each is a modal, closed with Escape, its close
//! button or a click outside it.

use circuito_app::commands::{Category, Cmd};
use circuito_app::i18n::{self, tr, trf, Lang};
use circuito_app::settings::Appearance;
use egui::{vec2, Align, Align2, Id, Key, Layout, RichText, Sense, Ui};
use nodalia_theme::about::{self, Info, Link};
use nodalia_theme::engineering::{self as eng, Look};
use nodalia_theme::for_egui::color;

use crate::app::{App, Overlay, Pending};
use crate::widgets::creator;

type Shown = (Overlay, bool);

fn modal(
    ctx: &egui::Context,
    look: &Look,
    id: &'static str,
    width: f32,
    top: bool,
    add: impl FnOnce(&mut Ui),
) -> bool {
    let frame = eng::island(look).inner_margin(16);
    let mut modal = egui::Modal::new(Id::unique(id)).frame(frame);
    if top {
        modal = modal.area(
            egui::Area::new(Id::unique(id))
                .kind(egui::UiKind::Modal)
                .anchor(Align2::CENTER_TOP, vec2(0.0, 96.0))
                .order(egui::Order::Foreground),
        );
    }
    let response = modal.show(ctx, |ui| {
        ui.set_width(width.min(ctx.content_rect().width() - 40.0));
        add(ui);
    });
    response.should_close()
}

pub fn show(ctx: &egui::Context, app: &mut App, look: &Look) {
    let overlay = std::mem::replace(&mut app.overlay, Overlay::None);
    let (next, close) = match overlay {
        Overlay::None => return,
        Overlay::Search(query) => search(ctx, app, look, query),
        Overlay::Preferences => preferences(ctx, app, look),
        Overlay::Shortcuts(filter) => shortcuts(ctx, look, filter),
        Overlay::About => about_window(ctx, app, look),
        Overlay::DesignRules(rules) => design_rules(ctx, app, look, rules),
        Overlay::Unsaved(pending) => unsaved(ctx, app, look, pending),
    };
    // A command run from inside an overlay may have opened another one: keep that.
    if matches!(app.overlay, Overlay::None) && !close {
        app.overlay = next;
    }
}

fn heading(ui: &mut Ui, look: &Look, title: &str, id: &'static str) -> bool {
    about::heading(ui, &creator(look), title, Id::unique((id, "close"))).closed
}

fn section(ui: &mut Ui, look: &Look, title: &str) {
    ui.add_space(14.0);
    ui.label(
        RichText::new(title)
            .font(eng::panel_title())
            .color(color(look.palette.text_secondary)),
    );
    ui.add_space(4.0);
}

// --- Command search -----------------------------------------------------------------------------

fn search(ctx: &egui::Context, app: &mut App, look: &Look, mut query: String) -> Shown {
    let mac = cfg!(target_os = "macos");
    let p = look.palette;
    let sel_id = Id::unique("circuito-search-selection");
    let mut sel: usize = ctx.data(|d| d.get_temp(sel_id)).unwrap_or(0);
    let needle = query.to_lowercase();
    let matches: Vec<Cmd> = Cmd::ALL
        .iter()
        .copied()
        .filter(|c| needle.is_empty() || c.translated().to_lowercase().contains(&needle))
        .collect();
    sel = sel.min(matches.len().saturating_sub(1));
    let (down, up, enter) = ctx.input(|i| {
        (
            i.key_pressed(Key::ArrowDown),
            i.key_pressed(Key::ArrowUp),
            i.key_pressed(Key::Enter),
        )
    });
    if down && sel + 1 < matches.len() {
        sel += 1;
    }
    if up {
        sel = sel.saturating_sub(1);
    }
    let mut chosen = if enter {
        matches.get(sel).copied()
    } else {
        None
    };
    let dismissed = modal(ctx, look, "circuito-search", 560.0, true, |ui| {
        crate::widgets::field(look).show(ui, |ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut query)
                    .frame(egui::Frame::NONE)
                    .font(eng::body())
                    .hint_text(tr("Type a command"))
                    .align(Align2::LEFT_CENTER)
                    .desired_width(f32::INFINITY),
            );
            if !response.has_focus() && !response.lost_focus() {
                response.request_focus();
            }
        });
        ui.add_space(8.0);
        if matches.is_empty() {
            ui.label(
                RichText::new(tr("No command matches."))
                    .font(eng::body())
                    .color(color(p.text_secondary)),
            );
        }
        egui::ScrollArea::vertical()
            .max_height(360.0)
            .id_salt("search-scroll")
            .show(ui, |ui| {
                for (i, cmd) in matches.iter().enumerate() {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                    if i == sel || response.hovered() {
                        ui.painter().rect_filled(rect, 7.0, color(p.accent_subtle));
                    }
                    let ink = if i == sel {
                        color(p.accent_text)
                    } else {
                        color(p.text_primary)
                    };
                    ui.painter().text(
                        rect.left_center() + vec2(10.0, 0.0),
                        Align2::LEFT_CENTER,
                        cmd.translated(),
                        eng::body(),
                        ink,
                    );
                    if let Some(s) = cmd.shortcut_label(mac) {
                        ui.painter().text(
                            rect.right_center() - vec2(10.0, 0.0),
                            Align2::RIGHT_CENTER,
                            s,
                            eng::value_font(),
                            color(p.text_secondary),
                        );
                    }
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, cmd.translated())
                    });
                    if response.clicked() {
                        chosen = Some(*cmd);
                    }
                }
            });
    });
    ctx.data_mut(|d| d.insert_temp(sel_id, sel));
    if let Some(cmd) = chosen {
        app.run(cmd);
        return (Overlay::None, true);
    }
    if dismissed {
        (Overlay::None, true)
    } else {
        (Overlay::Search(query), false)
    }
}

// --- Preferences --------------------------------------------------------------------------------

fn preferences(ctx: &egui::Context, app: &mut App, look: &Look) -> Shown {
    use nodalia_theme::engineering::preferences as prefs;
    let changed = std::cell::Cell::new(false);
    let mut closed = false;
    let width = (ctx.content_rect().width() - 80.0).clamp(560.0, 860.0);
    let height = (ctx.content_rect().height() - 190.0).clamp(280.0, 520.0);
    let dismissed = modal(ctx, look, "circuito-preferences", width, false, |ui| {
        closed = heading(ui, look, tr("Preferences"), "prefs");
        ui.add_space(6.0);
        let pages = [
            prefs::Page::new("appearance", tr("Appearance"), tr("Interface")),
            prefs::Page::new("startup", tr("Startup"), tr("Interface")),
            prefs::Page::new("language", tr("Language"), tr("Interface")),
            prefs::Page::new("panels", tr("Panels"), tr("Interface")),
            prefs::Page::new("files", tr("Files"), tr("Interface")),
            prefs::Page::new("simulation", tr("Simulation"), tr("Design")),
            prefs::Page::new("schematic", tr("Schematic"), tr("Design")),
            prefs::Page::new("board", tr("Board"), tr("Design")),
            prefs::Page::new("updates", tr("Updates"), tr("Design")),
        ];
        let id = Id::NULL.with("circuito-preferences-state");
        let mut state: prefs::State = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let labels = prefs::Labels {
            search: tr("Search settings"),
            no_match: tr("No setting matches"),
        };
        let s = &mut app.settings;
        let thumbs = &mut app.thumbs;
        ui.allocate_ui(vec2(width - 40.0, height), |ui| {
            prefs::show(ui, look, &pages, &mut state, &labels, |ui, cx, page| {
                let flag = |ui: &mut Ui, label: &'static str, hint: &'static str, v: &mut bool| {
                    changed.set(changed.get() | cx
                        .row(ui, label, hint, |ui| ui.checkbox(v, "").changed())
                        .unwrap_or(false));
                };
                match page {
                    "appearance" => cx.section(ui, tr("Theme"), |ui| {
                        cx.row(ui, tr("Appearance"), tr("Light, dark or the desktop's own"), |ui| {
                            for (a, label) in [
                                (Appearance::Dark, tr("Dark")),
                                (Appearance::Light, tr("Light")),
                                (Appearance::System, tr("System")),
                            ] {
                                if ui.selectable_label(s.appearance == a, label).clicked() {
                                    s.appearance = a;
                                    changed.set(true);
                                }
                            }
                        });
                        cx.row(ui, tr("Interface size"), tr("Scales text and controls of the whole window"), |ui| {
                            for percent in [150_u16, 125, 110, 100, 90, 80] {
                                if ui
                                    .selectable_label(s.ui_scale == percent, format!("{percent}%"))
                                    .clicked()
                                {
                                    s.ui_scale = percent;
                                    changed.set(true);
                                }
                            }
                        });
                        flag(ui, tr("High contrast"), tr("Stronger borders and text for low vision"), &mut s.high_contrast);
                        flag(ui, tr("Reduce motion"), tr("Turns off animations and the scroll bounce"), &mut s.reduced_motion);
                        if crate::chrome::NDL_CONTROLS_POSSIBLE {
                            flag(
                                ui,
                                tr("Use the desktop's own window buttons"),
                                tr("The window buttons of your desktop instead of Nodalia's"),
                                &mut s.native_window_controls,
                            );
                        }
                    }),
                    "startup" => cx.section(ui, tr("Startup"), |ui| {
                        flag(
                            ui,
                            tr("Open on Home"),
                            tr("Off, Circuito starts with a new circuit"),
                            &mut s.start_on_home,
                        );
                        flag(
                            ui,
                            tr("Show the loading banner"),
                            tr("Circuito's banner while the window gets ready"),
                            &mut s.loading_banner,
                        );
                    }),
                    "language" => cx.section(ui, tr("Language"), |ui| {
                        cx.row(ui, tr("Language"), tr("The language of the interface"), |ui| {
                            for (code, label) in
                                [("en", "English"), ("es", "Español"), ("auto", tr("System"))]
                            {
                                if ui.selectable_label(s.language == code, label).clicked() {
                                    s.language = code.to_owned();
                                    i18n::set(Lang::from_setting(code));
                                    changed.set(true);
                                }
                            }
                        });
                    }),
                    "panels" => cx.section(ui, tr("Panels"), |ui| {
                        flag(ui, tr("Navigator"), tr("The parts and the sheets of the circuit"), &mut s.show_navigator);
                        flag(ui, tr("Properties"), tr("Inspector and selection details"), &mut s.show_properties);
                        flag(ui, tr("Results"), tr("Plots and measurements of the analyses"), &mut s.show_results);
                        flag(ui, tr("Netlist"), tr("The circuit's text form beside the drawing"), &mut s.show_script);
                        flag(ui, tr("Show the grid"), tr("A grid behind the schematic and the board"), &mut s.show_grid);
                    }),
                    "files" => cx.section(ui, tr("Recent files"), |ui| {
                        cx.row(ui, tr("Recent files kept"), tr("How many circuits Home and File > Open recent list"), |ui| {
                            let mut n = s.recent_limit;
                            if ui
                                .add(egui::DragValue::new(&mut n).range(
                                    circuito_app::settings::MIN_RECENT_LIMIT..=circuito_app::settings::MAX_RECENT_LIMIT,
                                ))
                                .changed()
                            {
                                s.recent_limit = n;
                                s.sanitize();
                                changed.set(true);
                            }
                        });
                        cx.row(ui, tr("Forget the recent files"), tr("Empties the list; the files stay where they are"), |ui| {
                            if ui.button(tr("Clear")).clicked() {
                                s.recent.clear();
                                changed.set(true);
                            }
                        });
                        flag(
                            ui,
                            tr("Pictures of the recent files"),
                            tr("Home shows each schematic or board; made in the background and kept on disk"),
                            &mut s.recent_thumbnails,
                        );
                        let on_disk = trf("{} on disk; they are made again when needed", &[
                            &nodalia_theme::thumbs::size_text(thumbs.cache_bytes()),
                        ]);
                        cx.row(ui, tr("Delete the saved pictures"), &on_disk, |ui| {
                            if ui.button(tr("Delete")).clicked() {
                                thumbs.clear();
                            }
                        });
                    }),
                    "simulation" => cx.section(ui, tr("Simulation"), |ui| {
                        flag(
                            ui,
                            tr("Open the results when an analysis runs"),
                            tr("Shows the Results panel as soon as you start an analysis"),
                            &mut s.open_results_on_run,
                        );
                        flag(
                            ui,
                            tr("Run the analyses when a circuit opens or changes"),
                            tr("Analyses run on a worker thread, so the window stays responsive."),
                            &mut s.auto_run,
                        );
                    }),
                    "schematic" => cx.section(ui, tr("Schematic"), |ui| {
                        grid_spacing(ui, cx, s, &changed);
                        flag(
                            ui,
                            tr("Draw a hop where wires cross without joining"),
                            tr("A small arc where two wires cross and are not connected"),
                            &mut s.hop_wires,
                        );
                    }),
                    "board" => cx.section(ui, tr("Board"), |ui| {
                        grid_spacing(ui, cx, s, &changed);
                        flag(
                            ui,
                            tr("Fill the pours again when the board is edited"),
                            tr("Pours are refilled once the board has been edited, never when it opens"),
                            &mut s.auto_fill,
                        );
                    }),
                    _ => cx.section(ui, tr("Updates"), |ui| {
                        flag(
                            ui,
                            tr("Check for updates when Circuito starts"),
                            tr("Looks for a new release in the background"),
                            &mut s.check_updates,
                        );
                    }),
                }
            });
        });
        ui.data_mut(|d| d.insert_temp(id, state));
    });
    if changed.get() {
        app.save_settings();
    }
    if closed || dismissed {
        (Overlay::None, true)
    } else {
        (Overlay::Preferences, false)
    }
}

/// The grid-spacing row, shared by the schematic and the board pages.
fn grid_spacing(
    ui: &mut Ui,
    cx: &nodalia_theme::engineering::preferences::Cx,
    s: &mut circuito_app::settings::Settings,
    changed: &std::cell::Cell<bool>,
) {
    use circuito_app::settings::GridSpacing;
    cx.row(
        ui,
        tr("Grid spacing"),
        tr("How close together the dots of the grid are drawn"),
        |ui| {
            for (g, label) in [
                (GridSpacing::Coarse, tr("Coarse")),
                (GridSpacing::Normal, tr("Normal")),
                (GridSpacing::Fine, tr("Fine")),
            ] {
                if ui.selectable_label(s.grid_spacing == g, label).clicked() {
                    s.grid_spacing = g;
                    changed.set(true);
                }
            }
        },
    );
}

// --- Keyboard shortcuts -------------------------------------------------------------------------

fn shortcuts(ctx: &egui::Context, look: &Look, mut filter: String) -> Shown {
    let mac = cfg!(target_os = "macos");
    let p = look.palette;
    let mut closed = false;
    let dismissed = modal(ctx, look, "circuito-shortcuts", 560.0, false, |ui| {
        closed = heading(ui, look, tr("Keyboard shortcuts"), "keys");
        ui.add_space(8.0);
        crate::widgets::field(look).show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut filter)
                    .frame(egui::Frame::NONE)
                    .font(eng::body())
                    .hint_text(tr("Filter commands…"))
                    .align(Align2::LEFT_CENTER)
                    .desired_width(f32::INFINITY),
            );
        });
        ui.add_space(8.0);
        let needle = filter.to_lowercase();
        egui::ScrollArea::vertical()
            .id_salt("keys-scroll")
            .auto_shrink([false, false])
            .min_scrolled_height((ui.ctx().content_rect().height() - 240.0).clamp(200.0, 520.0))
            .max_height((ui.ctx().content_rect().height() - 240.0).clamp(200.0, 520.0))
            .show(ui, |ui| {
                for category in Category::ALL {
                    let rows: Vec<Cmd> = Cmd::ALL
                        .iter()
                        .copied()
                        .filter(|c| c.category() == category)
                        .filter(|c| {
                            needle.is_empty() || c.translated().to_lowercase().contains(&needle)
                        })
                        .collect();
                    if rows.is_empty() {
                        continue;
                    }
                    section(ui, look, tr(category.label()));
                    for cmd in rows {
                        ui.horizontal(|ui| {
                            // Leave room for the floating scroll bar on the right.
                            ui.set_max_width(ui.available_width() - 14.0);
                            ui.label(
                                RichText::new(cmd.translated())
                                    .font(eng::body())
                                    .color(color(p.text_primary)),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if let Some(s) = cmd.shortcut_label(mac) {
                                    ui.label(
                                        RichText::new(s)
                                            .font(eng::value_font())
                                            .color(color(p.text_secondary)),
                                    );
                                }
                            });
                        });
                    }
                }
            });
    });
    if closed || dismissed {
        (Overlay::None, true)
    } else {
        (Overlay::Shortcuts(filter), false)
    }
}

// --- About --------------------------------------------------------------------------------------

fn about_window(ctx: &egui::Context, app: &mut App, look: &Look) -> Shown {
    let version = trf("Version {}", &[env!("CARGO_PKG_VERSION")]);
    let links = [
        Link {
            label: tr("Website"),
            url: "https://getnodalia.com/circuito",
        },
        Link {
            label: tr("Source code"),
            url: "https://github.com/getnodalia/circuito",
        },
        Link {
            label: tr("Report a problem"),
            url: "https://github.com/getnodalia/circuito/issues",
        },
    ];
    let footer = format!(
        "MIT OR Apache-2.0 · © Nodalia · {}",
        tr("Icon: original work.")
    );
    let info = Info {
        name: circuito_app::NAME,
        version: &version,
        tagline: tr("Open and check schematics, then simulate them: operating point, AC, transient and DC sweeps."),
        suite: tr("Part of Nodalia · Engineering"),
        links: &links,
        footer: &footer,
    };
    let texture = app.icon(ctx);
    let mut closed = false;
    let dismissed = modal(
        ctx,
        look,
        "circuito-about",
        about::measures::WIDTH,
        false,
        |ui| {
            closed = heading(ui, look, tr("About Circuito"), "about");
            let page = about::page(ui, &creator(look), &info, |ui, rect| {
                ui.painter().image(
                    texture,
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            });
            if let Some(link) = page.picked.and_then(|i| links.get(i)) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(link.url));
            }
        },
    );
    if closed || dismissed {
        (Overlay::None, true)
    } else {
        (Overlay::About, false)
    }
}

// --- Design rules -------------------------------------------------------------------------------

/// One number of the rules, in millimetres on the screen and nanometres in the rules.
fn rule_mm(ui: &mut Ui, label: &str, nm: &mut i64) {
    ui.label(label);
    let mut mm = *nm as f64 / 1e6;
    if ui
        .add(
            egui::DragValue::new(&mut mm)
                .speed(0.005)
                .range(0.0..=20.0)
                .max_decimals(4)
                .suffix(" mm"),
        )
        .changed()
    {
        *nm = (mm * 1e6).round() as i64;
    }
    ui.end_row();
}

fn design_rules(
    ctx: &egui::Context,
    app: &mut App,
    look: &Look,
    mut rules: Box<circuito_pcb::drc::Rules>,
) -> Shown {
    use circuito_pcb::drc::ViolationCode;
    enum Answer {
        Apply,
        Profile,
    }
    let mut answer: Option<Answer> = None;
    let mut closed = false;
    let dismissed = modal(ctx, look, "circuito-design-rules", 560.0, false, |ui| {
        closed = heading(ui, look, tr("Design rules"), "rules");
        ui.label(
            RichText::new(tr(
                "The board is checked against these numbers. They are kept in its file; KiCad files do not hold them.",
            ))
            .font(eng::caption())
            .color(color(look.palette.text_secondary)),
        );
        egui::ScrollArea::vertical()
            .id_salt("rules-scroll")
            .auto_shrink([false, false])
            .min_scrolled_height((ui.ctx().content_rect().height() - 240.0).clamp(200.0, 420.0))
            .max_height((ui.ctx().content_rect().height() - 240.0).clamp(200.0, 420.0))
            .show(ui, |ui| {
                let r = &mut *rules;
                section(ui, look, tr("Tracks"));
                egui::Grid::new("rules-tracks")
                    .num_columns(2)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        rule_mm(ui, tr("Minimum track width"), &mut r.min_track_width);
                    });
                section(ui, look, tr("Clearance"));
                egui::Grid::new("rules-clearance")
                    .num_columns(2)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        rule_mm(ui, tr("Track to track"), &mut r.clearance.track_track);
                        rule_mm(ui, tr("Track to pad"), &mut r.clearance.track_pad);
                        rule_mm(ui, tr("Track to via"), &mut r.clearance.track_via);
                        rule_mm(ui, tr("Pad to pad"), &mut r.clearance.pad_pad);
                        rule_mm(ui, tr("Pad to via"), &mut r.clearance.pad_via);
                        rule_mm(ui, tr("Via to via"), &mut r.clearance.via_via);
                        rule_mm(ui, tr("Pour to copper"), &mut r.clearance.zone_copper);
                        rule_mm(ui, tr("Copper to board edge"), &mut r.copper_to_edge);
                    });
                section(ui, look, tr("Vias and holes"));
                egui::Grid::new("rules-vias")
                    .num_columns(2)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        rule_mm(ui, tr("Minimum via diameter"), &mut r.min_via_diameter);
                        rule_mm(ui, tr("Minimum via drill"), &mut r.min_via_drill);
                        rule_mm(ui, tr("Minimum annular ring"), &mut r.min_annular_ring);
                        rule_mm(ui, tr("Minimum drill"), &mut r.min_drill);
                        rule_mm(ui, tr("Hole to hole"), &mut r.hole_to_hole);
                    });
                section(ui, look, tr("Silkscreen and mask"));
                egui::Grid::new("rules-silk")
                    .num_columns(2)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        rule_mm(ui, tr("Silkscreen to pad"), &mut r.silk_to_pad);
                        rule_mm(ui, tr("Minimum silkscreen width"), &mut r.min_silk_width);
                        rule_mm(ui, tr("Minimum mask web"), &mut r.min_mask_web);
                    });
                section(ui, look, tr("Checks"));
                ui.checkbox(&mut r.check_courtyards, tr("Courtyards must not overlap"));
                ui.checkbox(&mut r.reject_acute_traces, tr("Report acute angles"));
                ui.checkbox(&mut r.check_dangling, tr("Report dangling tracks"));
                section(ui, look, tr("Rules switched off"));
                ui.label(
                    RichText::new(tr("A rule that is switched off reports nothing."))
                        .font(eng::caption())
                        .color(color(look.palette.text_tertiary)),
                );
                ui.add_space(4.0);
                for code in ViolationCode::ALL {
                    let mut off = r.disabled.contains(&code);
                    if ui
                        .checkbox(&mut off, circuito_app::pcbview::rule_title(code))
                        .changed()
                    {
                        r.disabled.retain(|c| *c != code);
                        if off {
                            r.disabled.push(code);
                        }
                    }
                }
            });
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button(tr("Apply")).clicked() {
                answer = Some(Answer::Apply);
            }
            if ui.button(tr("Use the profile's rules")).clicked() {
                answer = Some(Answer::Profile);
            }
            if ui.button(tr("Cancel")).clicked() {
                closed = true;
            }
        });
    });
    if let Some(a) = answer {
        let action = match a {
            Answer::Apply => Some(rules.clone()),
            Answer::Profile => None,
        };
        let said = app
            .ws
            .active_mut()
            .map(|doc| doc.apply_board(circuito_app::boardedit::BoardAction::SetRules(action)));
        if let Some(Err(e)) = said {
            app.toast(e);
            return (Overlay::DesignRules(rules), false);
        }
        return (Overlay::None, true);
    }
    if closed || dismissed {
        (Overlay::None, true)
    } else {
        (Overlay::DesignRules(rules), false)
    }
}

// --- Unsaved changes ----------------------------------------------------------------------------

fn unsaved(ctx: &egui::Context, app: &mut App, look: &Look, pending: Pending) -> Shown {
    let p = look.palette;
    let names: Vec<(u64, String)> = app
        .ws
        .docs()
        .iter()
        .filter(|d| d.dirty())
        .map(|d| (d.id, d.circuit.name()))
        .collect();
    let target = match pending {
        Pending::Close(id) => names.iter().find(|(i, _)| *i == id).cloned(),
        Pending::Quit => None,
    };
    // Nothing is left to ask about.
    if names.is_empty() || (matches!(pending, Pending::Close(_)) && target.is_none()) {
        if let Pending::Close(id) = pending {
            app.request_close(id);
        }
        return (Overlay::None, true);
    }
    enum Answer {
        Cancel,
        Discard,
        Save,
    }
    let mut answer: Option<Answer> = None;
    let dismissed = modal(ctx, look, "circuito-unsaved", 440.0, false, |ui| {
        let title = match &target {
            Some((_, name)) => trf("Save the changes to {}?", &[name]),
            None => tr("Quit with unsaved changes?").to_owned(),
        };
        ui.label(
            RichText::new(title)
                .font(eng::panel_title())
                .color(color(p.text_primary)),
        );
        ui.add_space(8.0);
        let body = match &target {
            Some(_) => tr("Your changes are lost if you do not save them.").to_owned(),
            None => trf(
                "These circuits have changes that are not saved: {}",
                &[&names
                    .iter()
                    .map(|(_, n)| n.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")],
            ),
        };
        ui.label(
            RichText::new(body)
                .font(eng::body())
                .color(color(p.text_secondary)),
        );
        ui.add_space(14.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if target.is_some() && ui.button(tr("Save")).clicked() {
                answer = Some(Answer::Save);
            }
            if ui
                .button(if target.is_some() {
                    tr("Discard")
                } else {
                    tr("Quit without saving")
                })
                .clicked()
            {
                answer = Some(Answer::Discard);
            }
            if ui.button(tr("Cancel")).clicked() {
                answer = Some(Answer::Cancel);
            }
        });
    });
    match answer {
        Some(Answer::Save) => {
            if let Pending::Close(id) = pending {
                app.save_then_close(id);
            }
            (Overlay::None, true)
        }
        Some(Answer::Discard) => {
            app.discard(pending);
            (Overlay::None, true)
        }
        Some(Answer::Cancel) => (Overlay::None, true),
        None if dismissed => (Overlay::None, true),
        None => (Overlay::Unsaved(pending), false),
    }
}
