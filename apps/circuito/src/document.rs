// SPDX-License-Identifier: MIT OR Apache-2.0
//! A circuit the person opened: a `.cir` schematic or a SPICE deck, with what the engines say
//! about it (the extracted netlist, the electrical rules check, the analyses it asks for).
//!
//! Everything here is plain data and runs without a window. Reading a file is bounded, and a
//! file that is not valid is an error with a message, never a panic.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use circuito_core::netlist::{Analysis, Netlist, Sweep};
use circuito_core::schematic::builder::{Builder, PartId};
use circuito_core::schematic::{
    Junction, LabelScope, PinRef, Point, Rotation, Schematic, MAX_FILE_BYTES,
};
use circuito_erc::{ErcReport, ExtractIssue, Extraction};
use circuito_pcb::board::Board;
use circuito_pcb::drc::{self, CapabilityProfile, DrcReport};

use crate::i18n::tr;
use crate::pcbview::Scene;

/// The extensions of a schematic: the one Circuito saves with, then the older one. `.cir` is
/// also a SPICE deck's extension, so the content tells the two apart ([`is_schematic_file`]).
pub const SCHEMATIC_EXTENSIONS: [&str; 2] = [SCHEMATIC_EXTENSION, OLDER_SCHEMATIC_EXTENSION];
/// The extension Circuito saves a schematic with.
pub const SCHEMATIC_EXTENSION: &str = "cir";
/// The extension schematics were saved with before; they still open.
pub const OLDER_SCHEMATIC_EXTENSION: &str = "circuito";
/// The extension of a circuit written in Circuito's text form.
pub const SCRIPT_EXTENSIONS: [&str; 1] = ["circ"];
/// The extension of a KiCad schematic, which Circuito reads but does not write.
pub const KICAD_EXTENSIONS: [&str; 1] = ["kicad_sch"];
/// The extension of a board in Circuito's own format.
pub const BOARD_EXTENSIONS: [&str; 1] = ["circuito-pcb"];
/// The extension of a KiCad board: Circuito reads it, and writes it too (experimental).
pub const KICAD_BOARD_EXTENSIONS: [&str; 1] = ["kicad_pcb"];
/// The extensions of a SPICE deck.
pub const SPICE_EXTENSIONS: [&str; 5] = ["cir", "sp", "spice", "net", "ckt"];
/// The most lines of a netlist the Netlist tab keeps (a longer one is cut, and says so).
pub const MAX_NETLIST_LINES: usize = 100_000;
/// How much of a `.cir` file is read to tell a schematic from a deck.
const SNIFF_BYTES: u64 = 4096;

/// What the file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A drawn schematic: it has a canvas, a rules check and a netlist extracted from it.
    Schematic,
    /// A SPICE deck: only its netlist.
    Spice,
    /// A printed circuit board: copper, silkscreen and a design rules check.
    Board,
}

/// The kinds of work Circuito has a screen for: each has its own start page and its own files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Module {
    /// Schematic capture, with the rules check and the simulation.
    Schematic,
    /// Board layout and the design rules check.
    Board,
    /// A SPICE deck, read and simulated as written.
    Spice,
}

impl Module {
    pub const ALL: [Module; 3] = [Module::Schematic, Module::Board, Module::Spice];

    /// The module a file belongs to, from its extension (a schematic when it has none of ours).
    pub fn of_path(path: &Path) -> Module {
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if BOARD_EXTENSIONS.contains(&extension.as_str())
            || KICAD_BOARD_EXTENSIONS.contains(&extension.as_str())
        {
            Module::Board
        } else if SPICE_EXTENSIONS.contains(&extension.as_str()) && !is_schematic_file(path) {
            Module::Spice
        } else {
            Module::Schematic
        }
    }

    /// The English name (translated where it is drawn).
    pub fn label(self) -> &'static str {
        match self {
            Module::Schematic => "Schematic",
            Module::Board => "Board",
            Module::Spice => "Netlist",
        }
    }

    /// One line on what the module is for.
    pub fn detail(self) -> &'static str {
        match self {
            Module::Schematic => "Draw, check and simulate",
            Module::Board => "Parts and tracks",
            Module::Spice => "Read and run a netlist",
        }
    }

    /// The same in a sentence, for its page.
    pub fn about(self) -> &'static str {
        match self {
            Module::Schematic => "Draw a circuit, check it and see what it does as you change it.",
            Module::Board => "Place the parts, route the tracks and export what the factory needs.",
            Module::Spice => "Reads SPICE netlists from other programs and runs what they ask for.",
        }
    }

    /// The icon of the shared set that stands for it.
    pub fn icon(self) -> &'static str {
        match self {
            Module::Schematic => "module-schematic",
            Module::Board => "module-board",
            Module::Spice => "module-spice",
        }
    }
}

/// The circuits that come with the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sample {
    Amplifier,
    RcLowPass,
    SeriesRlc,
    Divider,
}

impl Sample {
    pub const ALL: [Sample; 4] = [
        Sample::Amplifier,
        Sample::RcLowPass,
        Sample::SeriesRlc,
        Sample::Divider,
    ];

