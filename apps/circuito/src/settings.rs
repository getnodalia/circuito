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
    /// Open the Results panel when an analysis is started.
    pub open_results_on_run: bool,
    /// How many recent files are remembered (3 to 20).
    pub recent_limit: usize,
    /// Home shows a picture of each recent file.
    pub recent_thumbnails: bool,
    pub show_navigator: bool,
    pub show_properties: bool,
    pub show_results: bool,
    /// The circuit's text form beside the drawing.
    pub show_script: bool,
    /// Open on Home; off opens a new circuit.
    pub start_on_home: bool,
    /// Show the loading banner while the app starts.
    pub loading_banner: bool,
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
            open_results_on_run: true,
            recent_limit: MAX_RECENT,
            recent_thumbnails: true,
            show_navigator: true,
            show_properties: true,
            show_results: true,
            show_script: true,
            start_on_home: true,
            loading_banner: true,
            check_updates: true,
            sample_shown: false,
            recent: Vec::new(),
        }
    }
}

impl Settings {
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
    }

    /// Put `path` first in the recent files.
    pub fn remember(&mut self, path: &Path) {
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
            ..Settings::default()
        };
        off.write(&path).unwrap();
        let s = Settings::read(&path).unwrap();
        assert!(!s.start_on_home && !s.loading_banner);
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
