//! The command palette: every action by name, filtered by fuzzy search.

use crate::action::{Action, COMMANDS};
use crate::pane::Rect;

/// Candidates shown at once.
pub const VISIBLE_ROWS: usize = 8;

// Dimensions in logical pixels.
const WIDTH: f32 = 560.0;
/// Distance from the tab bar, and at least from the window's sides.
const MARGIN: f32 = 20.0;
const PADDING_X: f32 = 14.0;
const INPUT_PADDING_Y: f32 = 10.0;
const ROW_PADDING_Y: f32 = 7.0;
/// Space above and below the list, so that the rows clear the round corners.
const LIST_PADDING: f32 = 4.0;

/// How well `query` matches `name`: every character of the query has to
/// appear in order, ignoring case. Runs of consecutive characters and matches
/// at the start of a word score higher. `None` if it does not match.
fn score(name: &str, query: &str) -> Option<i32> {
    let name: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
    let query: Vec<char> = query
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let Some(&first) = query.first() else {
        return Some(0);
    };
    // The query may start at any occurrence of its first character (`tab` in
    // `Next tab` should start at the second `t`); take the best.
    (0..name.len())
        .filter(|&start| name[start] == first)
        .filter_map(|start| score_from(&name, &query, start))
        .max()
}

/// Score of matching `query` against `name` from `start` on, taking each
/// character at its first occurrence.
fn score_from(name: &[char], query: &[char], start: usize) -> Option<i32> {
    let mut wanted = query.iter().peekable();
    let mut total = 0;
    let mut run = 0;
    for (index, ch) in name.iter().enumerate().skip(start) {
        if wanted.peek() == Some(&ch) {
            wanted.next();
            run += 1;
            let word_start = index == 0 || name[index - 1] == ' ';
            // Each character of a run is worth more than the one before.
            total += 1 + 2 * (run - 1) + if word_start { 4 } else { 0 };
        } else {
            run = 0;
        }
    }
    wanted.peek().is_none().then_some(total)
}

/// State of the open palette.
#[derive(Debug)]
pub struct Palette {
    query: String,
    /// Indices into `COMMANDS` of the candidates, best first.
    results: Vec<usize>,
    /// Index into `results` of the highlighted candidate.
    selected: usize,
    /// Index into `results` of the first candidate shown.
    first: usize,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            query: String::new(),
            results: (0..COMMANDS.len()).collect(),
            selected: 0,
            first: 0,
        }
    }
}

impl Palette {
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn set_query(&mut self, query: String) {
        self.query = query;
        let mut scored: Vec<(i32, usize)> = COMMANDS
            .iter()
            .enumerate()
            .filter_map(|(index, (name, _))| Some((score(name, &self.query)?, index)))
            .collect();
        // Stable: equal scores keep the order of `COMMANDS`.
        scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
        self.results = scored.into_iter().map(|(_, index)| index).collect();
        self.selected = 0;
        self.first = 0;
    }

    /// Move the highlight down (`forward`) or up, wrapping around.
    pub fn step(&mut self, forward: bool) {
        let count = self.results.len();
        if count == 0 {
            return;
        }
        self.selected = if forward {
            (self.selected + 1) % count
        } else {
            (self.selected + count - 1) % count
        };
        // Keep the highlight among the rows shown.
        if self.selected < self.first {
            self.first = self.selected;
        } else if self.selected >= self.first + VISIBLE_ROWS {
            self.first = self.selected + 1 - VISIBLE_ROWS;
        }
    }

    /// The candidates shown: name, action and whether it is highlighted.
    pub fn rows(&self) -> impl Iterator<Item = (&'static str, Action, bool)> + '_ {
        self.results
            .iter()
            .enumerate()
            .skip(self.first)
            .take(VISIBLE_ROWS)
            .map(|(position, &index)| {
                let (name, action) = COMMANDS[index];
                (name, action, position == self.selected)
            })
    }

    /// The highlighted action.
    pub fn selected(&self) -> Option<Action> {
        self.results
            .get(self.selected)
            .map(|&index| COMMANDS[index].1)
    }

    /// The action in the `row`-th row shown.
    pub fn action_at(&self, row: usize) -> Option<Action> {
        self.rows().nth(row).map(|(_, action, _)| action)
    }
}

/// Geometry of the palette, in physical pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaletteLayout {
    pub rect: Rect,
    /// The row the query is typed in.
    pub input: Rect,
    /// One rectangle per candidate shown.
    pub rows: Vec<Rect>,
    /// Space left and right of the text in every row.
    pub padding: f32,
}