    /// The English name (translated where it is drawn).
    pub fn label(self) -> &'static str {
        match self {
            Sample::Amplifier => "Common emitter",
            Sample::RcLowPass => "RC low-pass filter",
            Sample::SeriesRlc => "Series RLC resonator",
            Sample::Divider => "Resistor divider",
        }
    }

    /// One line on what it shows.
    pub fn detail(self) -> &'static str {
        match self {
            Sample::Amplifier => "Gain and phase",
            Sample::RcLowPass => "Frequency and step",
            Sample::SeriesRlc => "A resonance at 5 kHz",
            Sample::Divider => "Operating point and sweep",
        }
    }

    /// The schematic.
    pub fn schematic(self) -> Schematic {
        match self {
            Sample::Amplifier => amplifier(),
            Sample::RcLowPass => rc_low_pass(),
            Sample::SeriesRlc => series_rlc(),
            Sample::Divider => divider(),
        }
    }
}

/// A circuit, read and checked.
#[derive(Clone, Debug)]
pub struct Circuit {
    /// The file it came from (`None` for a sample).
    pub path: Option<PathBuf>,
    pub sample: Option<Sample>,
    pub kind: Kind,
    /// The title the file gives itself.
    pub title: String,
    pub schematic: Option<Schematic>,
    pub extraction: Option<Arc<Extraction>>,
    /// What simulation runs on. Absent only when a schematic could not be extracted at all.
    pub netlist: Option<Arc<Netlist>>,
    /// The netlist as SPICE text, one entry per line (cut at [`MAX_NETLIST_LINES`]).
    pub netlist_lines: Vec<String>,
    pub netlist_cut: bool,
    /// The electrical rules check (schematics only).
    pub report: Option<ErcReport>,
    /// Why a simulation cannot run, when it cannot. In the engines' words.
    pub blocked: Option<String>,
    /// What the reader said on the way (SPICE decks, imports), in the engines' words.
    pub warnings: Vec<String>,
    /// The board (boards only).
    pub board: Option<Arc<Board>>,
    /// The board as it is drawn (boards only).
    pub scene: Option<Arc<Scene>>,
    /// The design rules check of the board (boards only).
    pub drc: Option<Arc<DrcReport>>,
    /// The build of the schematic that the netlist, the rules check and the simulation are made
    /// from (`None`: the schematic as drawn).
    pub variant: Option<String>,
    /// Changes of that variant that matched no part of the schematic.
    pub variant_notes: Vec<String>,
}

impl Circuit {
    /// The name on the tab: the file's name, the sample's, or the title of one not saved yet.
    pub fn name(&self) -> String {
        if let Some(path) = &self.path {
            return file_name(path);
        }
        match self.sample {
            Some(s) => tr(s.label()).to_owned(),
            None if !self.title.trim().is_empty() => self.title.clone(),
            None => tr("Untitled").to_owned(),
        }
    }

    /// The analyses the circuit asks for, in order.
    pub fn analyses(&self) -> &[Analysis] {
        self.netlist.as_deref().map_or(&[], |n| &n.analyses)
    }

    /// Read a file: a schematic by its extension or its first character, otherwise a deck.
    ///
    /// # Errors
    /// The file cannot be read, is not text, or is not a valid schematic or deck.
    pub fn open(path: &Path) -> Result<Circuit, String> {
        let (extension, text) = read_text(path)?;
        if is_board(&extension) {
            Circuit::open_board(path, &text, &extension)
        } else if KICAD_EXTENSIONS.contains(&extension.as_str()) {
            Circuit::from_kicad(path, &text)
        } else {
            Circuit::from_text(Some(path), &text)
        }
    }

    /// Read a board: a `.circuito-pcb` file, or a KiCad `.kicad_pcb` (which has no path of its
    /// own afterwards, so saving never overwrites it).
    ///
    /// # Errors
    /// The text is not a valid board.
    fn open_board(path: &Path, text: &str, extension: &str) -> Result<Circuit, String> {
        if KICAD_BOARD_EXTENSIONS.contains(&extension) {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("KiCad board");
            let imported = circuito_kicad::pcb::import(text, name).map_err(|e| e.to_string())?;
            let mut circuit = Circuit::from_board(imported.board);
            circuit.warnings = imported.warnings;
            Ok(circuit)
        } else {
            let board = Board::from_json(text).map_err(|e| e.to_string())?;
            let mut circuit = Circuit::from_board(board);
            circuit.path = Some(path.to_path_buf());
            Ok(circuit)
        }
    }

    /// The board that ships with the app, to look at without a file.
    ///
    /// # Errors
    /// Never in a build that passes its tests: the text is checked by one.
    pub fn sample_board() -> Result<Circuit, String> {
        const TEXT: &str = include_str!("../../../examples/sample-board.circuito-pcb");
        let board = Board::from_json(TEXT).map_err(|e| e.to_string())?;
        Ok(Circuit::from_board(board))
    }

    /// An empty two-layer board to start laying out.
    ///
    /// # Errors
    /// Never while the layer count is valid; the engine's message otherwise.
    pub fn blank_board() -> Result<Circuit, String> {
        let board = Board::new("New board", 2).map_err(|e| e.to_string())?;
        Ok(Circuit::from_board(board))
    }

    /// The SPICE deck that ships with the app, to read and simulate without a file.
    ///
    /// # Errors
    /// Never in a build that passes its tests: the text is checked by one.
    pub fn sample_deck() -> Result<Circuit, String> {
        const TEXT: &str = include_str!("../../../examples/rc-lowpass.cir");
        Circuit::from_text(None, TEXT)
    }

