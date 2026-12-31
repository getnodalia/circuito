// SPDX-License-Identifier: MIT OR Apache-2.0
//! The person's preferences, kept in `settings.json` in the config folder
//! (`CIRCUITO_CONFIG_DIR` overrides it, which is how two copies run side by side). A missing or
//! damaged file gives the defaults; saving writes a temporary file and renames it, off the
//! window's thread.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Largest settings file read, in bytes.
const MAX_BYTES: u64 = 1 << 20;
/// How many recent files are kept unless the person chose otherwise.
pub const MAX_RECENT: usize = 8;
/// The most recent files a person can ask to keep.
pub const MAX_RECENT_LIMIT: usize = 20;
/// The fewest recent files a person can ask to keep.
pub const MIN_RECENT_LIMIT: usize = 3;
/// Interface scale bounds, in percent.
pub const MIN_SCALE: u16 = 80;
pub const MAX_SCALE: u16 = 160;

/// How far apart the dots of the grid are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridSpacing {
    Fine,
    #[default]
    Normal,
    Coarse,
}

impl GridSpacing {
    /// The least distance between two dots, in points.
    pub fn min_points(self) -> f32 {
        match self {
            GridSpacing::Fine => 8.0,
            GridSpacing::Normal => 14.0,
            GridSpacing::Coarse => 26.0,
        }
    }
}

/// What marks the grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridStyle {
    #[default]
    Dots,
    Lines,
    Crosses,
}

/// The symbol of a resistor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResistorSymbol {
    /// The rectangle of IEC 60617.
    #[default]
    Box,
    /// The zigzag of IEEE 315.
    Zigzag,
}

/// The sheet the schematic is drawn on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Paper {
    /// The interface's own theme.
    #[default]
    Theme,
    Light,
    Dark,
}

/// How heavy something is drawn: a wire, a junction, a trace of a plot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weight {
    Light,
    #[default]
    Normal,
    Heavy,
}

impl Weight {
    pub const ALL: [Weight; 3] = [Weight::Light, Weight::Normal, Weight::Heavy];

    /// What the usual size is multiplied by.
    pub fn factor(self) -> f32 {
        match self {
            Weight::Light => 0.65,
            Weight::Normal => 1.0,
            Weight::Heavy => 1.7,
        }
    }
}

/// How the router lays a track when a board is opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Routing {
    /// A fixed elbow at 45 degrees.
    #[default]
    Elbow,
    /// Round the copper in the way.
    Around,
    /// Round it at any angle.
    AnyAngle,
    /// Round it, moving the tracks of other nets aside when there is no way.
    Shove,
}

/// The snap grids offered for a board, in nanometres.
pub const BOARD_GRIDS: [i64; 5] = [50_000, 100_000, 250_000, 500_000, 1_000_000];

/// How a board looks and behaves when it is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardDefaults {
    pub look: crate::boardlook::Look,
    pub mask: crate::boardlook::Mask,
    pub routing: Routing,
    /// The snap grid, in nanometres.
    pub grid: i64,
}

impl Default for BoardDefaults {
    fn default() -> Self {
        BoardDefaults {
            look: Default::default(),
            mask: Default::default(),
            routing: Routing::default(),
            grid: 100_000,
        }
    }
}

/// Text on the drawing, in percent of its usual size.
pub const MIN_DRAWING_TEXT: u16 = 70;
pub const MAX_DRAWING_TEXT: u16 = 160;
/// Zoom speed bounds, in percent.
pub const MIN_ZOOM_SPEED: u16 = 25;
pub const MAX_ZOOM_SPEED: u16 = 300;

