//! Settings: one TOML file in which every item is optional.

pub mod watch;

use std::fmt::Display;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::keybind::Binding;
use crate::platform;

/// Font size limits in logical pixels.
pub const FONT_SIZE_RANGE: (f32, f32) = (6.0, 72.0);
const LINE_HEIGHT_RANGE: (f32, f32) = (0.8, 3.0);
const PADDING_RANGE: (f32, f32) = (0.0, 100.0);
const OPACITY_RANGE: (f32, f32) = (0.0, 1.0);
const MAX_SCROLLBACK: i64 = 1_000_000;

/// Which built-in theme to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    /// The light or the dark theme, whichever the OS is set to.
    Auto,
    Dark,
    Light,
}

/// Shape of the cursor when the application does not ask for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorStyle {
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Font family. Empty means the OS default (see `platform::DEFAULT_FONTS`).
    pub font: String,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// Line height as a multiple of the font size.
    pub line_height: f32,
    pub theme: ThemeChoice,
    /// How opaque the background is: 1.0 hides what is behind the window.
    pub opacity: f32,
    /// Blur what shows through a translucent window (macOS and KDE Wayland).
    pub blur: bool,
    /// Space between the pane edge and the text, in logical pixels.
    pub padding: f32,
    pub cursor_style: CursorStyle,
    /// Blink the cursor.
    pub cursor_blink: bool,
    /// Shell to run. Empty means the user's login shell.
    pub shell: String,
    /// Number of scrollback lines.
    pub scrollback: usize,
    /// Copy to the clipboard as soon as a selection is made.
    pub copy_on_select: bool,
    /// macOS: Option sends Meta (an ESC prefix) instead of composing characters.
    pub option_as_meta: bool,
    /// Open the windows, tabs and panes of the last run again at startup.
    pub restore_session: bool,
    /// Tell in the window title which process keeps the CPU busy, and how the
    /// programs in the tabs out of sight are doing.
    pub title_status: bool,
    /// Changes to the built-in key bindings, in the order they are applied.
    pub keybinds: Vec<Binding>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            font: String::new(),
            font_size: 14.0,
            line_height: 1.2,
            theme: ThemeChoice::Auto,
            opacity: 1.0,
            blur: true,
            padding: 12.0,
            cursor_style: CursorStyle::Block,
            cursor_blink: true,
            shell: String::new(),
            scrollback: 10_000,
            copy_on_select: false,
            option_as_meta: false,
            restore_session: true,
            title_status: true,
            keybinds: Vec::new(),
        }
    }
}

/// Where the settings file is: `$XDG_CONFIG_HOME/termi/config.toml` or
/// `~/.config/termi/config.toml`, on Windows `%APPDATA%\termi\config.toml`.
pub fn path() -> Option<PathBuf> {
    Some(platform::config_dir()?.join("termi").join("config.toml"))
}

/// The settings file a new user starts from: every setting at its default,
/// with a comment.
const EXAMPLE: &str = include_str!("../../config/termi.example.toml");

/// Make sure the settings file exists: without one, write the example. A file
/// that is there is left alone.
pub fn create(path: &Path) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    match fs::File::create_new(path) {
        Ok(mut file) => file.write_all(EXAMPLE.as_bytes()),
        Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err),
    }
}

/// Settings read from the file, and what was wrong with it. Every problem
/// costs only the setting it is about, which keeps its default.
pub struct Loaded {
    pub config: Config,
    pub problems: Vec<String>,
}

/// Read the settings file. Without a file the defaults apply. A file that
/// cannot be read at all leaves `current` (the settings in use) as they are.
pub fn load(path: &Path, current: &Config) -> Loaded {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Loaded {
                config: Config::default(),
                problems: Vec::new(),
            };
        }
        Err(err) => {
            return Loaded {
                config: current.clone(),
                problems: vec![format!("cannot read the file: {err}")],
            };
        }
    };
    match parse(&text) {
        Ok(loaded) => loaded,
        Err(problem) => Loaded {
            config: current.clone(),
            problems: vec![problem],
        },
    }
}