    /// A board: what it draws and what the design rules check finds.
    pub fn from_board(board: Board) -> Circuit {
        let (report, mut warnings) = check_board(&board);
        let scene = Scene::build(&board);
        warnings.extend(scene.notes.iter().cloned());
        Circuit {
            path: None,
            sample: None,
            kind: Kind::Board,
            title: board.name.clone(),
            schematic: None,
            extraction: None,
            netlist: None,
            netlist_lines: Vec::new(),
            netlist_cut: false,
            report: None,
            blocked: None,
            warnings,
            board: Some(Arc::new(board)),
            scene: Some(Arc::new(scene)),
            drc: report.map(Arc::new),
            variant: None,
            variant_notes: Vec::new(),
        }
    }

    /// Show `board` instead of the one held (an edit, an undo): the drawing is built again at
    /// once; the rules check is made by whoever calls [`check_board`] and hands it back.
    pub fn replace_board(&mut self, board: Arc<Board>) {
        let scene = Scene::build(&board);
        self.title.clone_from(&board.name);
        self.scene = Some(Arc::new(scene));
        self.board = Some(board);
    }

    /// Read a KiCad schematic. Sub-sheets are read from the folder of `path`. The result has no
    /// path of its own, so saving asks for a name instead of overwriting the KiCad file, and what
    /// the import could not carry over is listed as notices.
    ///
    /// # Errors
    /// The text is not a KiCad schematic.
    pub fn from_kicad(path: &Path, text: &str) -> Result<Circuit, String> {
        let imported = import_kicad(path, text)?;
        let mut circuit = Circuit::from_schematic(imported.schematic);
        circuit.warnings = imported.warnings;
        Ok(circuit)
    }

    /// Read `text` as a schematic or a SPICE deck.
    ///
    /// # Errors
    /// The text is not valid.
    pub fn from_text(path: Option<&Path>, text: &str) -> Result<Circuit, String> {
        let by_extension = path
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        let script = by_extension
            .as_deref()
            .is_some_and(|e| SCRIPT_EXTENSIONS.contains(&e));
        let schematic = by_extension.as_deref() == Some(OLDER_SCHEMATIC_EXTENSION)
            || (!script && is_json(text));
        if script {
            let s = circuito_script::compile(text).map_err(|e| e.to_string())?;
            let mut circuit = Circuit::from_schematic(s);
            circuit.path = path.map(Path::to_path_buf);
            Ok(circuit)
        } else if schematic {
            let s = Schematic::from_json(text).map_err(|e| e.to_string())?;
            let mut circuit = Circuit::from_schematic(s);
            circuit.path = path.map(Path::to_path_buf);
            Ok(circuit)
        } else {
            let parsed = circuito_spice::parse(text).map_err(|e| e.to_string())?;
            let warnings = parsed
                .warnings
                .iter()
                .map(|w| {
                    if w.line == 0 {
                        w.message.clone()
                    } else {
                        format!("{}: {}", w.line, w.message)
                    }
                })
                .collect();
            let (netlist_lines, netlist_cut) = lines_of(text);
            Ok(Circuit {
                path: path.map(Path::to_path_buf),
                sample: None,
                kind: Kind::Spice,
                title: parsed.netlist.title.clone(),
                schematic: None,
                extraction: None,
                netlist: Some(Arc::new(parsed.netlist)),
                netlist_lines,
                netlist_cut,
                report: None,
                blocked: None,
                warnings,
                board: None,
                scene: None,
                drc: None,
                variant: None,
                variant_notes: Vec::new(),
            })
        }
    }

    /// A drawn schematic: its rules check and its extracted netlist.
    pub fn from_schematic(schematic: Schematic) -> Circuit {
        Circuit::from_schematic_as(schematic, None)
    }

    /// A drawn schematic as built in `variant` (`None`: as drawn). A name the schematic does not
    /// have is read as the drawing itself.
    pub fn from_schematic_as(schematic: Schematic, variant: Option<String>) -> Circuit {
        let variant = variant.filter(|v| schematic.variant(v).is_some());
        let (built, variant_notes) = match variant.as_deref().map(|v| schematic.with_variant(v)) {
            Some(Ok(applied)) => (Some(applied.schematic), applied.warnings),
            _ => (None, Vec::new()),
        };
        let shown = built.as_ref().unwrap_or(&schematic);
        let report = circuito_erc::check(shown);
        let (extraction, blocked, text) = match circuito_erc::extract(shown) {
            Ok(x) => {
                let blocked = blocked_by(&x.issues);
                let text =
                    circuito_spice::write(&x.netlist).unwrap_or_else(|_| x.netlist.to_string());
                (Some(Arc::new(x)), blocked, text)
            }
            Err(e) => (None, Some(e.to_string()), String::new()),
        };
        let (netlist_lines, netlist_cut) = lines_of(&text);
        Circuit {
            path: None,
            sample: None,
            kind: Kind::Schematic,
            title: schematic.title.clone(),
            netlist: extraction.as_ref().map(|x| Arc::new(x.netlist.clone())),
            extraction,
            schematic: Some(schematic),
            netlist_lines,
            netlist_cut,
            report: Some(report),
            blocked,
            warnings: Vec::new(),
            board: None,
            scene: None,
            drc: None,
            variant,
            variant_notes,
        }
    }

    /// A new, empty circuit that asks for an operating point.
    pub fn blank() -> Circuit {
        let mut s = Schematic::new("");
        s.analyses = vec![Analysis::Op];
        Circuit::from_schematic(s)
    }

    /// Whether the drawing can be edited (a SPICE deck has none).
    pub fn editable(&self) -> bool {
        self.schematic.is_some()
    }

