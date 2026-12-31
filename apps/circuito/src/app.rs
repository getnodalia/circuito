// SPDX-License-Identifier: MIT OR Apache-2.0
//! The application: its state, the commands, background work and the frame loop.
//!
//! Nothing here reads a file or solves a circuit on the window's thread. Files are read on a
//! thread of their own and answer through a channel; analyses run on the simulation worker; the
//! file dialog runs on a thread too.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use circuito_app::boardedit::FillOutcome;
use circuito_app::commands::Cmd;
use circuito_app::document::{self, Circuit, Module, Sample};
use circuito_app::editing::Tool;
use circuito_app::i18n::{self, tr, trf, Lang};
use circuito_app::pcbview::BoardTool;
use circuito_app::settings::{Appearance, Settings};
use circuito_app::sim::Runner;
use circuito_app::workspace::{result_kind, Bottom, RunError, Tab, Which, Workspace};
use circuito_core::edit::Clip;
use nodalia_theme::engineering::{self as eng, Look};
use nodalia_theme::for_egui::Appearance as NdlAppearance;
use nodalia_theme::{Accent, Mode};

use crate::{chrome, ui};

/// What covers the document.
#[derive(Clone, Debug, PartialEq)]
pub enum Overlay {
    None,
    Search(String),
    Preferences,
    Shortcuts(String),
    About,
    /// The board's design rules, being edited (the draft is applied or dropped).
    DesignRules(Box<circuito_pcb::drc::Rules>),
    /// A circuit with changes the file does not have is about to go.
    Unsaved(Pending),
}

/// What waits for the answer about unsaved changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pending {
    /// Close the circuit with this id.
    Close(u64),
    /// Quit the application.
    Quit,
}

pub struct Toast {
    pub text: String,
    pub until: f64,
}

/// Where a file that was read goes.
enum Target {
    /// Open it as a circuit of its own.
    New,
    /// Replace the circuit with this id, which was read from the same file.
    Reload(u64),
}

/// What a background thread says.
enum Msg {
    Picked(Option<PathBuf>),
    Loaded {
        path: PathBuf,
        target: Target,
        result: Box<Result<Circuit, String>>,
    },
    /// The name chosen for a circuit that has none (or a new one).
    SavePicked {
        id: u64,
        path: Option<PathBuf>,
    },
    Saved {
        id: u64,
        path: PathBuf,
        rev: u64,
        /// How many things the file's format could not hold (KiCad boards).
        left_out: usize,
        result: Result<(), String>,
    },
    /// The folder chosen for the manufacturing files of board `id`, or none when cancelled.
    ExportFolder {
        id: u64,
        folder: Option<PathBuf>,
    },
    /// The manufacturing files were written (the folder and how many), or could not be.
    Exported {
        id: u64,
        result: Result<ExportedFiles, String>,
    },
    /// The pours of board `id` were filled for revision `rev` (the board with the fills), or could not be.
    ZonesFilled {
        id: u64,
        rev: u64,
        result: Box<Result<circuito_pcb::board::Board, String>>,
    },
    /// The shortest track round the obstacles that `key` asked for on board `id`.
    WalkFound {
        id: u64,
        key: circuito_app::pcbview::WalkKey,
        result: Result<circuito_pcb::shove::Shove, String>,
    },
    /// The rules check of a board, made for revision `rev`.
    BoardChecked {
        id: u64,
        rev: u64,
        report: Option<circuito_pcb::drc::DrcReport>,
    },
}

/// The folder of the manufacturing files, how many there are and what they had to say.
type ExportedFiles = (PathBuf, usize, Vec<String>);

pub struct App {
    pub settings: Settings,
    pub ws: Workspace,
    pub overlay: Overlay,
    /// Home (start cards and recent files) covers the document.
    pub home: bool,
    /// The module whose page Home shows (`None` is the first page).
    pub home_page: Option<Module>,
    /// What Home keeps between frames.
    pub start: crate::home::State,
    /// What the instruments keep between frames.
    pub bench: crate::bench::Bench,
    pub toasts: Vec<Toast>,
    /// Files being read.
    pub loading: usize,
    /// Where the pointer is on the drawing, in grid units, while it is over it.
    pub hover: Option<(f32, f32)>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    dialog_open: bool,
    /// What was copied on the drawing, and how many times it was pasted since.
    clip: Clip,
    pasted: i32,
    /// What to do once the circuit being saved is on disk.
    after_save: Option<Pending>,
    /// What is typed in the parts palette's search field.
    pub part_filter: String,
    /// The window may close: nothing is left to ask about.
    quitting: bool,
    applied: Option<(Appearance, bool, bool, u16)>,
    decorated: Option<bool>,
    #[cfg(target_os = "linux")]
    menu: Option<crate::linux_menu::GlobalMenu>,
    ctx: egui::Context,
    /// Pictures of the recent files on Home.
    pub thumbs: nodalia_theme::thumbs::Thumbs,
    updates: crate::updates::Runtime,
    /// The AI assistant.
    pub ai: crate::assistant::Runtime,
    /// Circuits that reach Circuito from the file manager after it started (Finder, Open With, a
    /// second launch with a file).
    opener: nodalia_open::Opener,
}

pub fn mode_for(dark: bool, high_contrast: bool) -> Mode {
    match (dark, high_contrast) {
        (false, false) => Mode::Light,
        (true, false) => Mode::Dark,
        (false, true) => Mode::LightHc,
        (true, true) => Mode::DarkHc,
    }
}

/// Whether `appearance` means dark on this computer now.
pub fn is_dark(appearance: Appearance, ctx: &egui::Context) -> bool {
    match appearance {
        Appearance::System => ctx.theme() == egui::Theme::Dark,
        Appearance::Light => false,
        Appearance::Dark => true,
    }
}