/// Read settings from TOML. `Err` if the text is not TOML at all.
pub fn parse(text: &str) -> Result<Loaded, String> {
    let mut table: Table = text.parse().map_err(|err: toml::de::Error| {
        // The message without the excerpt of the file that `Display` adds.
        let line = err
            .span()
            .map(|span| 1 + text[..span.start.min(text.len())].matches('\n').count());
        match line {
            Some(line) => format!("line {line}: {}", err.message()),
            None => err.message().to_owned(),
        }
    })?;
    let mut reader = Reader {
        table: &mut table,
        problems: Vec::new(),
    };
    let defaults = Config::default();
    let mut config = Config {
        font: reader.string("font").unwrap_or(defaults.font),
        font_size: reader
            .number("font_size", FONT_SIZE_RANGE)
            .unwrap_or(defaults.font_size),
        line_height: reader
            .number("line_height", LINE_HEIGHT_RANGE)
            .unwrap_or(defaults.line_height),
        theme: reader
            .choice(
                "theme",
                &[
                    ("auto", ThemeChoice::Auto),
                    ("termi-dark", ThemeChoice::Dark),
                    ("termi-light", ThemeChoice::Light),
                ],
            )
            .unwrap_or(defaults.theme),
        opacity: reader
            .number("opacity", OPACITY_RANGE)
            .unwrap_or(defaults.opacity),
        blur: reader.boolean("blur").unwrap_or(defaults.blur),
        padding: reader
            .number("padding", PADDING_RANGE)
            .unwrap_or(defaults.padding),
        cursor_style: reader
            .choice(
                "cursor_style",
                &[
                    ("block", CursorStyle::Block),
                    ("bar", CursorStyle::Bar),
                    ("underline", CursorStyle::Underline),
                ],
            )
            .unwrap_or(defaults.cursor_style),
        cursor_blink: reader
            .boolean("cursor_blink")
            .unwrap_or(defaults.cursor_blink),
        shell: reader.string("shell").unwrap_or(defaults.shell),
        scrollback: reader.scrollback().unwrap_or(defaults.scrollback),
        copy_on_select: reader
            .boolean("copy_on_select")
            .unwrap_or(defaults.copy_on_select),
        option_as_meta: reader
            .boolean("option_as_meta")
            .unwrap_or(defaults.option_as_meta),
        restore_session: reader
            .boolean("restore_session")
            .unwrap_or(defaults.restore_session),
        title_status: reader
            .boolean("title_status")
            .unwrap_or(defaults.title_status),
        keybinds: Vec::new(),
    };
    config.keybinds = reader.keybinds();

    let Reader {
        table,
        mut problems,
    } = reader;
    // Whatever is left was not asked for above.
    problems.extend(table.keys().map(|key| format!("unknown setting `{key}`")));
    Ok(Loaded { config, problems })
}

/// Takes settings out of the table, noting the ones that cannot be used.
struct Reader<'a> {
    table: &'a mut Table,
    problems: Vec<String>,
}