    /// Work out again what the drawing says: the rules check, the netlist and what simulation
    /// needs. The file, the sample and what the reader said stay as they were.
    pub fn rederive(&mut self) {
        let Some(schematic) = self.schematic.take() else {
            return;
        };
        let (path, sample, warnings, variant) = (
            self.path.take(),
            self.sample.take(),
            std::mem::take(&mut self.warnings),
            self.variant.take(),
        );
        *self = Circuit::from_schematic_as(schematic, variant);
        self.path = path;
        self.sample = sample;
        self.warnings = warnings;
    }

    /// One of the circuits that come with the app.
    pub fn sample(sample: Sample) -> Circuit {
        let mut circuit = Circuit::from_schematic(sample.schematic());
        circuit.sample = Some(sample);
        circuit
    }

    /// The name of the net a pin is on (`part` and `pin` are indexes on `sheet`).
    pub fn net_of_pin(&self, sheet: usize, part: usize, pin: usize) -> Option<&str> {
        let x = self.extraction.as_deref()?;
        let key = PinRef { sheet, part, pin };
        let net = *x.resolution.pin_net.get(&key)?;
        x.net_names.get(net).map(String::as_str)
    }
}

/// The extension of `path` in lower case and its text, read up to the limit of its format.
fn is_json(text: &str) -> bool {
    text.trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with('{')
}

thread_local! {
    /// What [`is_schematic_file`] found: the start page asks on every frame.
    static SNIFFED: RefCell<HashMap<PathBuf, bool>> = RefCell::new(HashMap::new());
}

/// Whether the `.cir` or `.circuito` file at `path` holds a drawn schematic rather than a SPICE
/// deck: a schematic is a JSON object. A file that cannot be read counts as a deck for `.cir`.
pub fn is_schematic_file(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some(OLDER_SCHEMATIC_EXTENSION) => true,
        Some(SCHEMATIC_EXTENSION) => SNIFFED.with_borrow_mut(|seen| {
            *seen.entry(path.to_path_buf()).or_insert_with(|| {
                let mut head = Vec::new();
                let read = std::fs::File::open(path)
                    .and_then(|f| f.take(SNIFF_BYTES).read_to_end(&mut head));
                read.is_ok() && is_json(&String::from_utf8_lossy(&head))
            })
        }),
        _ => false,
    }
}

/// Look at `path` again: it was just opened or written.
pub fn forget_sniffed(path: &Path) {
    SNIFFED.with_borrow_mut(|seen| seen.remove(path));
}

fn read_text(path: &Path) -> Result<(String, String), String> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let limit = if is_board(&extension) {
        circuito_pcb::io::MAX_FILE_BYTES
    } else {
        MAX_FILE_BYTES
    };
    let mut buf = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut buf))
        .map_err(|e| e.to_string())?;
    if buf.len() > limit {
        return Err(format!("the file is larger than {limit} bytes"));
    }
    let text = String::from_utf8(buf).map_err(|_| "the file is not UTF-8 text".to_owned())?;
    Ok((extension, text))
}

fn is_board(extension: &str) -> bool {
    BOARD_EXTENSIONS.contains(&extension) || KICAD_BOARD_EXTENSIONS.contains(&extension)
}

fn import_kicad(path: &Path, text: &str) -> Result<circuito_kicad::sch::Import, String> {
    let dir = path.parent().map(Path::to_path_buf);
    let mut loader = |relative: &str| -> Result<String, String> {
        let dir = dir.as_ref().ok_or("the file has no folder")?;
        let mut buf = Vec::new();
        std::fs::File::open(dir.join(relative))
            .and_then(|f| f.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut buf))
            .map_err(|e| e.to_string())?;
        if buf.len() > MAX_FILE_BYTES {
            return Err(format!("larger than {MAX_FILE_BYTES} bytes"));
        }
        String::from_utf8(buf).map_err(|_| "not UTF-8 text".to_owned())
    };
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("KiCad schematic");
    circuito_kicad::sch::import_with(text, name, Some(&mut loader)).map_err(|e| e.to_string())
}

/// What a file draws, without the netlist and the checks [`Circuit::open`] makes: all a picture of
/// it needs.
#[derive(Clone, Debug)]
pub enum Drawing {
    Schematic(Box<Schematic>),
    Board(Box<Board>),
}

impl Drawing {
    /// Read the drawing in `path`.
    ///
    /// # Errors
    /// The file cannot be read, is not valid, or draws nothing (a SPICE deck is only text).
    pub fn read(path: &Path) -> Result<Drawing, String> {
        let (extension, text) = read_text(path)?;
        let has = |list: &[&str]| list.contains(&extension.as_str());
        if has(&KICAD_BOARD_EXTENSIONS) {
            let imported = circuito_kicad::pcb::import(&text, "").map_err(|e| e.to_string())?;
            Ok(Drawing::Board(Box::new(imported.board)))
        } else if has(&BOARD_EXTENSIONS) {
            let board = Board::from_json(&text).map_err(|e| e.to_string())?;
            Ok(Drawing::Board(Box::new(board)))
        } else if has(&KICAD_EXTENSIONS) {
            let imported = import_kicad(path, &text)?;
            Ok(Drawing::Schematic(Box::new(imported.schematic)))
        } else if has(&SCRIPT_EXTENSIONS) {
            let s = circuito_script::compile(&text).map_err(|e| e.to_string())?;
            Ok(Drawing::Schematic(Box::new(s)))
        } else if extension == OLDER_SCHEMATIC_EXTENSION
            || (extension == SCHEMATIC_EXTENSION && is_json(&text))
        {
            let s = Schematic::from_json(&text).map_err(|e| e.to_string())?;
            Ok(Drawing::Schematic(Box::new(s)))
        } else {
            Err("a SPICE deck has no drawing".to_owned())
        }
    }
}