impl App {
    pub fn new(
        ctx: &egui::Context,
        settings: Settings,
        open: Vec<PathBuf>,
        opener: nodalia_open::Opener,
    ) -> App {
        i18n::set(Lang::from_setting(&settings.language));
        let ctx = ctx.clone();
        let decimal = circuito_app::region::follow_system();
        ctx.options_mut(|o| o.decimal_separator = decimal);
        let wake = ctx.clone();
        opener.set_wake(move || wake.request_repaint());
        let mut fonts = eng::font_definitions();
        // The theme already puts Arco in front, at its current version and with its
        // scripts; this only adds Nodalia's colour emoji behind the text faces.
        nodalia_arco::install_emoji(&mut fonts);
        ctx.set_fonts(fonts);
        eng::apply_text_styles(&ctx);
        let (tx, rx) = channel();
        let wake = ctx.clone();
        let runner = Runner::spawn(move || crate::assistant::paint_soon(&wake)).ok();
        let mut app = App {
            ws: Workspace::new(runner),
            settings,
            overlay: Overlay::None,
            home: false,
            home_page: None,
            start: crate::home::State::new(),
            bench: crate::bench::Bench::default(),
            toasts: Vec::new(),
            loading: 0,
            hover: None,
            tx,
            rx,
            dialog_open: false,
            clip: Clip::default(),
            pasted: 0,
            after_save: None,
            part_filter: String::new(),
            quitting: false,
            applied: None,
            decorated: None,
            #[cfg(target_os = "linux")]
            menu: crate::linux_menu::install(
                &ctx,
                std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty()),
            ),
            ai: crate::assistant::Runtime::new(&ctx),
            ctx,
            thumbs: crate::recent_thumbs::new(),
            updates: crate::updates::Runtime::default(),
            opener,
        };
        if app.settings.check_updates {
            app.updates.start(false);
        }
        app.ws.set_board_defaults(app.settings.board);
        let ctx = app.ctx.clone();
        app.apply_appearance(&ctx);
        app.start(open);
        app
    }

    /// The first circuits: the files named on the command line, else Home or a new circuit.
    fn start(&mut self, open: Vec<PathBuf>) {
        let given: Vec<PathBuf> = open.into_iter().filter(|p| p.is_file()).collect();
        if !given.is_empty() {
            for path in given {
                self.load(path, Target::New);
            }
        } else if self.settings.start_on_home {
            self.home = true;
        } else {
            self.run(Cmd::New);
        }
    }

    pub fn context(&self) -> &egui::Context {
        &self.ctx
    }

    pub fn ndl_controls(&self) -> bool {
        chrome::draws_frame(self.settings.native_window_controls)
    }

    pub fn dark(&self, ctx: &egui::Context) -> bool {
        is_dark(self.settings.appearance, ctx)
    }

    /// The colours to draw with, following the system theme when asked to.
    pub fn look(&self, ctx: &egui::Context) -> (Look, Mode) {
        let mode = mode_for(self.dark(ctx), self.settings.high_contrast);
        (Look::new(eng::palette(mode, Accent::Circuito)), mode)
    }

    /// The icon at `points`, drawn at that size so it stays sharp; made once per size.
    pub fn icon(ctx: &egui::Context, points: f32) -> Option<egui::TextureId> {
        nodalia_app_icon::texture(
            ctx,
            &nodalia_app_icon::apps::CIRCUITO,
            nodalia_app_icon::Style::Face,
            points,
        )
        .map(|icon| icon.id())
    }

    fn apply_appearance(&mut self, ctx: &egui::Context) {
        let key = (
            self.settings.appearance,
            self.settings.high_contrast,
            self.settings.reduced_motion,
            self.settings.ui_scale,
        );
        if self.applied == Some(key) {
            return;
        }
        self.applied = Some(key);
        ctx.set_zoom_factor(f32::from(self.settings.ui_scale) / 100.0);
        let appearance = |dark: bool| NdlAppearance {
            mode: mode_for(dark, self.settings.high_contrast),
            accent: Accent::Circuito,
            reduced_motion: self.settings.reduced_motion,
            ..NdlAppearance::default()
        };
        match self.settings.appearance {
            Appearance::System => eng::apply(ctx, &appearance(false), true),
            Appearance::Light => eng::apply(ctx, &appearance(false), false),
            Appearance::Dark => eng::apply(ctx, &appearance(true), false),
        }
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        let now = self.ctx.input(|i| i.time);
        self.toasts.push(Toast {
            text: text.into(),
            until: now + 4.0,
        });
        self.ctx.request_repaint();
    }

    /// Save the preferences on a thread of their own.
    pub fn save_settings(&self) {
        self.settings.save_in_background(|result| {
            if let Err(e) = result {
                tracing::warn!("could not save the preferences: {e}");
            }
        });
    }

    // --- Files --------------------------------------------------------------------------------

    /// Read `path` on a thread of its own.
    fn load(&mut self, path: PathBuf, target: Target) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let read = path.clone();
        let spawned = std::thread::Builder::new()
            .name("open-file".into())
            .spawn(move || {
                let result = Box::new(Circuit::open(&read));
                let _ = tx.send(Msg::Loaded {
                    path: read,
                    target,
                    result,
                });
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.loading += 1,
            Err(_) => {
                let name = document::file_name(&path);
                self.toast(trf(
                    "Could not open {}: {}",
                    &[&name, tr("no thread to read it")],
                ));
            }
        }
    }

    fn pick_open(&mut self) {
        if self.dialog_open {
            return;
        }
        self.dialog_open = true;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let title = tr("Open a circuit");
        let filter = tr("Circuits, boards, KiCad files and SPICE decks");
        let extensions: Vec<&str> = document::SCHEMATIC_EXTENSIONS
            .iter()
            .chain(document::SCRIPT_EXTENSIONS.iter())
            .chain(document::KICAD_EXTENSIONS.iter())
            .chain(document::BOARD_EXTENSIONS.iter())
            .chain(document::KICAD_BOARD_EXTENSIONS.iter())
            .chain(document::SPICE_EXTENSIONS.iter())
            .copied()
            .collect();
        let spawned = std::thread::Builder::new()
            .name("open-dialog".into())
            .spawn(move || {
                let picked = pollster::block_on(
                    rfd::AsyncFileDialog::new()
                        .set_title(title)
                        .add_filter(filter, &extensions)
                        .pick_file(),
                )
                .map(|f| f.path().to_path_buf());
                let _ = tx.send(Msg::Picked(picked));
                ctx.request_repaint();
            });
        if spawned.is_err() {
            self.dialog_open = false;
            self.toast(tr("Could not open the file dialog."));
        }
    }

    pub fn open_path(&mut self, path: PathBuf) {
        self.load(path, Target::New);
    }

    pub fn open_sample(&mut self, sample: Sample) {
        self.ws.open(Circuit::sample(sample));
        self.opened();
    }

    pub fn open_blank_board(&mut self) {
        match Circuit::blank_board() {
            Ok(c) => {
                self.ws.open(c);
                self.opened();
            }
            Err(e) => self.toast(&e),
        }
    }

    pub fn open_sample_deck(&mut self) {
        match Circuit::sample_deck() {
            Ok(c) => {
                self.ws.open(c);
                self.opened();
            }
            Err(e) => self.toast(&e),
        }
    }

    pub fn open_sample_board(&mut self) {
        match Circuit::sample_board() {
            Ok(c) => {
                self.ws.open(c);
                self.opened();
            }
            Err(e) => self.toast(&e),
        }
    }

    /// What follows a circuit coming up as the shown one.
    fn opened(&mut self) {
        self.home = false;
        self.ws.show_opened();
        if self.settings.auto_run {
            // A circuit that cannot run says why in the simulation panel; nothing to announce.
            let _ = self.ws.run(Which::All);
        }
    }

    // --- Saving -------------------------------------------------------------------------------

    /// Save circuit `id`; ask for a name first when it has none (or `as_new`).
    pub fn save_doc(&mut self, id: u64, as_new: bool) {
        let now = self.ctx.input(|i| i.time);
        let Some(doc) = self.ws.docs_mut().iter_mut().find(|d| d.id == id) else {
            return;
        };
        if doc.is_board() {
            let known = doc
                .circuit
                .path
                .clone()
                .filter(|p| document::is_board_writable_extension(p));
            match known {
                Some(path) if !as_new => self.write(id, path),
                other => self.pick_save(id, other),
            }
            return;
        }
        if !doc.editable() {
            self.after_save = None;
            self.toast(tr("Only drawn circuits can be saved here."));
            return;
        }
        // What is in the code pane counts, even if the person has not paused yet.
        doc.script_settle(now, true);
        if !doc.script.is_clean() {
            self.after_save = None;
            self.toast(tr("Fix the problems in the code first."));
            return;
        }
        doc.refresh();
        let known = doc
            .circuit
            .path
            .clone()
            .filter(|p| document::is_writable_extension(p));
        match known {
            Some(path) if !as_new => self.write(id, path),
            other => self.pick_save(id, other),
        }
    }

    fn pick_save(&mut self, id: u64, current: Option<PathBuf>) {
        if self.dialog_open {
            return;
        }
        self.dialog_open = true;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let board = self
            .ws
            .docs()
            .iter()
            .find(|d| d.id == id)
            .is_some_and(|d| d.is_board());
        let title = if board {
            tr("Save the board")
        } else {
            tr("Save the circuit")
        };
        let name = self
            .ws
            .docs()
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.circuit.name())
            .unwrap_or_default();
        let name = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .map_or_else(|| tr("Circuit").to_owned(), str::to_owned);
        let (drawn, text) = if board {
            (tr("Board"), tr("KiCad board"))
        } else {
            (tr("Circuit"), tr("Circuit as code"))
        };
        let spawned = std::thread::Builder::new()
            .name("save-dialog".into())
            .spawn(move || {
                let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
                dialog = if board {
                    dialog
                        .set_file_name(format!("{name}.circuito-pcb"))
                        .add_filter(drawn, &document::BOARD_EXTENSIONS)
                        .add_filter(text, &document::KICAD_BOARD_EXTENSIONS)
                } else {
                    dialog
                        .set_file_name(format!("{name}.{}", document::SCHEMATIC_EXTENSION))
                        .add_filter(drawn, &document::SCHEMATIC_EXTENSIONS)
                        .add_filter(text, &document::SCRIPT_EXTENSIONS)
                };
                if let Some(dir) = current.as_deref().and_then(Path::parent) {
                    dialog = dialog.set_directory(dir);
                }
                let picked = pollster::block_on(dialog.save_file()).map(|f| {
                    if board {
                        document::board_with_extension_if_missing(f.path())
                    } else {
                        document::with_extension_if_missing(f.path())
                    }
                });
                let _ = tx.send(Msg::SavePicked { id, path: picked });
                ctx.request_repaint();
            });
        if spawned.is_err() {
            self.dialog_open = false;
            self.after_save = None;
            self.toast(tr("Could not open the file dialog."));
        }
    }

    /// Ask where to put the manufacturing files of the board being shown.
    fn pick_export_folder(&mut self) {
        let Some(id) = self.ws.active().filter(|d| d.is_board()).map(|d| d.id) else {
            self.toast(tr("Open a board to export its manufacturing files."));
            return;
        };
        if self.dialog_open {
            return;
        }
        self.dialog_open = true;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let start = self
            .ws
            .active()
            .and_then(|d| d.circuit.path.clone())
            .and_then(|p| p.parent().map(Path::to_path_buf));
        let title = tr("Where to put the manufacturing files");
        let spawned = std::thread::Builder::new()
            .name("export-dialog".into())
            .spawn(move || {
                let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
                if let Some(dir) = start {
                    dialog = dialog.set_directory(dir);
                }
                let folder =
                    pollster::block_on(dialog.pick_folder()).map(|f| f.path().to_path_buf());
                let _ = tx.send(Msg::ExportFolder { id, folder });
                ctx.request_repaint();
            });
        if spawned.is_err() {
            self.dialog_open = false;
            self.toast(tr("Could not open the file dialog."));
        }
    }

    /// Build the manufacturing files of board `id` and write them into `folder`, off the window
    /// thread. Nothing is written when any of them cannot be made.
    fn export_manufacturing(&mut self, id: u64, folder: PathBuf) {
        let Some(board) = self
            .ws
            .docs()
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| d.circuit.board.clone())
        else {
            return;
        };
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("export-files".into())
            .spawn(move || {
                let result = circuito_pcb::package::manufacturing(&board)
                    .map_err(|e| e.to_string())
                    .and_then(|set| {
                        for f in &set.files {
                            document::write_atomically(&folder.join(&f.name), &f.content)?;
                        }
                        Ok((folder, set.files.len(), set.warnings))
                    });
                let _ = tx.send(Msg::Exported { id, result });
                ctx.request_repaint();
            });
        if spawned.is_err() {
            self.toast(tr("Could not start the export."));
        }
    }

    /// Write circuit `id` to `path` on a thread of its own, through a temporary sibling.
    fn write(&mut self, id: u64, path: PathBuf) {
        let Some(doc) = self.ws.docs().iter().find(|d| d.id == id) else {
            self.after_save = None;
            return;
        };
        let rev = doc.rev;
        let text = match (doc.circuit.schematic.as_ref(), doc.circuit.board.as_ref()) {
            (_, Some(b)) => document::serialise_board(b, &path),
            (Some(s), None) => document::serialise(s, &path).map(|t| (t, Vec::new())),
            (None, None) => Err(tr("There is no drawing to save.").to_owned()),
        };
        let (text, left_out) = match text {
            Ok((t, notes)) => (t, notes.len()),
            Err(e) => {
                self.after_save = None;
                self.toast(trf(
                    "Could not save {}: {}",
                    &[&document::file_name(&path), &e],
                ));
                return;
            }
        };
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let target = path.clone();
        let spawned = std::thread::Builder::new()
            .name("save-file".into())
            .spawn(move || {
                let result = document::write_atomically(&target, &text);
                let _ = tx.send(Msg::Saved {
                    id,
                    path: target,
                    rev,
                    left_out,
                    result,
                });
                ctx.request_repaint();
            });
        if spawned.is_err() {
            self.after_save = None;
            self.toast(tr("Could not start saving."));
        }
    }

    fn saved(
        &mut self,
        id: u64,
        path: PathBuf,
        rev: u64,
        left_out: usize,
        result: Result<(), String>,
    ) {
        let name = document::file_name(&path);
        if let Err(e) = result {
            self.after_save = None;
            self.toast(trf("Could not save {}: {}", &[&name, &e]));
            return;
        }
        if let Some(doc) = self.ws.docs_mut().iter_mut().find(|d| d.id == id) {
            doc.saved_rev = rev;
            doc.circuit.path = Some(path.clone());
            doc.circuit.sample = None;
        }
        self.settings.remember(&path);
        crate::home::note(&path);
        self.save_settings();
        if left_out == 0 {
            self.toast(trf("Saved {}", &[&name]));
        } else {
            self.toast(trf(
                "Saved {}; {} things KiCad's format cannot hold were left out",
                &[&name, &left_out.to_string()],
            ));
        }
        match self.after_save.take() {
            Some(Pending::Close(close)) if close == id => self.close_id(id),
            _ => {}
        }
    }

    /// Close circuit `id` without asking.
    fn close_id(&mut self, id: u64) {
        if let Some(i) = self.ws.docs().iter().position(|d| d.id == id) {
            self.ws.close(i);
            if self.ws.docs().is_empty() {
                self.home = true;
            }
        }
    }

    /// Close circuit `id`, asking first when it has changes the file does not.
    pub fn request_close(&mut self, id: u64) {
        let dirty = self
            .ws
            .docs()
            .iter()
            .find(|d| d.id == id)
            .is_some_and(|d| d.dirty());
        if dirty {
            self.overlay = Overlay::Unsaved(Pending::Close(id));
        } else {
            self.close_id(id);
        }
    }

    /// Quit, asking first when something would be lost.
    fn request_quit(&mut self) {
        if self.ws.docs().iter().any(|d| d.dirty()) {
            self.overlay = Overlay::Unsaved(Pending::Quit);
        } else {
            self.quit_now();
        }
    }

    fn quit_now(&mut self) {
        self.quitting = true;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// The answer "save" to the question about closing one circuit.
    pub fn save_then_close(&mut self, id: u64) {
        self.after_save = Some(Pending::Close(id));
        self.save_doc(id, false);
    }

    /// The answer "discard" to the question about unsaved changes.
    pub fn discard(&mut self, pending: Pending) {
        match pending {
            Pending::Close(id) => self.close_id(id),
            Pending::Quit => self.quit_now(),
        }
    }

    fn poll(&mut self) {
        if self.ws.poll() {
            self.ctx.request_repaint();
        }
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Picked(path) => {
                    self.dialog_open = false;
                    if let Some(path) = path {
                        self.load(path, Target::New);
                    }
                }
                Msg::Loaded {
                    path,
                    target,
                    result,
                } => {
                    self.loading = self.loading.saturating_sub(1);
                    self.loaded(path, target, *result);
                }
                Msg::SavePicked { id, path } => {
                    self.dialog_open = false;
                    match path {
                        Some(path) => self.write(id, path),
                        None => self.after_save = None,
                    }
                }
                Msg::Saved {
                    id,
                    path,
                    rev,
                    left_out,
                    result,
                } => self.saved(id, path, rev, left_out, result),
                Msg::ExportFolder { id, folder } => {
                    self.dialog_open = false;
                    if let Some(folder) = folder {
                        self.export_manufacturing(id, folder);
                    }
                }
                Msg::Exported { id, result } => match result {
                    Ok((folder, count, notes)) => {
                        let (count, folder) = (count.to_string(), document::file_name(&folder));
                        self.toast(if notes.is_empty() {
                            trf("{} files written to {}", &[&count, &folder])
                        } else {
                            trf(
                                "{} files written to {}; {} notices to read in the board panel",
                                &[&count, &folder, &notes.len().to_string()],
                            )
                        });
                        if let Some(doc) = self.ws.docs_mut().iter_mut().find(|d| d.id == id) {
                            doc.export_notes = notes;
                        }
                    }
                    Err(e) => self.toast(trf("Could not export: {}", &[&e])),
                },
                Msg::ZonesFilled { id, rev, result } => {
                    let said = self
                        .ws
                        .docs_mut()
                        .iter_mut()
                        .find(|d| d.id == id)
                        .map(|d| d.fill_done(rev, *result));
                    match said {
                        Some(Ok(FillOutcome::Filled)) => self.toast(tr("Pours filled.")),
                        Some(Ok(FillOutcome::Unchanged)) => {
                            self.toast(tr("The pours were already filled."));
                        }
                        Some(Err(message)) if !message.is_empty() => self.toast(message),
                        Some(Ok(FillOutcome::Quiet) | Err(_)) | None => {}
                    }
                }
                Msg::WalkFound { id, key, result } => {
                    if let Some(doc) = self.ws.docs_mut().iter_mut().find(|d| d.id == id) {
                        doc.walk_done(key, result);
                    }
                }
                Msg::BoardChecked { id, rev, report } => {
                    if let Some(doc) = self.ws.docs_mut().iter_mut().find(|d| d.id == id) {
                        doc.drc_done(rev, report);
                    }
                }
            }
        }
    }

    fn loaded(&mut self, path: PathBuf, target: Target, result: Result<Circuit, String>) {
        let name = document::file_name(&path);
        let circuit = match result {
            Ok(c) => c,
            Err(message) => {
                self.settings.recent.retain(|p| p != &path);
                self.save_settings();
                self.toast(trf("Could not open {}: {}", &[&name, &message]));
                return;
            }
        };
        match target {
            Target::New => {
                self.ws.open(circuit);
                self.settings.remember(&path);
                crate::home::note(&path);
                self.save_settings();
                self.opened();
            }
            Target::Reload(id) => {
                let Some(index) = self.ws.docs().iter().position(|d| d.id == id) else {
                    return;
                };
                self.ws.replace(index, circuit);
                self.toast(trf("Reloaded {}", &[&name]));
                if self.settings.auto_run && self.ws.active_index() == Some(index) {
                    let _ = self.ws.run(Which::All);
                }
            }
        }
    }

    // --- Commands -----------------------------------------------------------------------------

    fn run_analyses(&mut self, which: Which) {
        if self.settings.open_results_on_run {
            self.settings.show_results = true;
            self.settings.show_properties = false;
        }
        self.ws.bottom = Bottom::Simulation;
        match self.ws.run(which) {
            Ok(_) => {}
            Err(RunError::NoCircuit) => self.toast(tr("There is no circuit to simulate.")),
            Err(RunError::NoAnalyses) => {
                self.toast(tr(
                    "This circuit asks for no analysis (.op, .dc, .ac or .tran).",
                ));
            }
            Err(RunError::Blocked(reason)) => {
                self.toast(trf("This circuit cannot be simulated: {}", &[&reason]));
            }
            Err(RunError::WorkerLost) => {
                self.toast(tr("The simulation engine stopped. Restart Circuito."));
            }
        }
    }

    /// The shown circuit, when it is one that can be drawn on.
    fn editable(&mut self) -> Option<&mut circuito_app::workspace::Open> {
        if self.ws.tab() != Tab::Schematic {
            return None;
        }
        self.ws.active_mut().filter(|d| d.editable())
    }

    /// A command that means something else on a board. Returns whether it was handled.
    /// Open the design rules of the board shown for editing.
    fn open_design_rules(&mut self) {
        let rules = self
            .ws
            .active()
            .and_then(|d| d.circuit.board.as_deref())
            .map(circuito_pcb::board::Board::design_rules);
        match rules {
            Some(r) => self.overlay = Overlay::DesignRules(Box::new(r)),
            None => self.toast(tr("The design rules belong to a board.")),
        }
    }

    fn board_command(&mut self, cmd: Cmd) -> bool {
        if self.ws.tab() != Tab::Board {
            return false;
        }
        let Some(doc) = self.ws.active_mut().filter(|d| d.is_board()) else {
            return false;
        };
        let mut say: Option<String> = None;
        match cmd {
            Cmd::Undo => {
                if doc.undo_board().is_none() {
                    say = Some(tr("Nothing to undo.").to_owned());
                }
            }
            Cmd::Redo => {
                if doc.redo_board().is_none() {
                    say = Some(tr("Nothing to redo.").to_owned());
                }
            }
            Cmd::Delete => {
                if let Err(e) = doc.delete_picked() {
                    say = Some(e);
                }
            }
            Cmd::RotateRight | Cmd::RotateLeft => {
                if let Err(e) = doc.rotate_picked(cmd == Cmd::RotateLeft) {
                    say = Some(e);
                }
            }
            Cmd::ToolSelect => doc.set_board_tool(BoardTool::Select),
            Cmd::ToolRoute => doc.set_board_tool(BoardTool::Route),
            Cmd::ToolPlace => {
                doc.set_board_tool(BoardTool::Place);
                doc.pcb.panel = circuito_app::pcbview::Panel::Parts;
            }
            Cmd::RouteVia => match doc.route_via() {
                Ok(layer) => say = Some(trf("Going on on {}", &[&layer.name()])),
                Err(e) => say = Some(e),
            },
            Cmd::RouteFlip => doc.flip_route(),
            Cmd::RouteWalkAngle => {
                say = Some(if doc.toggle_walk_angle() {
                    tr("Walkaround now goes at any angle.").to_owned()
                } else {
                    tr("Walkaround goes at 0, 45 and 90 degrees.").to_owned()
                });
            }
            Cmd::RouteShove => {
                say = Some(if doc.toggle_shove() {
                    tr("Tracks of other nets in the way are moved aside when there is no other way.")
                        .to_owned()
                } else {
                    tr("Tracks of other nets stay where they are.").to_owned()
                });
            }
            Cmd::RouteWalk => {
                say = Some(if doc.toggle_walk() {
                    tr("Tracks now go round the copper in the way.").to_owned()
                } else {
                    tr("Tracks go with the elbow again.").to_owned()
                });
            }
            // The schematic's own editing has no meaning on a board.
            Cmd::Cut
            | Cmd::Copy
            | Cmd::Paste
            | Cmd::Duplicate
            | Cmd::SelectAll
            | Cmd::MirrorHorizontal
            | Cmd::MirrorVertical
            | Cmd::ToolWire
            | Cmd::ToolLabel
            | Cmd::ToolPower
            | Cmd::ToolNoConnect
            | Cmd::ToolProbe => {}
            _ => return false,
        }
        if let Some(text) = say {
            self.toast(text);
        }
        true
    }

    /// Carry out a change a board panel asked for; a refusal is said in a toast.
    pub fn apply_board(&mut self, action: circuito_app::boardedit::BoardAction) {
        let result = self.ws.active_mut().map(|d| d.apply_board(action));
        if let Some(Err(message)) = result {
            self.toast(message);
        }
    }

    /// Carry out a change from the properties panel; a refusal is said in a toast.
    pub fn apply(&mut self, action: circuito_app::editing::Action) {
        let result = self.ws.active_mut().map(|d| d.apply(action));
        if let Some(Err(message)) = result {
            self.toast(message);
        }
    }

    /// Choose what a click on the drawing does.
    pub fn use_tool(&mut self, tool: Tool) {
        if self.ws.active().is_some_and(|d| d.editable()) {
            self.ws.tab = Tab::Schematic;
            self.home = false;
            self.ws.tool = tool;
        }
    }

    fn zoom(&mut self, factor: f32) {
        if let Some(doc) = self.ws.active_mut() {
            doc.view = doc.view.zoomed_at(factor, (1.0, 1.0), (2.0, 2.0));
        }
    }

    fn show_results(&mut self, bottom: Bottom) {
        self.settings.show_results = true;
        self.settings.show_properties = false;
        if bottom == Bottom::Rules {
            self.ws.wide = false;
        }
        self.ws.bottom = bottom;
        self.save_settings();
    }

    fn toggle(&mut self, pick: fn(&mut Settings) -> &mut bool) {
        let flag = pick(&mut self.settings);
        *flag = !*flag;
        self.save_settings();
    }

    /// Whether something was copied to paste.
    pub fn can_paste(&self) -> bool {
        !self.clip.is_empty()
    }

    /// Add the analysis `cmd` names with usual values, and leave it chosen: it runs with the
    /// drawing, and its line in the properties changes it.
    fn add_analysis(&mut self, cmd: Cmd) {
        let Some(doc) = self.editable() else {
            return;
        };
        let added = doc.usual_analysis(cmd).and_then(|line| {
            // Asking twice for the same analysis shows the one there is.
            if let Some(i) = doc
                .analysis_lines()
                .iter()
                .position(|l| l.eq_ignore_ascii_case(&line))
            {
                return Ok(i);
            }
            doc.apply(circuito_app::editing::Action::Analysis(None, line))?;
            doc.refresh();
            Ok(doc.runs.len().saturating_sub(1))
        });
        match added {
            Ok(index) => {
                self.ws.choose_analysis(index);
                self.show_results(Bottom::Simulation);
            }
            Err(message) => self.toast(message),
        }
    }

    /// Run the analysis of `kind`, asking the circuit for it first when it has none.
    fn solve(&mut self, add: Cmd, kind: circuito_sim::Kind) {
        let place = |app: &App| {
            app.ws.active().and_then(|d| {
                let all = d.circuit.analyses();
                let of = |a: &circuito_core::netlist::Analysis| result_kind(a) == kind;
                // The chosen one first: a circuit can ask for two of the same.
                if all.get(d.analysis).is_some_and(of) {
                    return Some(d.analysis);
                }
                all.iter().position(of)
            })
        };
        if place(self).is_none() {
            self.add_analysis(add);
        }
        if let Some(i) = place(self) {
            self.ws.choose_analysis(i);
            self.run_analyses(Which::Chosen);
        }
    }

    /// Show the workspace `tab`: the open document when it has one, else the last one opened that
    /// does, else what Home offers to start one.
    fn show_workspace(&mut self, tab: Tab) {
        let has = |d: &circuito_app::workspace::Open| match tab {
            Tab::Schematic => d.circuit.schematic.is_some(),
            Tab::Board => d.is_board(),
            Tab::Netlist => !d.is_board(),
        };
        let found = if self.ws.active().is_some_and(has) {
            self.ws.active_index()
        } else {
            self.ws.docs().iter().rposition(has)
        };
        match found {
            Some(i) => {
                if self.ws.active_index() != Some(i) {
                    self.ws.activate(i);
                    self.ws.show_opened();
                }
                self.ws.tab = tab;
                self.home = false;
            }
            None => {
                self.home_page = Some(match tab {
                    Tab::Schematic => Module::Schematic,
                    Tab::Board => Module::Board,
                    Tab::Netlist => Module::Spice,
                });
                self.home = true;
            }
        }
    }

    pub fn run(&mut self, cmd: Cmd) {
        if self.board_command(cmd) {
            return;
        }
        match cmd {
            Cmd::Open => self.pick_open(),
            Cmd::ExportManufacturing => self.pick_export_folder(),
            Cmd::Reload => {
                let target = self
                    .ws
                    .active()
                    .and_then(|d| d.circuit.path.clone().map(|p| (d.id, p)));
                match target {
                    Some((id, path)) => self.load(path, Target::Reload(id)),
                    None => self.toast(tr(
                        "This circuit is not a file, so there is nothing to reload.",
                    )),
                }
            }
            Cmd::CloseDocument => {
                if let Some(id) = self.ws.active().map(|d| d.id) {
                    self.request_close(id);
                }
            }
            Cmd::New => {
                self.ws.open(Circuit::blank());
                self.opened();
                self.ws.tab = Tab::Schematic;
            }
            Cmd::Save | Cmd::SaveAs => {
                if let Some(id) = self.ws.active().map(|d| d.id) {
                    self.save_doc(id, cmd == Cmd::SaveAs);
                }
            }
            Cmd::Undo => {
                if let Some(doc) = self.editable() {
                    if doc.undo().is_none() {
                        self.toast(tr("Nothing to undo."));
                    }
                }
            }
            Cmd::Redo => {
                if let Some(doc) = self.editable() {
                    if doc.redo().is_none() {
                        self.toast(tr("Nothing to redo."));
                    }
                }
            }
            Cmd::Cut | Cmd::Copy => {
                if let Some(doc) = self.editable() {
                    let clip = doc.copy_selection();
                    if clip.is_empty() {
                        return;
                    }
                    if cmd == Cmd::Cut {
                        doc.delete_selection();
                    }
                    self.clip = clip;
                    // A cut pastes back in place the first time; a copy lands beside the original.
                    self.pasted = if cmd == Cmd::Cut { -1 } else { 0 };
                }
            }
            Cmd::Paste => {
                self.pasted += 1;
                let offset = PASTE_STEP * self.pasted;
                let clip = self.clip.clone();
                if let Some(doc) = self.editable() {
                    doc.paste(&clip, offset);
                }
            }
            Cmd::Duplicate => {
                if let Some(doc) = self.editable() {
                    doc.duplicate();
                }
            }
            Cmd::Delete => {
                if let Some(doc) = self.editable() {
                    doc.delete_selection();
                }
            }
            Cmd::SelectAll => {
                if let Some(doc) = self.editable() {
                    doc.select_all();
                }
            }
            Cmd::RotateRight | Cmd::RotateLeft => {
                // What is in the hand turns before anything on the drawing does.
                if matches!(self.ws.tool, Tool::Part(_) | Tool::Power(_)) {
                    self.ws.ghost = self.ws.ghost.turned(cmd == Cmd::RotateLeft);
                } else if let Some(doc) = self.editable() {
                    doc.rotate_selection(cmd == Cmd::RotateLeft);
                }
            }
            Cmd::MirrorHorizontal | Cmd::MirrorVertical => {
                if matches!(self.ws.tool, Tool::Part(_)) {
                    self.ws.ghost.mirror = !self.ws.ghost.mirror;
                } else if let Some(doc) = self.editable() {
                    doc.flip_selection(cmd == Cmd::MirrorHorizontal);
                }
            }
            Cmd::ToolSelect => self.use_tool(Tool::Select),
            Cmd::ToolWire => self.use_tool(Tool::Wire),
            Cmd::ToolLabel => self.use_tool(Tool::Label),
            Cmd::ToolPower => self.use_tool(Tool::Power("GND".to_owned())),
            Cmd::ToolNoConnect => self.use_tool(Tool::NoConnect),
            Cmd::ToolProbe => self.use_tool(Tool::Probe),
            Cmd::SolveOp => self.solve(Cmd::AddOp, circuito_sim::Kind::Op),
            Cmd::SolveAc => self.solve(Cmd::AddAc, circuito_sim::Kind::Ac),
            Cmd::SolveDc => self.solve(Cmd::AddDc, circuito_sim::Kind::Dc),
            // Only a board has tracks to route.
            Cmd::ToolRoute
            | Cmd::ToolPlace
            | Cmd::RouteVia
            | Cmd::RouteFlip
            | Cmd::RouteWalk
            | Cmd::RouteWalkAngle
            | Cmd::RouteShove => {}
            Cmd::DesignRules => self.open_design_rules(),
            Cmd::ToggleScript => {
                let on = !(self.settings.show_script && self.settings.show_navigator);
                self.settings.show_script = on;
                self.settings.show_navigator |= on;
                self.save_settings();
            }
            Cmd::Home => self.home = true,
            Cmd::FitView => {
                if let Some(doc) = self.ws.active_mut() {
                    doc.fit_pending = true;
                }
            }
            Cmd::ZoomIn => self.zoom(1.25),
            Cmd::ZoomOut => self.zoom(0.8),
            Cmd::ToggleGrid => self.toggle(|s| &mut s.show_grid),
            Cmd::ShowSchematic => self.show_workspace(Tab::Schematic),
            Cmd::ShowBoard => self.show_workspace(Tab::Board),
            Cmd::ShowNetlist => self.show_workspace(Tab::Netlist),
            Cmd::ToggleNavigator => self.toggle(|s| &mut s.show_navigator),
            Cmd::ToggleProperties => {
                self.ws.wide = false;
                self.toggle(|s| &mut s.show_properties);
            }
            Cmd::ToggleAssistant => self.toggle_assistant(),
            Cmd::ToggleBottomPanel => {
                // The properties are in the same place: asking for the instruments puts them away.
                if self.settings.show_properties || self.ws.wide {
                    self.settings.show_properties = false;
                    self.ws.wide = false;
                    self.settings.show_results = true;
                    self.save_settings();
                } else {
                    self.toggle(|s| &mut s.show_results);
                }
            }
            Cmd::ShowProblems => self.show_results(Bottom::Rules),
            Cmd::ShowSimulation => self.show_results(Bottom::Simulation),
            Cmd::Run => self.run_analyses(Which::Chosen),
            Cmd::RunAll => self.run_analyses(Which::All),
            Cmd::Stop => self.ws.stop(),
            Cmd::AddOp | Cmd::AddDc | Cmd::AddAc | Cmd::AddTran => self.add_analysis(cmd),
            Cmd::NextProblem | Cmd::PreviousProblem => {
                self.home = false;
                self.show_results(Bottom::Rules);
                self.ws.step_finding(cmd == Cmd::NextProblem);
            }
            Cmd::NextDocument => {
                self.ws.step(true);
                self.home = false;
            }
            Cmd::PreviousDocument => {
                self.ws.step(false);
                self.home = false;
            }
            Cmd::CommandSearch => self.overlay = Overlay::Search(String::new()),
            Cmd::Preferences => self.overlay = Overlay::Preferences,
            Cmd::KeyboardShortcuts => self.overlay = Overlay::Shortcuts(String::new()),
            Cmd::CheckForUpdates => self.updates.start(true),
            Cmd::About => self.overlay = Overlay::About,
            Cmd::Quit => self.request_quit(),
        }
    }

    /// Runs the commands whose shortcut was pressed this frame.
    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.overlay != Overlay::None {
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        // Most specific first: egui matches a shortcut even when Shift or Alt are also held.
        let mut table: Vec<(Cmd, egui::KeyboardShortcut)> = Cmd::ALL
            .iter()
            .filter(|c| !(typing && (c.is_plain_key() || c.is_text_edit_key())))
            .filter_map(|c| c.shortcut().map(|s| (*c, s)))
            .collect();
        table.sort_by_key(|(_, s)| {
            std::cmp::Reverse(u8::from(s.modifiers.shift) + u8::from(s.modifiers.alt))
        });
        let mut commands = Vec::new();
        ctx.input_mut(|i| {
            for (cmd, s) in &table {
                if i.consume_shortcut(s) {
                    commands.push(*cmd);
                }
            }
        });
        // Backspace deletes like Delete, except in a text field.
        if !typing && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace))
        {
            commands.push(Cmd::Delete);
        }
        for cmd in commands {
            self.run(cmd);
        }
    }

    /// Keeping the circuit, its text form and its results in step with each other.
    fn sync(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let holding = ctx.input(|i| i.pointer.any_down());
        let auto_run = self.settings.auto_run;
        if !holding {
            self.check_boards(ctx);
            self.fill_boards(ctx);
        }
        self.walk_boards(ctx);
        let Some(doc) = self.ws.active_mut() else {
            return;
        };
        let mut again = false;
        if doc.script.typed_at.is_some() {
            if doc.script_settle(now, false) {
                again = true;
            } else if doc.script.typed_at.is_some() {
                ctx.request_repaint_after(Duration::from_millis(120));
            }
        }
        if doc.refresh() {
            again = true;
        }
        doc.follow_probes();
        let run = auto_run && doc.run_pending && !holding && doc.script.typed_at.is_none();
        if run {
            doc.run_pending = false;
        }
        if run {
            // A circuit that cannot run says why in the simulation panel; nothing to announce.
            let _ = self.ws.run(Which::All);
            again = true;
        }
        if again {
            ctx.request_repaint();
        }
    }

    /// Start the rules check of each board that changed, on a thread of its own: one at a time
    /// per board, and the answer counts only if the board has not changed again since.
    fn check_boards(&mut self, ctx: &egui::Context) {
        for doc in self.ws.docs_mut() {
            let Some((board, rev)) = doc.drc_wanted() else {
                continue;
            };
            let (tx, id, wake) = (self.tx.clone(), doc.id, ctx.clone());
            let spawned = std::thread::Builder::new()
                .name("board-check".into())
                .spawn(move || {
                    let (report, _) = document::check_board(&board);
                    let _ = tx.send(Msg::BoardChecked { id, rev, report });
                    wake.request_repaint();
                });
            if spawned.is_err() {
                doc.drc_done(rev, None);
            }
        }
    }

    /// Start the walkaround search the pointer asks for on each board, on a thread of its own.
    fn walk_boards(&mut self, ctx: &egui::Context) {
        for doc in self.ws.docs_mut() {
            let Some((board, key)) = doc.walk_wanted() else {
                continue;
            };
            let (tx, id, wake) = (self.tx.clone(), doc.id, ctx.clone());
            let spawned = std::thread::Builder::new()
                .name("walkaround".into())
                .spawn(move || {
                    let result = circuito_app::boardedit::walk_route(&board, &key);
                    let _ = tx.send(Msg::WalkFound { id, key, result });
                    wake.request_repaint();
                });
            if spawned.is_err() {
                doc.walk_done(key, Err(tr("Could not start the search.").to_owned()));
            }
        }
    }

    /// Start filling the pours of the boards that were asked to, each on a thread of its own.
    fn fill_boards(&mut self, ctx: &egui::Context) {
        let auto = self.settings.auto_fill;
        let mut failed = false;
        for doc in self.ws.docs_mut() {
            let Some((board, rev)) = doc.fill_wanted(auto) else {
                continue;
            };
            let (tx, id, wake) = (self.tx.clone(), doc.id, ctx.clone());
            let spawned = std::thread::Builder::new()
                .name("zone-fill".into())
                .spawn(move || {
                    let result = circuito_app::boardedit::fill_board(&board);
                    let _ = tx.send(Msg::ZonesFilled {
                        id,
                        rev,
                        result: Box::new(result),
                    });
                    wake.request_repaint();
                });
            if spawned.is_err() {
                let _ = doc.fill_done(rev, Err(String::new()));
                failed = true;
            }
        }
        if failed {
            self.toast(tr("Could not start filling the pours."));
        }
    }

    /// Circuits dropped on the window open.
    /// Opens what the file manager handed over since the last frame, each in its own tab, and
    /// brings the window forward.
    fn open_from_file_manager(&mut self, ctx: &egui::Context) {
        let files = self.opener.take_files();
        if files.is_empty() {
            return;
        }
        // Focus alone is ignored while the window is minimized.
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        for path in files {
            self.load(path, Target::New);
        }
    }

    fn dropped(&mut self, ctx: &egui::Context) {
        let files: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        for path in files {
            self.load(path, Target::New);
        }
    }
}

