//! Search in a pane's screen and scrollback. Matching is done by
//! `alacritty_terminal`'s regex search; this module keeps the query, the list
//! of matches and which of them is the current one.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};

use crate::pane::{PaneId, Rect};

/// Matches listed at most. Past this the count ends in `+` and only the newest
/// ones can be stepped through, which keeps a query like `e` cheap.
pub const MAX_MATCHES: usize = 10_000;

// Search bar dimensions in logical pixels.
const BAR_WIDTH: f32 = 320.0;
const BAR_HEIGHT: f32 = 32.0;
/// Distance from the top and right edges of the pane.
const BAR_MARGIN: f32 = 10.0;
const BAR_PADDING: f32 = 10.0;
/// Space between the input, the count and the arrows.
const BAR_GAP: f32 = 8.0;

/// Geometry of the search bar, in physical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchBar {
    pub rect: Rect,
    /// The query is drawn from `text_x` and has to end before `text_right`.
    pub text_x: f32,
    pub text_right: f32,
    /// The count (`3/12`) and where it starts.
    pub count: String,
    pub count_x: f32,
    /// The buttons that step to the match above and below.
    pub up: Rect,
    pub down: Rect,
}

/// What a point in the search bar is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchHit {
    Up,
    Down,
    /// Anything else in the bar.
    Bar,
}

impl SearchBar {
    /// Place the bar in the top-right corner of `pane`. `cell` is the width of
    /// a character of the UI font.
    pub fn layout(pane: Rect, scale: f32, cell: f32, count: (usize, usize, bool)) -> Self {
        let px = |logical: f32| (logical * scale).round();
        let margin = px(BAR_MARGIN);
        let width = px(BAR_WIDTH).min(pane.width - 2.0 * margin).max(0.0);
        let rect = Rect::new(
            pane.right() - margin - width,
            pane.y + margin,
            width,
            px(BAR_HEIGHT),
        );
        let (padding, gap) = (px(BAR_PADDING), px(BAR_GAP));

        // From the right: `↓`, a space, `↑`, the count, then the input.
        let down_x = rect.right() - padding - cell;
        let up_x = down_x - 2.0 * cell;
        // Each button reaches half a cell past its arrow.
        let button = |x: f32| Rect::new(x - cell / 2.0, rect.y, 2.0 * cell, rect.height);
        let (current, total, more) = count;
        let count = format!("{current}/{total}{}", if more { "+" } else { "" });
        let count_x = up_x - gap - count.len() as f32 * cell;
        Self {
            rect,
            text_x: rect.x + padding,
            text_right: count_x - gap,
            count,
            count_x,
            up: button(up_x),
            down: button(down_x),
        }
    }

    /// What is at a point. `None` outside the bar.
    pub fn hit(&self, x: f32, y: f32) -> Option<SearchHit> {
        if !self.rect.contains(x, y) {
            return None;
        }
        Some(if self.up.contains(x, y) {
            SearchHit::Up
        } else if self.down.contains(x, y) {
            SearchHit::Down
        } else {
            SearchHit::Bar
        })
    }
}

pub struct Search {
    /// The pane being searched.
    pub pane: PaneId,
    query: String,
    regex: Option<RegexSearch>,
    /// The matches from top to bottom: all of them, or the last `MAX_MATCHES`.
    matches: Vec<Match>,
    /// There are more matches above the listed ones.
    truncated: bool,
    /// Index in `matches` of the match the view was last moved to.
    current: Option<usize>,
}