fn blocked_by(issues: &[ExtractIssue]) -> Option<String> {
    let first = issues.first()?;
    Some(if issues.len() == 1 {
        first.message.clone()
    } else {
        format!("{} (+{})", first.message, issues.len() - 1)
    })
}

fn lines_of(text: &str) -> (Vec<String>, bool) {
    let mut lines: Vec<String> = text
        .lines()
        .take(MAX_NETLIST_LINES + 1)
        .map(str::to_owned)
        .collect();
    let cut = lines.len() > MAX_NETLIST_LINES;
    lines.truncate(MAX_NETLIST_LINES);
    (lines, cut)
}

/// A path's last component.
pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

// --- The samples --------------------------------------------------------------------------------

fn pt(b: &Builder, part: PartId, pin: &str) -> Point {
    // The pins of the library parts used below always exist; a missing one lands at the origin
    // and the rules check says so.
    b.pin(part, pin).unwrap_or(Point::new(0, 0))
}

fn amplifier() -> Schematic {
    let mut b = Builder::new("Common-emitter amplifier, gain close to -RC / RE");
    let v1 = b.place("V", "V1", "12", 0, 0);
    let vin = b.place("V", "Vin", "SIN(0 100m 1k) AC 1", 10, 7);
    let c1 = b.place("C", "C1", "10u", 17, 0);
    b.rotate(c1, Rotation::R90);
    let r1 = b.place("R", "R1", "47k", 24, -8);
    let r2 = b.place("R", "R2", "10k", 24, 7);
    let q1 = b.place("NPN", "Q1", "NPN", 34, 0);
    let rc = b.place("R", "RC", "2.2k", 37, -10);
    let re = b.place("R", "RE", "470", 37, 10);
    let p = Point::new;
    // The supply over the parts and the ground under them, each in runs from part to part.
    b.wire(&[pt(&b, v1, "1"), p(0, -14), p(24, -14)]);
    b.wire(&[p(24, -14), pt(&b, rc, "1")]);
    b.wire(&[p(24, -14), pt(&b, r1, "1")]);
    b.wire(&[pt(&b, v1, "2"), p(0, 14), p(10, 14)]);
    b.wire(&[p(10, 14), p(17, 14)]);
    b.wire(&[p(17, 14), p(24, 14)]);
    b.wire(&[p(24, 14), pt(&b, re, "2")]);
    b.wire(&[pt(&b, vin, "2"), p(10, 14)]);
    b.wire(&[pt(&b, r2, "2"), p(24, 14)]);
    // The signal, the base and the output.
    b.wire(&[pt(&b, vin, "1"), p(10, 0), pt(&b, c1, "1")]);
    b.wire(&[pt(&b, c1, "2"), p(24, 0)]);
    b.wire(&[p(24, 0), pt(&b, q1, "B")]);
    b.wire(&[pt(&b, r1, "2"), p(24, 0)]);
    b.wire(&[p(24, 0), pt(&b, r2, "1")]);
    b.wire(&[pt(&b, rc, "2"), p(37, -5)]);
    b.wire(&[p(37, -5), pt(&b, q1, "C")]);
    b.wire(&[p(37, -5), p(43, -5)]);
    b.wire(&[pt(&b, q1, "E"), pt(&b, re, "1")]);
    b.label(p(10, 0), "in", LabelScope::Local);
    b.label(p(43, -5), "out", LabelScope::Local);
    b.power(p(17, 14), "GND");
    if let Some(sheet) = b.schematic.sheets.first_mut() {
        let meet = [(24, -14), (10, 14), (17, 14), (24, 14), (24, 0), (37, -5)];
        sheet
            .junctions
            .extend(meet.map(|(x, y)| Junction { position: p(x, y) }));
    }
    b.schematic.analyses = vec![
        Analysis::Tran {
            tstep: 5e-6,
            tstop: 3e-3,
            tstart: 0.0,
            tmax: None,
            uic: false,
        },
        Analysis::Ac {
            sweep: Sweep::Dec,
            points: 20,
            fstart: 0.1,
            fstop: 100e3,
        },
        Analysis::Op,
    ];
    b.build()
}

fn rc_low_pass() -> Schematic {
    let mut b = Builder::new("RC low-pass filter, fc = 1/(2 pi R C) = 1.59 kHz");
    let v1 = b.place("V", "V1", "PULSE(0 1 0 1n 1n 5m 10m) AC 1", 0, 0);
    let r1 = b.place("R", "R1", "1k", 14, -4);
    b.rotate(r1, Rotation::R90);
    let c1 = b.place("C", "C1", "100n", 26, 0);
    b.wire(&[pt(&b, v1, "1"), pt(&b, r1, "1")]);
    b.wire(&[pt(&b, r1, "2"), pt(&b, c1, "1")]);
    b.label_pin(v1, "1", "in");
    b.label_pin(c1, "1", "out");
    b.power_pin(v1, "2", "GND");
    b.power_pin(c1, "2", "GND");
    b.schematic.analyses = vec![
        Analysis::Ac {
            sweep: Sweep::Dec,
            points: 20,
            fstart: 10.0,
            fstop: 100e3,
        },
        Analysis::Tran {
            tstep: 10e-6,
            tstop: 1e-3,
            tstart: 0.0,
            tmax: None,
            uic: false,
        },
    ];
    b.build()
}

