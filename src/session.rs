//! The session: the windows that were open when Termi last quit, kept in a
//! file so that the next run can open them again (`restore_session`).
//!
//! What a window was is kept, not what ran in it: its place and size, its
//! tabs with the names the user gave them, how their panes were split and
//! the directory each shell was in.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::pane::tree::{Axis, Shape};
use crate::platform;

/// Version of the file's layout. A file of another version is ignored.
const VERSION: i64 = 1;
/// Splits nested deeper than this in the file are not read.
const MAX_DEPTH: usize = 64;

/// Where the session is kept: `$XDG_STATE_HOME/termi/session.toml` or
/// `~/.local/state/termi/session.toml`, on Windows
/// `%LOCALAPPDATA%\termi\session.toml`.
pub fn path() -> Option<PathBuf> {
    Some(platform::state_dir()?.join("termi").join("session.toml"))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    /// In the order to open them: the window in front last.
    pub windows: Vec<WindowState>,
}

/// A window as it was, in logical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowState {
    /// The top-left corner of the window's frame.
    pub position: Option<(f64, f64)>,
    /// The size of its content.
    pub size: Option<(f64, f64)>,
    /// It filled the screen; `position` and `size` are where it was before.
    pub fullscreen: bool,
    pub tabs: Vec<TabState>,
    /// Index of the tab being shown.
    pub active: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabState {
    /// The name the user gave the tab.
    pub name: Option<String>,
    pub panes: Shape<PaneState>,
    /// Index of the focused pane, in reading order.
    pub focus: usize,
    /// The focused pane filled the tab.
    pub zoomed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaneState {
    /// The directory the shell was in.
    pub cwd: Option<PathBuf>,
}

/// The session kept at `path`. Empty if there is none or it cannot be read.
pub fn load(path: &Path) -> Session {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::NotFound => return Session::default(),
        Err(err) => {
            log::warn!("cannot read {}: {err}", path.display());
            return Session::default();
        }
    };
    Session::parse(&text).unwrap_or_else(|problem| {
        log::warn!("{}: {problem}", path.display());
        Session::default()
    })
}

/// Keep `session` at `path`, in place of the one there.
pub fn save(path: &Path, session: &Session) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    // Written beside the file and renamed over it, so that a crash midway
    // leaves the last session whole.
    let temporary = path.with_extension("toml.tmp");
    fs::write(&temporary, session.to_toml())?;
    fs::rename(&temporary, path)
}

