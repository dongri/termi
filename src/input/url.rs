//! URLs in a terminal's text, for opening with a click. They are found with
//! `alacritty_terminal`'s regex search, on the line under the pointer only.

use alacritty_terminal::index::{Boundary, Direction, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};

/// Web addresses only: anything else a program prints (`file:`, custom
/// schemes) could start an application when opened. The characters are the
/// ones RFC 3986 allows, so a URL ends where Japanese text continues.
const PATTERN: &str = r"(?i)https?://[a-z0-9\-._~:/?#\[\]@!$&'()*+,;=%]+";

/// A URL on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The cells it covers.
    pub range: Match,
    pub url: String,
}

/// Finds URLs. The regex is compiled when first needed.
#[derive(Default)]
pub struct UrlFinder {
    regex: Option<RegexSearch>,
}

impl UrlFinder {
    /// The URL that covers the cell at `point`.
    pub fn at<T>(&mut self, term: &Term<T>, point: Point) -> Option<Link> {
        if self.regex.is_none() {
            self.regex = RegexSearch::new(PATTERN)
                .inspect_err(|err| log::warn!("cannot build the URL pattern: {err}"))
                .ok();
        }
        let regex = self.regex.as_mut()?;
        // A long URL continues on the next row; search the whole wrapped line.
        let start = term.line_search_left(point);
        let end = term.line_search_right(point);
        for found in RegexIter::new(start, end, Direction::Right, term, regex) {
            if *found.start() > point {
                break;
            }
            if *found.end() < point {
                continue;
            }
            let text = term.bounds_to_string(*found.start(), *found.end());
            let url = trim(&text);
            // Every character is ASCII, so one byte is one cell.
            let end = found
                .end()
                .sub(term, Boundary::Grid, text.len() - url.len());
            return (end >= point).then(|| Link {
                range: *found.start()..=end,
                url: url.to_owned(),
            });
        }
        None
    }
}

/// Drop what follows a URL in a sentence: closing punctuation, and brackets
/// that were opened before it.
fn trim(mut url: &str) -> &str {
    loop {
        let unbalanced =
            |open: char, close: char| url.matches(close).count() > url.matches(open).count();
        let dropped = match url.chars().next_back() {
            Some('.' | ',' | ';' | ':' | '!' | '?' | '\'') => true,
            Some(')') => unbalanced('(', ')'),
            Some(']') => unbalanced('[', ']'),
            _ => false,
        };
        if !dropped {
            return url;
        }
        url = &url[..url.len() - 1];
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::index::{Column, Line};
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    use super::*;
    use crate::pane::PaneSize;

    fn term(cols: u16, text: &str) -> Term<VoidListener> {
        let size = PaneSize {
            cols,
            rows: 6,
            cell_width: 8,
            cell_height: 16,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        parser.advance(&mut term, text.as_bytes());
        term
    }

    fn url_at(term: &Term<VoidListener>, line: i32, column: usize) -> Option<String> {
        let point = Point::new(Line(line), Column(column));
        UrlFinder::default().at(term, point).map(|link| link.url)
    }

    #[test]
    fn finds_the_url_under_a_cell() {
        let term = term(60, "see https://example.com/a?b=1 and http://x.test/");
        assert_eq!(url_at(&term, 0, 0), None);
        assert_eq!(
            url_at(&term, 0, 4).as_deref(),
            Some("https://example.com/a?b=1")
        );
        assert_eq!(
            url_at(&term, 0, 28).as_deref(),
            Some("https://example.com/a?b=1")
        );
        assert_eq!(url_at(&term, 0, 29), None);
        assert_eq!(url_at(&term, 0, 40).as_deref(), Some("http://x.test/"));
        // Other schemes are not offered.
        let other = super::tests::term(60, "file:///etc/hosts ftp://x.test/ mailto:a@x.test");
        assert!((0..47).all(|column| url_at(&other, 0, column).is_none()));
    }

    #[test]
    fn punctuation_after_a_url_is_not_part_of_it() {
        let term = term(60, "(https://example.com/a_(b)), ok. https://x.test/.");
        let link = UrlFinder::default()
            .at(&term, Point::new(Line(0), Column(5)))
            .unwrap();
        assert_eq!(link.url, "https://example.com/a_(b)");
        assert_eq!(link.range.end().column, Column(25));
        // The closing bracket and the comma are not clickable.
        assert_eq!(url_at(&term, 0, 26), None);
        assert_eq!(url_at(&term, 0, 35).as_deref(), Some("https://x.test/"));
    }

    #[test]
    fn a_url_ends_where_japanese_text_continues() {
        // Full-width characters take two cells: the URL starts at column 6.
        let term = term(60, "詳細はhttps://example.com/docsを参照");
        assert_eq!(
            url_at(&term, 0, 10).as_deref(),
            Some("https://example.com/docs")
        );
        assert_eq!(url_at(&term, 0, 30), None);
    }

    #[test]
    fn a_url_wrapped_over_two_rows_is_one_url() {
        let term = term(20, "go https://example.com/a/long/path now");
        let expected = Some("https://example.com/a/long/path");
        assert_eq!(url_at(&term, 0, 10).as_deref(), expected);
        assert_eq!(url_at(&term, 1, 3).as_deref(), expected);
        let link = UrlFinder::default()
            .at(&term, Point::new(Line(1), Column(3)))
            .unwrap();
        assert_eq!(*link.range.start(), Point::new(Line(0), Column(3)));
        assert_eq!(*link.range.end(), Point::new(Line(1), Column(13)));
    }
}