fn series_rlc() -> Schematic {
    let mut b = Builder::new("Series RLC: f0 = 1/(2 pi sqrt(LC)) = 5.03 kHz, Q = 31.6");
    let v1 = b.place("V", "V1", "PULSE(0 1 0 1n 1n 1 2) AC 1", 0, 0);
    let r1 = b.place("R", "R1", "10", 14, -4);
    b.rotate(r1, Rotation::R90);
    let l1 = b.place("L", "L1", "10m", 28, -4);
    b.rotate(l1, Rotation::R90);
    let c1 = b.place("C", "C1", "100n", 40, 0);
    b.wire(&[pt(&b, v1, "1"), pt(&b, r1, "1")]);
    b.wire(&[pt(&b, r1, "2"), pt(&b, l1, "1")]);
    b.wire(&[pt(&b, l1, "2"), pt(&b, c1, "1")]);
    b.label_pin(v1, "1", "in");
    b.label_pin(c1, "1", "out");
    b.power_pin(v1, "2", "GND");
    b.power_pin(c1, "2", "GND");
    b.schematic.analyses = vec![
        Analysis::Ac {
            sweep: Sweep::Dec,
            points: 40,
            fstart: 100.0,
            fstop: 100e3,
        },
        Analysis::Tran {
            tstep: 2e-6,
            tstop: 2e-3,
            tstart: 0.0,
            tmax: None,
            uic: false,
        },
    ];
    b.build()
}

fn divider() -> Schematic {
    let mut b = Builder::new("Resistor divider: Vout = Vin R2 / (R1 + R2)");
    let v1 = b.place("V", "V1", "10", 0, 0);
    let r1 = b.place("R", "R1", "1k", 14, -4);
    b.rotate(r1, Rotation::R90);
    let r2 = b.place("R", "R2", "2.2k", 26, 0);
    b.wire(&[pt(&b, v1, "1"), pt(&b, r1, "1")]);
    b.wire(&[pt(&b, r1, "2"), pt(&b, r2, "1")]);
    b.label_pin(v1, "1", "in");
    b.label_pin(r2, "1", "out");
    b.power_pin(v1, "2", "GND");
    b.power_pin(r2, "2", "GND");
    b.schematic.analyses = vec![
        Analysis::Op,
        Analysis::Dc {
            source: "V1".into(),
            start: 0.0,
            stop: 10.0,
            step: 0.5,
        },
    ];
    b.build()
}

/// Whether `path` is a kind of file Circuito writes (a schematic or a circuit as code).
pub fn is_writable_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|e| {
            SCHEMATIC_EXTENSIONS.contains(&e.as_str()) || SCRIPT_EXTENSIONS.contains(&e.as_str())
        })
}

/// `path` as the person named it, with `.cir` added when it has no extension of ours.
pub fn with_extension_if_missing(path: &Path) -> PathBuf {
    if is_writable_extension(path) {
        path.to_path_buf()
    } else {
        let mut name = path.as_os_str().to_owned();
        name.push(".");
        name.push(SCHEMATIC_EXTENSION);
        PathBuf::from(name)
    }
}

/// The capability profile a board is checked against: two layers or fewer is the 2-layer one.
pub fn board_profile(board: &Board) -> CapabilityProfile {
    if board.copper_layers <= 2 {
        CapabilityProfile::generic_2layer()
    } else {
        CapabilityProfile::generic_4layer()
    }
}

/// The design rules check of `board`, and what could not be checked (in the engine's words).
pub fn check_board(board: &Board) -> (Option<drc::DrcReport>, Vec<String>) {
    let profile = board_profile(board);
    let mut warnings = Vec::new();
    match drc::run_drc(board, &board.design_rules()) {
        Ok(mut r) => {
            match drc::check_profile(board, &profile) {
                Ok(extra) => r.violations.extend(extra),
                Err(e) => warnings.push(e.to_string()),
            }
            (Some(r), warnings)
        }
        Err(e) => {
            warnings.push(e.to_string());
            (None, warnings)
        }
    }
}

/// Whether `path` names a board file Circuito writes: its own, or KiCad's.
pub fn is_board_writable_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|e| {
            BOARD_EXTENSIONS.contains(&e.as_str()) || KICAD_BOARD_EXTENSIONS.contains(&e.as_str())
        })
}

/// `path` as the person named it, with `.circuito-pcb` added when it has no board extension.
pub fn board_with_extension_if_missing(path: &Path) -> PathBuf {
    if is_board_writable_extension(path) {
        path.to_path_buf()
    } else {
        let mut name = path.as_os_str().to_owned();
        name.push(".circuito-pcb");
        PathBuf::from(name)
    }
}

/// The text a file at `path` holds for `board`: Circuito's JSON, or a KiCad board for
/// `.kicad_pcb`. The second part is what the KiCad writer could not carry over.
///
/// # Errors
/// The board is not valid, or KiCad's format cannot hold it.
pub fn serialise_board(board: &Board, path: &Path) -> Result<(String, Vec<String>), String> {
    let kicad = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|e| KICAD_BOARD_EXTENSIONS.contains(&e.as_str()));
    if kicad {
        let out = circuito_kicad::write_pcb::export(board).map_err(|e| e.to_string())?;
        Ok((out.text, out.warnings))
    } else {
        board
            .to_json()
            .map(|t| (t, Vec::new()))
            .map_err(|e| e.to_string())
    }
}

