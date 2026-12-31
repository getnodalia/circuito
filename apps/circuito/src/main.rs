// SPDX-License-Identifier: MIT OR Apache-2.0
//! Circuito's desktop app: schematics and SPICE decks to open, check and simulate, native egui,
//! drawn in the Nodalia Design Language.
//!
//! `CIRCUITO_CONFIG_DIR` keeps the preferences somewhere else than the platform's config folder,
//! which is how two copies run side by side on one computer.

// A window app on Windows: no console opens beside it.
#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod app;
mod assistant;
mod bench;
mod boardcanvas;
mod boardpaint;
mod boardpanels;
mod canvas;
mod chrome;
mod codepane;
mod drawing;
mod frame;
mod home;
mod inspector;
#[cfg(target_os = "linux")]
mod linux_menu;
mod menu;
mod overlays;
mod palette;
mod panels;
mod plotview;
mod prefs;
mod quick;
mod recent_thumbs;
mod splash;
mod tools;
mod tree;
mod ui;
mod updates;
mod widgets;

use std::path::PathBuf;
use std::process::ExitCode;

use circuito_app::settings::Settings;

fn main() -> ExitCode {
    // `circuito-app --mcp`: the pipe an agent starts to work in the window that is already open.
    if nodalia_assistant::live::wanted() {
        return match nodalia_assistant::live::stdio("circuito", circuito_app::NAME) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("circuito-app: {e}");
                ExitCode::FAILURE
            }
        };
    }
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("circuito-app {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!(
                    "Usage: circuito-app [FILE.cir | FILE.circ | FILE.kicad_sch]...\n\nCIRCUITO_CONFIG_DIR=<folder> keeps the preferences in <folder>.\n--mcp connects an AI agent to the open window; allow it in Preferences, AI assistant."
                );
                return ExitCode::SUCCESS;
            }
            _ => {}
        }
    }
    // A launch that only names files goes to the Circuito already running, which opens them;
    // macOS hands Finder's files over as an Apple event instead of arguments. Copies run side by
    // side with their own `CIRCUITO_CONFIG_DIR` are apps of their own.
    let opener = match nodalia_open::Config::new(circuito_app::APP_ID)
        .hand_over(std::env::var_os("CIRCUITO_CONFIG_DIR").is_none())
        .start(std::env::args_os().skip(1))
    {
        nodalia_open::Launch::Forwarded => return ExitCode::SUCCESS,
        nodalia_open::Launch::Run(opener) => opener,
    };
    let open: Vec<PathBuf> = opener.initial_files().to_vec();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let settings = Settings::load();
    let ndl_controls = chrome::draws_frame(settings.native_window_controls);
    let mut viewport = chrome::frame(
        egui::ViewportBuilder::default()
            .with_title(circuito_app::NAME)
            .with_app_id(circuito_app::APP_ID)
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([860.0, 560.0]),
        ndl_controls,
    );
    // The drawing the person chose in Preferences; the official one until they do.
    let icon = nodalia_app_icon::Chooser::load(
        &nodalia_app_icon::apps::CIRCUITO,
        Settings::file().and_then(|f| f.parent().map(PathBuf::from)),
    );
    viewport = viewport.with_icon(icon.window_icon());
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let result = eframe::run_native(
        circuito_app::NAME,
        options,
        Box::new(move |cc| {
            if let Err(e) = icon.install(&cc.egui_ctx) {
                tracing::warn!("the app icon was not shown in the system: {e}");
            }
            // The window appears with this first frame, so the app itself is built behind the banner.
            let banner = splash::banner(&cc.egui_ctx, &settings);
            let boot = nodalia_splash::Boot::start(
                &cc.egui_ctx,
                banner,
                |_| (),
                move |ctx, ()| app::App::new(ctx, settings, open, opener),
            );
            Ok(Box::new(boot) as Box<dyn eframe::App>)
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("circuito-app: {e}");
            ExitCode::FAILURE
        }
    }
}