/// Remove the session kept at `path`, if there is one.
pub fn forget(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

impl Session {
    pub fn to_toml(&self) -> String {
        let mut table = Table::new();
        table.insert("version".to_owned(), Value::Integer(VERSION));
        let windows = self.windows.iter().map(WindowState::to_table);
        table.insert(
            "windows".to_owned(),
            Value::Array(windows.map(Value::Table).collect()),
        );
        format!("# Written by Termi as it quits, to open the same windows next time.\n\n{table}")
    }

    /// Read a session written by `to_toml`. A window or tab that cannot be
    /// read is left out. `Err` if the text is not a session at all.
    pub fn parse(text: &str) -> Result<Self, String> {
        let table: Table = text
            .parse()
            .map_err(|err: toml::de::Error| format!("not a session: {}", err.message()))?;
        match table.get("version").and_then(Value::as_integer) {
            Some(VERSION) => (),
            Some(version) => return Err(format!("unknown version {version}")),
            None => return Err("no version".to_owned()),
        }
        let windows = tables(table.get("windows"))
            .filter_map(WindowState::from_table)
            .collect();
        Ok(Self { windows })
    }
}

impl WindowState {
    fn to_table(&self) -> Table {
        let mut table = Table::new();
        if let Some((x, y)) = self.position {
            table.insert("x".to_owned(), Value::Float(x));
            table.insert("y".to_owned(), Value::Float(y));
        }
        if let Some((width, height)) = self.size {
            table.insert("width".to_owned(), Value::Float(width));
            table.insert("height".to_owned(), Value::Float(height));
        }
        table.insert("fullscreen".to_owned(), Value::Boolean(self.fullscreen));
        table.insert("active_tab".to_owned(), index(self.active));
        let tabs = self.tabs.iter().map(TabState::to_table);
        table.insert(
            "tabs".to_owned(),
            Value::Array(tabs.map(Value::Table).collect()),
        );
        table
    }

    /// `None` if no tab of the window can be read.
    fn from_table(table: &Table) -> Option<Self> {
        let pair = |a: &str, b: &str| Some((number(table.get(a))?, number(table.get(b))?));
        let tabs: Vec<TabState> = tables(table.get("tabs"))
            .filter_map(TabState::from_table)
            .collect();
        if tabs.is_empty() {
            return None;
        }
        Some(Self {
            position: pair("x", "y"),
            size: pair("width", "height").filter(|&(width, height)| width > 0.0 && height > 0.0),
            fullscreen: table
                .get("fullscreen")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            active: count(table.get("active_tab")).unwrap_or(0),
            tabs,
        })
    }
}

impl TabState {
    fn to_table(&self) -> Table {
        let mut table = Table::new();
        if let Some(name) = &self.name {
            table.insert("name".to_owned(), Value::String(name.clone()));
        }
        table.insert("focus".to_owned(), index(self.focus));
        table.insert("zoomed".to_owned(), Value::Boolean(self.zoomed));
        table.insert(
            "panes".to_owned(),
            Value::Table(shape_to_table(&self.panes)),
        );
        table
    }

    fn from_table(table: &Table) -> Option<Self> {
        let panes = table.get("panes").and_then(Value::as_table)?;
        Some(Self {
            name: table.get("name").and_then(Value::as_str).map(str::to_owned),
            panes: shape_from_table(panes, 0)?,
            focus: count(table.get("focus")).unwrap_or(0),
            zoomed: table
                .get("zoomed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

/// A split is `{ split = "right" | "down", ratio, first, second }`, a pane
/// `{ cwd }`.
fn shape_to_table(shape: &Shape<PaneState>) -> Table {
    let mut table = Table::new();
    match shape {
        Shape::Pane(pane) => {
            // A directory that is not text cannot be written, and is left out.
            if let Some(cwd) = pane.cwd.as_deref().and_then(Path::to_str) {
                table.insert("cwd".to_owned(), Value::String(cwd.to_owned()));
            }
        }
        Shape::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let split = match axis {
                Axis::Horizontal => "right",
                Axis::Vertical => "down",
            };
            table.insert("split".to_owned(), Value::String(split.to_owned()));
            // `0.3`, not the `0.30000001192092896` the `f32` is as an `f64`; it
            // reads back as the same `f32`.
            let ratio = ratio.to_string().parse().unwrap_or(0.5);
            table.insert("ratio".to_owned(), Value::Float(ratio));
            table.insert("first".to_owned(), Value::Table(shape_to_table(first)));
            table.insert("second".to_owned(), Value::Table(shape_to_table(second)));
        }
    }
    table
}

fn shape_from_table(table: &Table, depth: usize) -> Option<Shape<PaneState>> {
    let Some(split) = table.get("split") else {
        let cwd = table.get("cwd").and_then(Value::as_str).map(PathBuf::from);
        return Some(Shape::Pane(PaneState { cwd }));
    };
    if depth >= MAX_DEPTH {
        return None;
    }
    let axis = match split.as_str()? {
        "right" => Axis::Horizontal,
        "down" => Axis::Vertical,
        _ => return None,
    };
    let half = |key: &str| shape_from_table(table.get(key)?.as_table()?, depth + 1);
    Some(Shape::Split {
        axis,
        ratio: number(table.get("ratio")).unwrap_or(0.5) as f32,
        first: Box::new(half("first")?),
        second: Box::new(half("second")?),
    })
}

/// The tables in an array of tables; nothing if `value` is not one.
fn tables(value: Option<&Value>) -> impl Iterator<Item = &Table> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_table)
}

/// A finite number, written with or without a decimal point.
fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Float(number) => Some(*number).filter(|number| number.is_finite()),
        Value::Integer(number) => Some(*number as f64),
        _ => None,
    }
}

fn count(value: Option<&Value>) -> Option<usize> {
    usize::try_from(value?.as_integer()?).ok()
}

fn index(index: usize) -> Value {
    Value::Integer(i64::try_from(index).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(cwd: &str) -> Box<Shape<PaneState>> {
        Box::new(Shape::Pane(PaneState {
            cwd: Some(PathBuf::from(cwd)),
        }))
    }

    fn example() -> Session {
        Session {
            windows: vec![
                WindowState {
                    position: Some((120.0, 64.5)),
                    size: Some((960.0, 640.0)),
                    fullscreen: false,
                    tabs: vec![
                        TabState {
                            name: Some("deploy \"prod\" 本番".to_owned()),
                            panes: Shape::Split {
                                axis: Axis::Horizontal,
                                ratio: 0.3,
                                first: pane("/Users/me/src/api"),
                                second: Box::new(Shape::Split {
                                    axis: Axis::Vertical,
                                    ratio: 0.5,
                                    first: pane("/tmp"),
                                    second: Box::new(Shape::Pane(PaneState::default())),
                                }),
                            },
                            focus: 2,
                            zoomed: true,
                        },
                        TabState {
                            name: None,
                            panes: *pane("/Users/me"),
                            focus: 0,
                            zoomed: false,
                        },
                    ],
                    active: 1,
                },
                WindowState {
                    position: None,
                    size: None,
                    fullscreen: true,
                    tabs: vec![TabState {
                        name: None,
                        panes: Shape::Pane(PaneState::default()),
                        focus: 0,
                        zoomed: false,
                    }],
                    active: 0,
                },
            ],
        }
    }

    #[test]
    fn a_session_reads_back_as_it_was_written() {
        let session = example();
        let text = session.to_toml();
        assert_eq!(Session::parse(&text), Ok(session), "{text}");
    }

    #[test]
    fn a_ratio_is_written_as_short_as_it_reads_back() {
        let text = example().to_toml();
        assert!(text.contains("ratio = 0.3\n"), "{text}");
    }

    #[test]
    fn a_file_that_is_not_a_session_is_refused() {
        assert!(Session::parse("windows = [").is_err());
        assert!(Session::parse("windows = []").is_err());
        assert_eq!(
            Session::parse("version = 2"),
            Err("unknown version 2".to_owned())
        );
        assert_eq!(Session::parse("version = 1"), Ok(Session::default()));
    }

    #[test]
    fn what_cannot_be_read_is_left_out() {
        let text = r#"
            version = 1

            # No tabs: the window is left out.
            [[windows]]
            x = 10
            y = 10

            # A tab with a broken split is left out, the rest of the window stays.
            [[windows]]
            x = "left"
            width = -5
            height = 300
            active_tab = -1

            [[windows.tabs]]
            name = 7
            panes = { split = "sideways", first = {}, second = {} }

            [[windows.tabs]]
            panes = { split = "down", first = { cwd = "/tmp" } }

            [[windows.tabs]]
            name = "ok"
            panes = { cwd = "/tmp" }
        "#;
        let session = Session::parse(text).unwrap();
        assert_eq!(session.windows.len(), 1);
        let window = &session.windows[0];
        assert_eq!((window.position, window.size), (None, None));
        assert_eq!((window.active, window.fullscreen), (0, false));
        assert_eq!(window.tabs.len(), 1);
        assert_eq!(window.tabs[0].name.as_deref(), Some("ok"));
        assert_eq!(window.tabs[0].panes, *pane("/tmp"));
    }

    #[test]
    fn splits_nested_too_deep_are_not_read() {
        let mut shape = *pane("/tmp");
        for _ in 0..=MAX_DEPTH {
            shape = Shape::Split {
                axis: Axis::Vertical,
                ratio: 0.5,
                first: Box::new(shape),
                second: pane("/tmp"),
            };
        }
        assert_eq!(shape_from_table(&shape_to_table(&shape), 0), None);
    }

    #[test]
    fn a_session_is_saved_loaded_and_forgotten() {
        let directory = std::env::temp_dir().join(format!("termi-session-{}", std::process::id()));
        let path = directory.join("termi").join("session.toml");
        assert_eq!(load(&path), Session::default());

        save(&path, &example()).unwrap();
        assert_eq!(load(&path), example());
        assert!(!path.with_extension("toml.tmp").exists());

        forget(&path).unwrap();
        assert!(!path.exists());
        // Forgetting what is not there is fine.
        forget(&path).unwrap();
        fs::remove_dir_all(&directory).unwrap();
    }
}
