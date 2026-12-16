//! Everything the user can ask the app to do, from a key binding or the
//! command palette.

use crate::pane::tree::Direction;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Copy,
    Paste,
    /// Select everything in the focused pane, scrollback included.
    SelectAll,
    FontSizeUp,
    FontSizeDown,
    FontSizeReset,
    ScrollPageUp,
    ScrollPageDown,
    /// Split the focused pane; the new pane opens on the right.
    SplitRight,
    /// Split the focused pane; the new pane opens below.
    SplitDown,
    FocusPane(Direction),
    /// Focus the pane after the focused one in reading order, wrapping around.
    FocusNextPane,
    FocusPreviousPane,
    /// Move the divider next to the focused pane.
    ResizePane(Direction),
    /// Let the focused pane fill the window, or go back to the split view.
    ToggleZoom,
    /// Close the focused pane; the last pane takes its tab along, and the last
    /// tab its window.
    ClosePane,
    NewTab,
    NextTab,
    PreviousTab,
    /// Switch to a tab by position, counting from 0.
    SelectTab(usize),
    LastTab,
    NewWindow,
    /// Open the search bar for the focused pane.
    Search,
    /// Open or close the list of all actions.
    CommandPalette,
    /// Forget the lines that scrolled off the top of the focused pane.
    ClearScrollback,
    /// Open the settings file in an editor, creating it first if there is none.
    OpenConfig,
    /// Open every setting of this version at its default in an editor.
    OpenDefaultConfig,
    /// Close every window and end the app, asking first if programs are
    /// running.
    Quit,
}

/// Every action by the name the command palette shows, in the order it lists
/// them while nothing is typed.
pub const COMMANDS: &[(&str, Action)] = &[
    ("New tab", Action::NewTab),
    ("New window", Action::NewWindow),
    ("Close pane", Action::ClosePane),
    ("Next tab", Action::NextTab),
    ("Previous tab", Action::PreviousTab),
    ("Split right", Action::SplitRight),
    ("Split down", Action::SplitDown),
    ("Toggle pane zoom", Action::ToggleZoom),
    ("Focus pane left", Action::FocusPane(Direction::Left)),
    ("Focus pane right", Action::FocusPane(Direction::Right)),
    ("Focus pane up", Action::FocusPane(Direction::Up)),
    ("Focus pane down", Action::FocusPane(Direction::Down)),
    ("Focus next pane", Action::FocusNextPane),
    ("Focus previous pane", Action::FocusPreviousPane),
    ("Resize pane left", Action::ResizePane(Direction::Left)),
    ("Resize pane right", Action::ResizePane(Direction::Right)),
    ("Resize pane up", Action::ResizePane(Direction::Up)),
    ("Resize pane down", Action::ResizePane(Direction::Down)),
    ("Find", Action::Search),
    ("Copy", Action::Copy),
    ("Paste", Action::Paste),
    ("Select all", Action::SelectAll),
    ("Clear scrollback", Action::ClearScrollback),
    ("Increase font size", Action::FontSizeUp),
    ("Decrease font size", Action::FontSizeDown),
    ("Reset font size", Action::FontSizeReset),
    ("Scroll page up", Action::ScrollPageUp),
    ("Scroll page down", Action::ScrollPageDown),
    ("Open config file", Action::OpenConfig),
    ("Open default config", Action::OpenDefaultConfig),
    ("Quit", Action::Quit),
    ("Go to tab 1", Action::SelectTab(0)),
    ("Go to tab 2", Action::SelectTab(1)),
    ("Go to tab 3", Action::SelectTab(2)),
    ("Go to tab 4", Action::SelectTab(3)),
    ("Go to tab 5", Action::SelectTab(4)),
    ("Go to tab 6", Action::SelectTab(5)),
    ("Go to tab 7", Action::SelectTab(6)),
    ("Go to tab 8", Action::SelectTab(7)),
    ("Go to tab 9", Action::SelectTab(8)),
    ("Go to last tab", Action::LastTab),
];

/// Name of the one action the palette does not list: opening itself.
const COMMAND_PALETTE: &str = "command_palette";

impl Action {
    /// The action written as `name` in the settings file: its palette name in
    /// lowercase with `_` for spaces, such as `split_right` or `go_to_tab_1`.
    pub fn named(name: &str) -> Option<Self> {
        if name == COMMAND_PALETTE {
            return Some(Self::CommandPalette);
        }
        COMMANDS
            .iter()
            .find(|(command, _)| {
                command.len() == name.len()
                    && command.bytes().zip(name.bytes()).all(|(shown, written)| {
                        written
                            == if shown == b' ' {
                                b'_'
                            } else {
                                shown.to_ascii_lowercase()
                            }
                    })
            })
            .map(|&(_, action)| action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_are_named_after_their_commands() {
        assert_eq!(Action::named("split_right"), Some(Action::SplitRight));
        assert_eq!(Action::named("go_to_tab_3"), Some(Action::SelectTab(2)));
        assert_eq!(Action::named("go_to_last_tab"), Some(Action::LastTab));
        assert_eq!(
            Action::named("focus_next_pane"),
            Some(Action::FocusNextPane)
        );
        assert_eq!(Action::named("find"), Some(Action::Search));
        assert_eq!(
            Action::named("clear_scrollback"),
            Some(Action::ClearScrollback)
        );
        assert_eq!(Action::named("open_config_file"), Some(Action::OpenConfig));
        assert_eq!(
            Action::named("open_default_config"),
            Some(Action::OpenDefaultConfig)
        );
        assert_eq!(Action::named("select_all"), Some(Action::SelectAll));
        assert_eq!(Action::named("quit"), Some(Action::Quit));
        assert_eq!(
            Action::named("command_palette"),
            Some(Action::CommandPalette)
        );
        assert_eq!(Action::named("Split right"), None);
        assert_eq!(Action::named("split"), None);
        assert_eq!(Action::named(""), None);
    }
}