impl Reader<'_> {
    fn problem(&mut self, key: &str, expected: impl Display) {
        self.problems.push(format!("{key}: expected {expected}"));
    }

    fn string(&mut self, key: &str) -> Option<String> {
        match self.table.remove(key)? {
            Value::String(text) => Some(text),
            _ => {
                self.problem(key, "text in quotes");
                None
            }
        }
    }

    fn boolean(&mut self, key: &str) -> Option<bool> {
        match self.table.remove(key)? {
            Value::Boolean(value) => Some(value),
            _ => {
                self.problem(key, "true or false");
                None
            }
        }
    }

    fn number(&mut self, key: &str, (min, max): (f32, f32)) -> Option<f32> {
        let number = match self.table.remove(key)? {
            Value::Integer(value) => Some(value as f32),
            Value::Float(value) => Some(value as f32),
            _ => None,
        };
        let number = number.filter(|number| (min..=max).contains(number));
        if number.is_none() {
            self.problem(key, format_args!("a number from {min} to {max}"));
        }
        number
    }

    fn scrollback(&mut self) -> Option<usize> {
        let lines = match self.table.remove("scrollback")? {
            Value::Integer(lines) if (0..=MAX_SCROLLBACK).contains(&lines) => {
                usize::try_from(lines).ok()
            }
            _ => None,
        };
        if lines.is_none() {
            self.problem(
                "scrollback",
                format_args!("a whole number from 0 to {MAX_SCROLLBACK}"),
            );
        }
        lines
    }

    fn choice<T: Copy>(&mut self, key: &str, choices: &[(&str, T)]) -> Option<T> {
        let value = self.table.remove(key)?;
        let chosen = value
            .as_str()
            .and_then(|name| choices.iter().find(|(choice, _)| *choice == name))
            .map(|&(_, value)| value);
        if chosen.is_none() {
            let names: Vec<String> = choices
                .iter()
                .map(|(name, _)| format!("\"{name}\""))
                .collect();
            self.problem(key, names.join(", "));
        }
        chosen
    }

    fn keybinds(&mut self) -> Vec<Binding> {
        let entries = match self.table.remove("keybinds") {
            None => return Vec::new(),
            Some(Value::Table(entries)) => entries,
            Some(_) => {
                self.problem("keybinds", "a [keybinds] table");
                return Vec::new();
            }
        };
        let mut bindings = Vec::new();
        for (keys, action) in entries {
            let parsed = action
                .as_str()
                .ok_or_else(|| "expected an action name in quotes".to_owned())
                .and_then(|action| Binding::parse(&keys, action));
            match parsed {
                Ok(binding) => bindings.push(binding),
                Err(problem) => self
                    .problems
                    .push(format!("keybinds: \"{keys}\": {problem}")),
            }
        }
        bindings
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::Action;

    fn parsed(text: &str) -> Loaded {
        parse(text).unwrap()
    }

    #[test]
    fn an_empty_file_gives_the_defaults() {
        let loaded = parsed("");
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.problems.is_empty());
    }

    #[test]
    fn the_example_file_is_valid_and_spells_out_the_defaults() {
        let loaded = parsed(EXAMPLE);
        assert_eq!(loaded.problems, Vec::<String>::new());
        assert_eq!(loaded.config, Config::default());
    }

    #[test]
    fn settings_are_read() {
        let loaded = parsed(
            r#"
            font = "JetBrains Mono"
            font_size = 15.5
            line_height = 1
            theme = "termi-light"
            opacity = 0.9
            blur = false
            padding = 8
            cursor_style = "bar"
            cursor_blink = false
            shell = "/bin/bash"
            scrollback = 5000
            copy_on_select = true
            option_as_meta = true
            restore_session = false

            [keybinds]
            "cmd+shift+k" = "clear_scrollback"
            "cmd+d" = "none"
            "#,
        );
        assert_eq!(loaded.problems, Vec::<String>::new());
        let config = loaded.config;
        assert_eq!(config.font, "JetBrains Mono");
        assert_eq!(
            (config.font_size, config.line_height, config.padding),
            (15.5, 1.0, 8.0)
        );
        assert_eq!((config.theme, config.opacity), (ThemeChoice::Light, 0.9));
        assert_eq!(config.cursor_style, CursorStyle::Bar);
        assert!(!config.cursor_blink && !config.blur);
        assert!(config.copy_on_select && config.option_as_meta);
        assert!(!config.restore_session);
        assert_eq!(
            (config.shell.as_str(), config.scrollback),
            ("/bin/bash", 5000)
        );
        assert_eq!(
            config.keybinds,
            [
                Binding::parse("cmd+d", "none").unwrap(),
                Binding::parse("cmd+shift+k", "clear_scrollback").unwrap(),
            ]
        );
        assert_eq!(config.keybinds[1].action, Some(Action::ClearScrollback));
    }

    #[test]
    fn a_bad_value_costs_only_its_own_setting() {
        let loaded = parsed(
            r#"
            font_size = 500
            line_height = "tall"
            theme = "solarized"
            opacity = 1.5
            padding = 20
            cursor_style = "beam"
            scrollback = -1
            cursor_blink = "yes"
            fnt = "Menlo"

            [keybinds]
            "hyper+x" = "copy"
            "cmd+x" = "fly"
            "cmd+y" = 3
            "cmd+k" = "paste"
            "#,
        );
        let defaults = Config::default();
        let config = loaded.config;
        assert_eq!(config.font_size, defaults.font_size);
        assert_eq!(config.line_height, defaults.line_height);
        assert_eq!(
            (config.theme, config.opacity),
            (defaults.theme, defaults.opacity)
        );
        assert_eq!(config.padding, 20.0);
        assert_eq!(config.cursor_style, defaults.cursor_style);
        assert_eq!(config.scrollback, defaults.scrollback);
        assert_eq!(config.cursor_blink, defaults.cursor_blink);
        assert_eq!(config.keybinds, [Binding::parse("cmd+k", "paste").unwrap()]);
        assert_eq!(
            loaded.problems,
            [
                "font_size: expected a number from 6 to 72",
                "line_height: expected a number from 0.8 to 3",
                "theme: expected \"auto\", \"termi-dark\", \"termi-light\"",
                "opacity: expected a number from 0 to 1",
                "cursor_style: expected \"block\", \"bar\", \"underline\"",
                "cursor_blink: expected true or false",
                "scrollback: expected a whole number from 0 to 1000000",
                "keybinds: \"cmd+x\": unknown action `fly`",
                "keybinds: \"cmd+y\": expected an action name in quotes",
                "keybinds: \"hyper+x\": cannot read this key combination",
                "unknown setting `fnt`",
            ]
        );
    }

    #[test]
    fn text_that_is_not_toml_is_refused_with_its_line() {
        let Err(problem) = parse("font_size = 14\nfont = \n") else {
            panic!("parsed");
        };
        assert!(problem.starts_with("line 2: "), "{problem}");
    }

    #[test]
    fn the_file_is_created_from_the_example_and_never_overwritten() {
        let directory = std::env::temp_dir().join(format!("termi-test-{}", std::process::id()));
        let path = directory.join("termi").join("config.toml");
        create(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), EXAMPLE);

        fs::write(&path, "font_size = 20\n").unwrap();
        create(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "font_size = 20\n");
        assert_eq!(load(&path, &Config::default()).config.font_size, 20.0);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_missing_file_means_defaults_and_an_unreadable_one_changes_nothing() {
        let current = Config {
            font_size: 20.0,
            ..Config::default()
        };
        let missing = load(Path::new("/nonexistent/termi/config.toml"), &current);
        assert_eq!(missing.config, Config::default());
        assert!(missing.problems.is_empty());

        // A directory cannot be read as a file.
        let unreadable = load(Path::new("/"), &current);
        assert_eq!(unreadable.config, current);
        assert_eq!(unreadable.problems.len(), 1);
    }
}