/// What a point in the palette is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteHit {
    /// A candidate, counted from the first one shown.
    Row(usize),
    /// Anything else in the palette.
    Panel,
}

impl PaletteLayout {
    /// Center the palette under the tab bar, which ends at `top`, in a window
    /// `width` wide. `line` is the height of a line of UI text; a palette
    /// without candidates shows one line saying so.
    pub fn new(width: f32, top: f32, scale: f32, line: f32, rows: usize) -> Self {
        let px = |logical: f32| (logical * scale).round();
        let margin = px(MARGIN);
        let panel_width = px(WIDTH).min(width - 2.0 * margin).max(0.0);
        let x = ((width - panel_width) / 2.0).round();
        let y = top + margin;
        let input = Rect::new(x, y, panel_width, line + 2.0 * px(INPUT_PADDING_Y));
        let row_height = line + 2.0 * px(ROW_PADDING_Y);
        let list_top = input.bottom() + px(LIST_PADDING);
        let rows: Vec<Rect> = (0..rows.max(1))
            .map(|row| {
                Rect::new(
                    x,
                    list_top + row as f32 * row_height,
                    panel_width,
                    row_height,
                )
            })
            .collect();
        let bottom = list_top + rows.len() as f32 * row_height + px(LIST_PADDING);
        Self {
            rect: Rect::new(x, y, panel_width, bottom - y),
            input,
            rows,
            padding: px(PADDING_X),
        }
    }