/// Light, dark, or whatever the system uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: Appearance,
    pub high_contrast: bool,
    pub reduced_motion: bool,
    /// The size of the interface, in percent (80 to 160).
    pub ui_scale: u16,
    /// Linux: use the desktop's own window buttons instead of NDL's.
    pub native_window_controls: bool,
    /// `auto`, `es` or `en`.
    pub language: String,
    /// Run a circuit's analyses as soon as it opens.
    pub auto_run: bool,
    /// Fill a board's pours again as it is edited (once it has been edited, never on opening).
    pub auto_fill: bool,
    /// Draw an arc where one wire crosses another without joining it.
    pub hop_wires: bool,
    pub show_grid: bool,
    /// How close the dots of the grid may be drawn.
    pub grid_spacing: GridSpacing,
    pub grid_style: GridStyle,
    pub resistor: ResistorSymbol,
    pub paper: Paper,
    pub wire_weight: Weight,
    pub junction_size: Weight,
    /// Write the reference (R1) beside each part.
    pub show_references: bool,
    /// Write the value (4.7k) beside each part.
    pub show_values: bool,
    /// The size of the text on the drawing, in percent.
    pub drawing_text: u16,
    /// How much one step of the wheel zooms, in percent.
    pub zoom_speed: u16,
    /// Turning the wheel away zooms out instead of in.
    pub zoom_inverted: bool,
    pub trace_weight: Weight,
    /// Draw the grid behind the plots.
    pub plot_grid: bool,
    pub board: BoardDefaults,
    /// Open the Results panel when an analysis is started.
    pub open_results_on_run: bool,
    /// How many recent files are remembered (3 to 20).
    pub recent_limit: usize,
    /// Home lists the recent files in rows instead of pictures.
    pub recent_rows: bool,
    /// Home shows a picture of each recent file.
    pub recent_thumbnails: bool,
    pub show_navigator: bool,
    /// The properties of what is selected, instead of the instruments. The older name was on by
    /// default, when the panel had a place of its own.
    #[serde(rename = "properties_page")]
    pub show_properties: bool,
    pub show_results: bool,
    /// The circuit's text form beside the drawing.
    pub show_script: bool,
    /// Open on Home; off opens a new circuit.
    pub start_on_home: bool,
    /// Show the loading banner while the app starts.
    pub loading_banner: bool,
    /// Seconds the banner stays at least; 0 closes it as soon as the app is ready.
    pub banner_stay: u64,
    /// Look for a new release when the app starts.
    pub check_updates: bool,
    /// The sample circuit was opened on the first launch.
    pub sample_shown: bool,
    pub recent: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            appearance: Appearance::System,
            high_contrast: false,
            reduced_motion: false,
            ui_scale: 100,
            native_window_controls: false,
            language: "auto".into(),
            auto_run: true,
            auto_fill: true,
            hop_wires: true,
            show_grid: true,
            grid_spacing: GridSpacing::Normal,
            grid_style: GridStyle::Dots,
            resistor: ResistorSymbol::Zigzag,
            paper: Paper::Theme,
            wire_weight: Weight::Normal,
            junction_size: Weight::Normal,
            show_references: true,
            show_values: true,
            drawing_text: 100,
            zoom_speed: 100,
            zoom_inverted: false,
            trace_weight: Weight::Normal,
            plot_grid: true,
            board: BoardDefaults::default(),
            open_results_on_run: true,
            recent_limit: MAX_RECENT,
            recent_rows: false,
            recent_thumbnails: true,
            show_navigator: true,
            show_properties: false,
            show_results: true,
            show_script: false,
            start_on_home: true,
            loading_banner: true,
            banner_stay: 0,
            check_updates: true,
            sample_shown: false,
            recent: Vec::new(),
        }
    }
}

impl Settings {
    /// What a scroll of `delta` points multiplies the zoom of a drawing by.
    pub fn zoom_factor(&self, delta: f32) -> f32 {
        let sign = if self.zoom_inverted { -1.0 } else { 1.0 };
        (sign * delta * 0.0015 * f32::from(self.zoom_speed) / 100.0).exp()
    }

    /// The settings file, when a config folder can be found.
    pub fn file() -> Option<PathBuf> {
        if let Some(dir) = std::env::var_os("CIRCUITO_CONFIG_DIR").filter(|d| !d.is_empty()) {
            return Some(PathBuf::from(dir).join("settings.json"));
        }
        directories::ProjectDirs::from("dev", "danielmiguelt", "Circuito")
            .map(|d| d.config_dir().join("settings.json"))
    }