/// How far each further paste lands from the one before, in grid units.
const PASTE_STEP: i32 = 4;

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.apply_appearance(&ctx);
        self.updates.tick(&ctx);
        self.poll();

        let decorated = !self.ndl_controls();
        if self.decorated != Some(decorated) {
            if self.decorated.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(decorated));
            }
            self.decorated = Some(decorated);
        }

        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && self.ws.docs().iter().any(|d| d.dirty())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.overlay = Overlay::Unsaved(Pending::Quit);
        }

        self.dropped(&ctx);
        self.open_from_file_manager(&ctx);
        self.shortcuts(&ctx);
        self.sync(&ctx);
        self.assistant_tick(&ctx);
        ui::show(ui, self);
        let idle = !self.ws.docs().iter().any(|d| d.dirty());
        self.updates.show(&ctx, idle);

        #[cfg(target_os = "linux")]
        if let Some(menu) = &self.menu {
            for id in menu.take() {
                if let Some(cmd) = Cmd::from_id(&id) {
                    self.run(cmd);
                }
            }
        }

        let now = ctx.input(|i| i.time);
        self.toasts.retain(|t| t.until > now);
        if !self.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        // A running analysis moves its progress bar.
        if self.ws.busy() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.window_fill.to_normalized_gamma_f32()
    }
}