/// The query as a regex that matches it literally, ignoring case.
fn pattern(query: &str) -> String {
    let mut pattern = String::with_capacity(query.len() + 8);
    pattern.push_str("(?i)");
    for ch in query.chars() {
        if matches!(
            ch,
            '\\' | '.'
                | '+'
                | '*'
                | '?'
                | '('
                | ')'
                | '|'
                | '['
                | ']'
                | '{'
                | '}'
                | '^'
                | '$'
                | '#'
                | '&'
                | '-'
                | '~'
        ) {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern
}

impl Search {
    pub fn new(pane: PaneId) -> Self {
        Self {
            pane,
            query: String::new(),
            regex: None,
            matches: Vec::new(),
            truncated: false,
            current: None,
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// Position of the current match and the number of matches, for a label
    /// such as `3/12`. The flag says that the number is a lower bound.
    pub fn count(&self) -> (usize, usize, bool) {
        (
            self.current.map_or(0, |index| index + 1),
            self.matches.len(),
            self.truncated,
        )
    }

    pub fn current(&self) -> Option<&Match> {
        self.matches.get(self.current?)
    }

    /// The line each match starts on, counted from the top of the screen
    /// (negative in the scrollback), for marking them along the scrollbar.
    pub fn match_lines(&self) -> Vec<i32> {
        self.matches
            .iter()
            .map(|found| found.start().line.0)
            .collect()
    }

    /// Change the query and move to the match nearest the bottom of the view.
    pub fn set_query<T: EventListener>(&mut self, term: &mut Term<T>, query: String) {
        self.query = query;
        self.regex = if self.query.is_empty() {
            None
        } else {
            // A literal pattern always compiles, unless it is too large.
            RegexSearch::new(&pattern(&self.query))
                .inspect_err(|err| log::debug!("cannot search for {:?}: {err}", self.query))
                .ok()
        };
        self.collect(term);
        // The newest match that is on screen or above it.
        let bottom = Point::new(
            Line(term.screen_lines() as i32 - 1 - term.grid().display_offset() as i32),
            term.last_column(),
        );
        let above = self
            .matches
            .partition_point(|found| *found.start() <= bottom);
        self.current = if self.matches.is_empty() {
            None
        } else {
            Some(above.saturating_sub(1))
        };
        self.show_current(term);
    }

    /// Find the matches again after the terminal's content changed, keeping
    /// the current match where it was.
    pub fn refresh<T>(&mut self, term: &Term<T>) {
        let before = self.current().cloned();
        self.collect(term);
        self.current = match before {
            _ if self.matches.is_empty() => None,
            Some(before) => {
                // The same match, else the one before where it was.
                let after = self
                    .matches
                    .partition_point(|found| found.start() <= before.start());
                Some(after.saturating_sub(1))
            }
            None => Some(self.matches.len() - 1),
        };
    }

    /// Move to the next match down (`forward`) or up, wrapping around, and
    /// scroll it into view.
    pub fn step<T: EventListener>(&mut self, term: &mut Term<T>, forward: bool) {
        let count = self.matches.len();
        if count == 0 {
            return;
        }
        let current = self.current.unwrap_or(0);
        self.current = Some(if forward {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        });
        self.show_current(term);
    }

    /// The matches on screen, top to bottom, for highlighting. They are looked
    /// up on the spot, so they are right even while output scrolls past.
    pub fn visible<T>(&mut self, term: &Term<T>) -> Vec<Match> {
        let Some(regex) = &mut self.regex else {
            return Vec::new();
        };
        let top = Line(-(term.grid().display_offset() as i32));
        let start = Point::new(top, Column(0));
        let end = Point::new(top + (term.screen_lines() as i32 - 1), term.last_column());
        RegexIter::new(start, end, Direction::Right, term, regex).collect()
    }

    fn collect<T>(&mut self, term: &Term<T>) {
        self.matches.clear();
        self.truncated = false;
        let Some(regex) = &mut self.regex else {
            return;
        };
        let start = Point::new(term.bottommost_line(), term.last_column());
        let end = Point::new(term.topmost_line(), Column(0));
        // From the bottom up, so that the newest matches are the ones kept.
        for found in RegexIter::new(start, end, Direction::Left, term, regex) {
            if self.matches.len() == MAX_MATCHES {
                self.truncated = true;
                break;
            }
            self.matches.push(found);
        }
        self.matches.reverse();
    }

    /// Scroll so that the current match is on screen, in the middle if the
    /// view has to move.
    fn show_current<T: EventListener>(&self, term: &mut Term<T>) {
        let Some(found) = self.current() else {
            return;
        };
        let line = found.start().line.0;
        let offset = term.grid().display_offset() as i32;
        let rows = term.screen_lines() as i32;
        if (-offset..rows - offset).contains(&line) {
            return;
        }
        let wanted = (rows / 2 - line).clamp(0, term.history_size() as i32);
        term.scroll_display(Scroll::Delta(wanted - offset));
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    use super::*;
    use crate::pane::PaneSize;

    fn term(cols: u16, rows: u16, text: &str) -> Term<VoidListener> {
        let size = PaneSize {
            cols,
            rows,
            cell_width: 8,
            cell_height: 16,
        };
        let config = Config {
            scrolling_history: 10_000,
            ..Config::default()
        };
        let mut term = Term::new(config, &size, VoidListener);
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        parser.advance(&mut term, text.replace('\n', "\r\n").as_bytes());
        term
    }

    fn search(term: &mut Term<VoidListener>, query: &str) -> Search {
        let mut search = Search::new(PaneId::next());
        search.set_query(term, query.to_owned());
        search
    }

    #[test]
    fn the_query_is_matched_literally_and_without_case() {
        let mut term = term(40, 5, "Error: a.b\nerror: axb\nERROR (x)");
        assert_eq!(search(&mut term, "error").count(), (3, 3, false));
        // `.` and `(` are not regex operators here.
        assert_eq!(search(&mut term, "a.b").count(), (1, 1, false));
        assert_eq!(search(&mut term, "(x)").count(), (1, 1, false));
        assert_eq!(search(&mut term, "nothing").count(), (0, 0, false));
        assert_eq!(search(&mut term, "").count(), (0, 0, false));
    }

    #[test]
    fn full_width_text_can_be_searched() {
        let mut term = term(40, 5, "検索のテスト\nテストです");
        let mut search = search(&mut term, "テスト");
        assert_eq!(search.count(), (2, 2, false));
        let visible = search.visible(&term);
        // Columns count cells: `検索の` takes six.
        assert_eq!(visible[0].start().column, Column(6));
        assert_eq!(visible[1].start().column, Column(0));
    }

    #[test]
    fn stepping_wraps_around_and_scrolls_the_match_into_view() {
        let lines: Vec<String> = (0..100)
            .map(|n| {
                if n % 40 == 0 {
                    format!("needle {n}")
                } else {
                    format!("line {n}")
                }
            })
            .collect();
        // The text ends without a newline: 100 lines, 10 on screen.
        let mut term = term(40, 10, &lines.join("\n"));
        let mut search = search(&mut term, "needle");
        // Lines 0, 40 and 80 match; none is on screen, so the view moved to
        // the newest one.
        assert_eq!(search.count(), (3, 3, false));
        assert_eq!(search.current().unwrap().start().line, Line(-10));
        assert_eq!(term.grid().display_offset(), 15);

        search.step(&mut term, false);
        assert_eq!(search.count().0, 2);
        assert_eq!(term.grid().display_offset(), 55);
        search.step(&mut term, true);
        search.step(&mut term, true);
        assert_eq!(search.count().0, 1);
        // The oldest line is as far up as the view goes.
        assert_eq!(term.grid().display_offset(), 90);
    }

    #[test]
    fn refreshing_keeps_the_current_match() {
        let mut term = term(40, 5, "foo\nbar\nfoo\nbar");
        let mut search = search(&mut term, "foo");
        search.step(&mut term, false);
        assert_eq!(search.count(), (1, 2, false));
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        parser.advance(&mut term, b"\r\nfoo");
        search.refresh(&term);
        assert_eq!(search.count(), (1, 3, false));
    }

    #[test]
    fn only_the_newest_matches_are_listed_when_there_are_too_many() {
        let text = "e".repeat(40 * 300);
        let mut term = term(40, 10, &text);
        let search = search(&mut term, "e");
        assert_eq!(search.count(), (MAX_MATCHES, MAX_MATCHES, true));
    }

    #[test]
    fn the_bar_sits_in_the_top_right_corner_of_the_pane() {
        let pane = Rect::new(100.0, 36.0, 600.0, 400.0);
        let bar = SearchBar::layout(pane, 1.0, 8.0, (3, 12, false));
        assert_eq!(bar.rect, Rect::new(370.0, 46.0, 320.0, 32.0));
        assert_eq!(bar.count, "3/12");
        // `↓` ends 10 px from the edge; `↑` is two cells before it.
        assert_eq!(bar.down, Rect::new(668.0, 46.0, 16.0, 32.0));
        assert_eq!(bar.up, Rect::new(652.0, 46.0, 16.0, 32.0));
        assert_eq!(bar.count_x, 616.0);
        assert_eq!((bar.text_x, bar.text_right), (380.0, 608.0));

        assert_eq!(bar.hit(660.0, 60.0), Some(SearchHit::Up));
        assert_eq!(bar.hit(676.0, 60.0), Some(SearchHit::Down));
        assert_eq!(bar.hit(400.0, 60.0), Some(SearchHit::Bar));
        assert_eq!(bar.hit(400.0, 100.0), None);

        // A narrow pane gets a narrower bar, and twice the pixels at 2x.
        let narrow = SearchBar::layout(Rect::new(0.0, 0.0, 200.0, 400.0), 1.0, 8.0, (0, 0, false));
        assert_eq!(narrow.rect, Rect::new(10.0, 10.0, 180.0, 32.0));
        let retina = SearchBar::layout(Rect::new(0.0, 0.0, 1200.0, 800.0), 2.0, 16.0, (0, 0, true));
        assert_eq!(retina.rect, Rect::new(540.0, 20.0, 640.0, 64.0));
        assert_eq!(retina.count, "0/0+");
    }

    /// `cargo test --release search_speed -- --ignored --nocapture`
    #[test]
    #[ignore = "prints timings; run by hand"]
    fn search_speed() {
        use std::time::Instant;

        let lines: Vec<String> = (0..10_050)
            .map(|n| {
                format!(
                    "2026-12-13 12:{:02}:{:02} INFO  request {n} GET /api/v1/items/{} 200 in {}ms{}",
                    n / 60 % 60,
                    n % 60,
                    n * 7 % 1000,
                    n % 90,
                    if n % 500 == 0 { " webhook failed" } else { "" },
                )
            })
            .collect();
        let mut term = term(120, 40, &lines.join("\n"));
        assert_eq!(term.history_size(), 10_000);
        for query in ["webhook", "request 99", "e", "zzzz", "検索"] {
            let start = Instant::now();
            let mut search = search(&mut term, query);
            let all = start.elapsed();
            let start = Instant::now();
            let visible = search.visible(&term).len();
            println!(
                "{query:12} {:?} in {all:?}, {visible} on screen in {:?}",
                search.count(),
                start.elapsed()
            );
        }
    }
}