    /// What is at a point. `None` outside the palette.
    pub fn hit(&self, x: f32, y: f32) -> Option<PaletteHit> {
        if !self.rect.contains(x, y) {
            return None;
        }
        let row = self.rows.iter().position(|row| row.contains(x, y));
        Some(row.map_or(PaletteHit::Panel, PaletteHit::Row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::tree::Direction;

    fn names(palette: &Palette) -> Vec<&'static str> {
        palette.rows().map(|(name, _, _)| name).collect()
    }

    #[test]
    fn every_action_is_listed_once() {
        for (index, (name, action)) in COMMANDS.iter().enumerate() {
            let same = |other: &(&str, Action)| other.0 == *name || other.1 == *action;
            assert!(
                !COMMANDS[..index].iter().any(same),
                "{name} is listed twice"
            );
        }
        // Nothing is left out: this fails to compile when an action is added,
        // which is the reminder to list it above.
        for (_, action) in COMMANDS {
            match action {
                Action::Copy
                | Action::Paste
                | Action::SelectAll
                | Action::FontSizeUp
                | Action::FontSizeDown
                | Action::FontSizeReset
                | Action::ScrollPageUp
                | Action::ScrollPageDown
                | Action::SplitRight
                | Action::SplitDown
                | Action::FocusPane(_)
                | Action::FocusNextPane
                | Action::FocusPreviousPane
                | Action::ResizePane(_)
                | Action::ToggleZoom
                | Action::ClosePane
                | Action::NewTab
                | Action::NextTab
                | Action::PreviousTab
                | Action::SelectTab(_)
                | Action::LastTab
                | Action::NewWindow
                | Action::Search
                | Action::ClearScrollback
                | Action::OpenConfig
                | Action::OpenDefaultConfig
                | Action::Quit => (),
                Action::CommandPalette => panic!("the palette does not list itself"),
            }
        }
        let has = |action| COMMANDS.iter().any(|(_, listed)| *listed == action);
        for direction in [
            Direction::Left,
            Direction::Right,
            Direction::Up,
            Direction::Down,
        ] {
            assert!(has(Action::FocusPane(direction)));
            assert!(has(Action::ResizePane(direction)));
        }
        assert!((0..9).all(|tab| has(Action::SelectTab(tab))));
    }

    #[test]
    fn an_empty_query_lists_everything_in_order() {
        let palette = Palette::default();
        assert_eq!(palette.rows().count(), VISIBLE_ROWS);
        assert_eq!(names(&palette)[..2], ["New tab", "New window"]);
        assert_eq!(palette.selected(), Some(Action::NewTab));
    }

    #[test]
    fn the_query_is_matched_fuzzily() {
        let mut palette = Palette::default();
        palette.set_query("split".to_owned());
        // Equally good matches keep the order of the list.
        assert_eq!(names(&palette), ["Split right", "Split down"]);

        // Initials of the words.
        palette.set_query("sr".to_owned());
        assert_eq!(names(&palette)[0], "Split right");
        palette.set_query("fpl".to_owned());
        assert_eq!(names(&palette)[0], "Focus pane left");

        // Case and spaces do not matter.
        palette.set_query("ZOOM ".to_owned());
        assert_eq!(names(&palette), ["Toggle pane zoom"]);
        palette.set_query("new tab".to_owned());
        assert_eq!(names(&palette)[0], "New tab");

        // The best place to start counts, not the first.
        palette.set_query("tab".to_owned());
        assert_eq!(
            names(&palette)[..4],
            ["New tab", "Next tab", "Previous tab", "Go to tab 1"]
        );

        palette.set_query("xyz".to_owned());
        assert_eq!(palette.rows().count(), 0);
        assert_eq!(palette.selected(), None);
    }

    #[test]
    fn a_whole_word_beats_scattered_letters() {
        assert!(score("Copy", "copy") > score("Close pane", "cp"));
        assert!(score("Paste", "paste") > score("Split pane", "paste"));
        assert_eq!(score("Paste", "pastes"), None);
    }

    #[test]
    fn the_highlight_wraps_and_scrolls_the_list() {
        let mut palette = Palette::default();
        palette.step(false);
        // From the first candidate up to the last one, which scrolls into view.
        assert_eq!(palette.selected(), Some(Action::LastTab));
        let shown = names(&palette);
        assert_eq!(shown.len(), VISIBLE_ROWS);
        assert_eq!(shown[VISIBLE_ROWS - 1], "Go to last tab");
        assert!(palette.rows().last().unwrap().2);

        palette.step(true);
        assert_eq!(palette.selected(), Some(Action::NewTab));
        assert_eq!(names(&palette)[0], "New tab");
        for _ in 0..VISIBLE_ROWS {
            palette.step(true);
        }
        // One past the eighth row: the list moved by one.
        assert_eq!(names(&palette)[0], "New window");
        assert_eq!(palette.action_at(VISIBLE_ROWS - 1), palette.selected());
    }

    #[test]
    fn the_palette_is_centered_under_the_tab_bar() {
        let layout = PaletteLayout::new(900.0, 36.0, 1.0, 16.0, 3);
        // 16 + 2 * 10 for the input, 4 + 3 * (16 + 2 * 7) + 4 for the list.
        assert_eq!(layout.rect, Rect::new(170.0, 56.0, 560.0, 134.0));
        assert_eq!(layout.input, Rect::new(170.0, 56.0, 560.0, 36.0));
        assert_eq!(layout.rows[0], Rect::new(170.0, 96.0, 560.0, 30.0));
        assert_eq!(layout.rows[2].bottom(), 186.0);

        assert_eq!(layout.hit(200.0, 100.0), Some(PaletteHit::Row(0)));
        assert_eq!(layout.hit(200.0, 160.0), Some(PaletteHit::Row(2)));
        assert_eq!(layout.hit(200.0, 70.0), Some(PaletteHit::Panel));
        assert_eq!(layout.hit(100.0, 100.0), None);

        // A narrow window leaves a margin on both sides; no candidates leave
        // room for one line of text.
        let narrow = PaletteLayout::new(400.0, 36.0, 1.0, 16.0, 0);
        assert_eq!(narrow.rect.x, 20.0);
        assert_eq!(narrow.rect.width, 360.0);
        assert_eq!(narrow.rows.len(), 1);
    }
}