    /// Read the settings, or the defaults when there is no usable file.
    pub fn load() -> Settings {
        Self::file()
            .and_then(|p| Self::read(&p).ok())
            .unwrap_or_default()
    }

    /// Read a settings file: bounded, and an error when it is not valid.
    pub fn read(path: &Path) -> Result<Settings, String> {
        let mut text = String::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(MAX_BYTES).read_to_string(&mut text))
            .map_err(|e| e.to_string())?;
        let mut s: Settings = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        s.sanitize();
        Ok(s)
    }

    /// Write the settings to `path` through a temporary sibling.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)
            .and_then(|()| std::fs::rename(&tmp, path))
            .map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                e.to_string()
            })
    }

    /// Save in a thread of its own; the result comes back through `done`.
    pub fn save_in_background(&self, done: impl FnOnce(Result<(), String>) + Send + 'static) {
        let Some(path) = Self::file() else {
            done(Err("no config folder".into()));
            return;
        };
        let copy = self.clone();
        let spawned = std::thread::Builder::new()
            .name("save-settings".into())
            .spawn(move || done(copy.write(&path)));
        // A thread that cannot start loses the save; the next change tries again.
        let _ = spawned;
    }

    /// Pull values read from a file back into their ranges.
    pub fn sanitize(&mut self) {
        self.ui_scale = self.ui_scale.clamp(MIN_SCALE, MAX_SCALE);
        self.recent_limit = self.recent_limit.clamp(MIN_RECENT_LIMIT, MAX_RECENT_LIMIT);
        self.recent.truncate(self.recent_limit);
        self.drawing_text = self.drawing_text.clamp(MIN_DRAWING_TEXT, MAX_DRAWING_TEXT);
        self.zoom_speed = self.zoom_speed.clamp(MIN_ZOOM_SPEED, MAX_ZOOM_SPEED);
        if !BOARD_GRIDS.contains(&self.board.grid) {
            self.board.grid = BoardDefaults::default().grid;
        }
    }

    /// Put `path` first in the recent files.
    pub fn remember(&mut self, path: &Path) {
        // What kind of file it is may have changed since the start page last looked.
        crate::document::forget_sniffed(path);
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.sanitize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_through_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("settings.json");
        let mut s = Settings {
            appearance: Appearance::Dark,
            language: "es".into(),
            auto_run: false,
            ..Settings::default()
        };
        s.remember(Path::new("/tmp/a.circuito"));
        s.write(&path).unwrap();
        assert_eq!(Settings::read(&path).unwrap(), s);
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn a_missing_field_takes_its_default_and_junk_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        std::fs::write(&path, r#"{"appearance":"dark"}"#).unwrap();
        let s = Settings::read(&path).unwrap();
        assert_eq!(s.appearance, Appearance::Dark);
        assert!(s.auto_run && s.show_grid);
        std::fs::write(&path, "{ not json").unwrap();
        assert!(Settings::read(&path).is_err());
        std::fs::write(&path, r#"{"appearance":"purple"}"#).unwrap();
        assert!(Settings::read(&path).is_err());
        assert!(Settings::read(&dir.path().join("none.json")).is_err());
    }

    #[test]
    fn updates_are_checked_by_default_and_the_choice_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        std::fs::write(&path, r#"{"appearance":"dark"}"#).unwrap();
        assert!(
            Settings::read(&path).unwrap().check_updates,
            "old files keep checking"
        );
        let off = Settings {
            check_updates: false,
            ..Settings::default()
        };
        off.write(&path).unwrap();
        assert!(!Settings::read(&path).unwrap().check_updates);
    }

    #[test]
    fn home_and_the_banner_are_on_unless_switched_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        std::fs::write(&path, r#"{"appearance":"dark"}"#).unwrap();
        let s = Settings::read(&path).unwrap();
        assert!(s.start_on_home && s.loading_banner, "old files get both");
        let off = Settings {
            start_on_home: false,
            loading_banner: false,
            banner_stay: 3,
            ..Settings::default()
        };
        off.write(&path).unwrap();
        let s = Settings::read(&path).unwrap();
        assert!(!s.start_on_home && !s.loading_banner);
        assert_eq!(s.banner_stay, 3);
    }

    #[test]
    fn out_of_range_values_are_pulled_back_and_old_files_keep_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        std::fs::write(
            &path,
            r#"{"ui_scale":900,"recent_limit":0,"grid_spacing":"coarse"}"#,
        )
        .unwrap();
        let s = Settings::read(&path).unwrap();
        assert_eq!(s.ui_scale, MAX_SCALE);
        assert_eq!(s.recent_limit, MIN_RECENT_LIMIT);
        assert!(s.recent_thumbnails, "on unless the person turned it off");
        assert_eq!(s.grid_spacing, GridSpacing::Coarse);
        assert!(s.open_results_on_run);
        std::fs::write(&path, r#"{"ui_scale":1}"#).unwrap();
        assert_eq!(Settings::read(&path).unwrap().ui_scale, MIN_SCALE);
        assert_eq!(Settings::default().ui_scale, 100);
        assert!(GridSpacing::Fine.min_points() < GridSpacing::Coarse.min_points());
    }

    #[test]
    fn drawing_settings_round_trip_and_bad_ones_are_pulled_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        let s = Settings {
            grid_style: GridStyle::Crosses,
            resistor: ResistorSymbol::Zigzag,
            paper: Paper::Dark,
            wire_weight: Weight::Heavy,
            show_values: false,
            board: BoardDefaults {
                mask: crate::boardlook::Mask::Purple,
                routing: Routing::AnyAngle,
                grid: 250_000,
                ..BoardDefaults::default()
            },
            ..Settings::default()
        };
        s.write(&path).unwrap();
        assert_eq!(Settings::read(&path).unwrap(), s);
        let odd = r#"{"drawing_text":9,"zoom_speed":9000,"board":{"grid":-4}}"#;
        std::fs::write(&path, odd).unwrap();
        let s = Settings::read(&path).unwrap();
        assert_eq!(s.drawing_text, MIN_DRAWING_TEXT);
        assert_eq!(s.zoom_speed, MAX_ZOOM_SPEED);
        assert_eq!(s.board, BoardDefaults::default());
    }

    #[test]
    fn the_wheel_follows_its_speed_and_direction() {
        let s = Settings::default();
        assert!(s.zoom_factor(100.0) > 1.0);
        let fast = Settings {
            zoom_speed: 200,
            ..Settings::default()
        };
        assert!(fast.zoom_factor(100.0) > s.zoom_factor(100.0));
        let turned = Settings {
            zoom_inverted: true,
            ..Settings::default()
        };
        assert!(turned.zoom_factor(100.0) < 1.0);
        assert_eq!(turned.zoom_factor(0.0), 1.0);
    }

    #[test]
    fn a_huge_file_is_not_read_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        let mut text = String::from(r#"{"language":""#);
        text.push_str(&"x".repeat(3 << 20));
        text.push_str(r#""}"#);
        std::fs::write(&path, text).unwrap();
        assert!(Settings::read(&path).is_err(), "cut short, so not valid");
    }

    #[test]
    fn recent_files_are_unique_newest_first_and_capped() {
        let mut s = Settings::default();
        for i in 0..20 {
            s.remember(Path::new(&format!("/f/{i}.circuito")));
        }
        s.remember(Path::new("/f/15.circuito"));
        assert_eq!(s.recent.len(), MAX_RECENT);
        assert_eq!(s.recent[0], Path::new("/f/15.circuito"));
        assert_eq!(
            s.recent
                .iter()
                .filter(|p| *p == Path::new("/f/15.circuito"))
                .count(),
            1
        );
        let mut s = Settings {
            recent_limit: 12,
            ..Settings::default()
        };
        for i in 0..20 {
            s.remember(Path::new(&format!("/g/{i}.circuito")));
        }
        assert_eq!(s.recent.len(), 12);
        s.recent_limit = 4;
        s.sanitize();
        assert_eq!(s.recent.len(), 4);
    }
}