/// The text a file at `path` holds for `schematic`: JSON, or the text form for `.circ`.
///
/// # Errors
/// The text form describes one sheet only; a schematic with several is saved as JSON.
pub fn serialise(schematic: &Schematic, path: &Path) -> Result<String, String> {
    let script = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|e| SCRIPT_EXTENSIONS.contains(&e.as_str()));
    if script {
        if schematic.sheets.len() != 1 {
            return Err(tr("Several sheets cannot be written as code; save as .cir.").to_owned());
        }
        let options = circuito_script::PrintOptions { layout: true };
        Ok(circuito_script::print(
            &circuito_script::design_of(schematic),
            options,
        ))
    } else {
        schematic.to_json().map_err(|e| e.to_string())
    }
}

/// Write `text` to `path` through a temporary sibling, so a failure never leaves half a file.
///
/// # Errors
/// The folder cannot be written to.
pub fn write_atomically(path: &Path, text: &str) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use circuito_erc::Severity;

    #[test]
    fn a_file_belongs_to_the_module_its_extension_names() {
        let of = |name: &str| Module::of_path(Path::new(name));
        assert_eq!(of("a.circuito"), Module::Schematic);
        assert_eq!(of("a.circ"), Module::Schematic);
        assert_eq!(of("noext"), Module::Schematic);
        assert_eq!(of("a.CIR"), Module::Spice);
        assert_eq!(of("a.ckt"), Module::Spice);
        assert_eq!(of("a.circuito-pcb"), Module::Board);
        assert_eq!(of("a.kicad_pcb"), Module::Board);
    }

    #[test]
    fn every_module_starts_from_something_that_opens() {
        let board = Circuit::blank_board().unwrap();
        assert_eq!(board.kind, Kind::Board);
        let deck = Circuit::sample_deck().unwrap();
        assert_eq!(deck.kind, Kind::Spice);
        assert!(deck.netlist.is_some());
        assert_eq!(Circuit::sample_board().unwrap().kind, Kind::Board);
        for m in Module::ALL {
            assert!(!m.label().is_empty() && !m.detail().is_empty() && !m.icon().is_empty());
        }
    }

    #[test]
    fn the_examples_written_as_code_open_and_are_ready_to_simulate() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("circ") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let circuit = Circuit::from_text(Some(&path), &text)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(circuit.schematic.is_some(), "{}", path.display());
            assert!(!circuit.analyses().is_empty(), "{}", path.display());
            seen += 1;
        }
        assert!(seen >= 3, "found {seen} examples");
    }

    #[test]
    fn the_sample_board_opens_as_a_board_with_its_scene_and_rules_check() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/sample-board.circuito-pcb");
        let circuit = Circuit::open(&path).expect("the sample board opens");
        assert_eq!(circuit.kind, Kind::Board);
        let board = circuit.board.as_ref().expect("a board");
        let scene = circuit.scene.as_ref().expect("a scene");
        assert!(!board.footprints.is_empty());
        assert_eq!(scene.places.len(), board.footprints.len());
        assert!(circuit.drc.is_some(), "the rules check runs on open");
        assert!(circuit.schematic.is_none());
        assert!(
            circuit.analyses().is_empty(),
            "a board has nothing to simulate"
        );
    }

    #[test]
    fn a_board_file_that_is_not_a_board_is_an_error_not_a_panic() {
        let dir = std::env::temp_dir().join(format!("circuito-bad-board-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, body) in [
            ("a.circuito-pcb", "{not json"),
            ("b.kicad_pcb", "(kicad_pcb ("),
        ] {
            let path = dir.join(name);
            std::fs::write(&path, body).unwrap();
            assert!(Circuit::open(&path).is_err(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_sample_is_clean_and_ready_to_simulate() {
        for sample in Sample::ALL {
            let c = Circuit::sample(sample);
            let report = c.report.as_ref().unwrap();
            assert!(
                report.violations.is_empty(),
                "{sample:?}: {:?}",
                report.violations
            );
            assert!(c.blocked.is_none(), "{sample:?}: {:?}", c.blocked);
            assert!(!c.analyses().is_empty());
            assert!(c.netlist_lines.iter().any(|l| l.starts_with('V')));
        }
    }

    #[test]
    fn a_sample_survives_a_round_trip_through_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rc.circuito");
        let s = Sample::RcLowPass.schematic();
        std::fs::write(&path, s.to_json().unwrap()).unwrap();
        let c = Circuit::open(&path).unwrap();
        assert_eq!(c.kind, Kind::Schematic);
        assert_eq!(c.schematic.as_ref(), Some(&s));
        assert_eq!(c.name(), "rc.circuito");
        assert_eq!(c.analyses().len(), 2);
    }

    #[test]
    fn a_spice_deck_has_a_netlist_and_no_drawing() {
        let c = Circuit::from_text(
            Some(Path::new("x.cir")),
            "t\nV1 in 0 5\nR1 in out 1k\nR2 out 0 1k\n.op\n.end\n",
        )
        .unwrap();
        assert_eq!(c.kind, Kind::Spice);
        assert!(c.schematic.is_none() && c.report.is_none());
        assert_eq!(c.analyses(), &[Analysis::Op]);
        assert_eq!(c.netlist_lines.first().map(String::as_str), Some("t"));
    }

    #[test]
    fn bad_files_are_errors_not_panics() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin.circuito");
        std::fs::write(&bin, [0xff, 0xfe, 0x00]).unwrap();
        assert!(Circuit::open(&bin).is_err());
        assert!(Circuit::open(&dir.path().join("missing.cir")).is_err());
        assert!(Circuit::from_text(None, "{ \"format_version\": 1").is_err());
        assert!(Circuit::from_text(None, "{}").is_err());
        assert!(Circuit::from_text(Some(Path::new("x.circuito")), "").is_err());
        assert!(Circuit::from_text(None, "t\nR1 a b not-a-number\n").is_err());
    }

    #[test]
    fn a_schematic_with_a_part_that_cannot_be_extracted_blocks_simulation() {
        let mut b = Builder::new("broken");
        let r1 = b.place("R", "R1", "", 0, 0);
        b.power_pin(r1, "2", "GND");
        b.label_pin(r1, "1", "a");
        let c = Circuit::from_schematic(b.build());
        assert!(c.blocked.is_some());
        let report = c.report.unwrap();
        assert!(report.count(Severity::Error) + report.count(Severity::Warning) > 0);
    }

    #[test]
    fn pins_know_their_nets() {
        let c = Circuit::sample(Sample::RcLowPass);
        let s = c.schematic.as_ref().unwrap();
        let c1 = s.sheets[0]
            .parts
            .iter()
            .position(|p| p.refdes == "C1")
            .unwrap();
        assert_eq!(c.net_of_pin(0, c1, 0), Some("out"));
        assert_eq!(c.net_of_pin(0, c1, 9), None);
    }

    #[test]
    fn a_long_netlist_is_cut() {
        let mut text = String::from("t\n");
        for i in 0..(MAX_NETLIST_LINES + 10) {
            text.push_str(&format!("* {i}\n"));
        }
        let (lines, cut) = lines_of(&text);
        assert!(cut);
        assert_eq!(lines.len(), MAX_NETLIST_LINES);
    }
    /// Two KiCad resistors in series between a label and ground, with the symbol embedded.
    const KICAD_DIVIDER: &str = r##"(kicad_sch (version 20231120) (generator "eeschema") (uuid "root") (paper "A4")
  (lib_symbols
    (symbol "Device:R" (pin_numbers hide) (pin_names (offset 0))
      (property "Reference" "R" (at 0 0 90) (effects (font (size 1.27 1.27))))
      (property "Value" "R" (at 0 0 90) (effects (font (size 1.27 1.27))))
      (symbol "R_0_1" (rectangle (start -1.016 -2.54) (end 1.016 2.54) (stroke (width 0.254) (type default)) (fill (type none))))
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -3.81 90) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))
    (symbol "power:GND" (power) (pin_numbers hide) (pin_names (offset 0) hide)
      (property "Reference" "#PWR" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))
      (property "Value" "GND" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (symbol "GND_1_1" (pin power_in line (at 0 0 270) (length 0) hide (name "GND" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27))))))))
  (symbol (lib_id "Device:R") (at 101.6 101.6 0) (unit 1) (uuid "r1")
    (property "Reference" "R1" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Value" "10k" (at 0 0 0) (effects (font (size 1.27 1.27)))) (pin "1" (uuid "a")) (pin "2" (uuid "b")))
  (symbol (lib_id "Device:R") (at 101.6 114.3 0) (unit 1) (uuid "r2")
    (property "Reference" "R2" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Value" "4k7" (at 0 0 0) (effects (font (size 1.27 1.27)))) (pin "1" (uuid "c")) (pin "2" (uuid "d")))
  (symbol (lib_id "power:GND") (at 101.6 118.11 0) (unit 1) (uuid "g")
    (property "Reference" "#PWR01" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))
    (property "Value" "GND" (at 0 0 0) (effects (font (size 1.27 1.27)))) (pin "1" (uuid "p")))
  (wire (pts (xy 101.6 105.41) (xy 101.6 110.49)) (stroke (width 0) (type default)) (uuid "w1"))
  (label "mid" (at 101.6 105.41 0) (effects (font (size 1.27 1.27))) (uuid "l1")))"##;

    #[test]
    fn a_kicad_schematic_opens_with_its_own_symbols_and_does_not_overwrite_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("divider.kicad_sch");
        std::fs::write(&path, KICAD_DIVIDER).unwrap();
        let c = Circuit::open(&path).unwrap();
        assert_eq!(c.kind, Kind::Schematic);
        assert!(c.path.is_none(), "saving must ask for a name");
        let s = c.schematic.as_ref().unwrap();
        assert_eq!(
            s.symbols.len(),
            1,
            "the KiCad resistor travels with the drawing"
        );
        let sheet = &s.sheets[0];
        assert_eq!(sheet.parts.len(), 2);
        // The drawing can be measured, so it is drawn and can be picked and fitted.
        let lib = s.library();
        assert!(crate::geometry::sheet_bounds(&lib, sheet).is_some());
        for part in &sheet.parts {
            assert!(crate::geometry::part_bounds(&lib, part).is_some());
        }
        // R1 and R2 are in series, with `mid` between them.
        assert!(
            c.netlist_lines.iter().any(|l| l.contains("mid")),
            "{:?}",
            c.netlist_lines
        );
    }

    #[test]
    fn a_broken_kicad_file_is_an_error_and_not_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.kicad_sch");
        std::fs::write(&path, "(kicad_sch (version 1").unwrap();
        assert!(Circuit::open(&path).is_err());
    }
}

#[cfg(test)]
mod sample_board_tests {
    use super::*;

    #[test]
    fn the_sample_board_opens_as_a_board_with_a_drawing_to_show() {
        let c = Circuit::sample_board().unwrap();
        assert!(c.board.is_some());
        assert!(c.scene.is_some());
        assert!(c.schematic.is_none());
        assert_eq!(
            c.name(),
            "rc-lowpass",
            "the tab says which board it is, not Untitled"
        );
    }
}
