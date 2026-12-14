//! Input method state: the text being composed before it is committed.

use unicode_width::UnicodeWidthChar;

/// Text the input method is composing (for example kana before conversion). It is
/// shown at the cursor but has not been sent to the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preedit {
    pub text: String,
    /// Byte range of the input method's cursor or active clause within `text`.
    pub cursor: Option<(usize, usize)>,
}

/// One character of preedit text laid out on the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreeditCell {
    pub ch: char,
    /// Column offset from the start of the preedit text.
    pub column: usize,
    /// Columns occupied: 2 for full-width characters.
    pub cells: usize,
    /// Part of the clause being converted.
    pub active: bool,
}

impl Preedit {
    /// Lay the text out in grid columns. Returns the cells, the total width, and
    /// the column offset of the caret (`None` when the input method hides it).
    pub fn layout(&self) -> (Vec<PreeditCell>, usize, Option<usize>) {
        let (start, end) = self.cursor.unwrap_or((usize::MAX, usize::MAX));
        let mut cells = Vec::new();
        let mut column = 0;
        let mut caret = None;
        for (offset, ch) in self.text.char_indices() {
            if offset == end {
                caret = Some(column);
            }
            // Combining marks have no cell of their own.
            let width = ch.width().unwrap_or(0);
            if width == 0 {
                continue;
            }
            let active = start != end && (start..end).contains(&offset);
            cells.push(PreeditCell {
                ch,
                column,
                cells: width,
                active,
            });
            column += width;
        }
        if self.cursor.is_some() && end >= self.text.len() {
            caret = Some(column);
        }
        (cells, column, caret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_width_text_takes_two_columns_per_character() {
        let preedit = Preedit {
            text: "にほんgo".to_owned(),
            cursor: Some((9, 9)),
        };
        let (cells, width, caret) = preedit.layout();
        assert_eq!(width, 8);
        assert_eq!(
            cells.iter().map(|cell| cell.column).collect::<Vec<_>>(),
            [0, 2, 4, 6, 7]
        );
        assert_eq!(cells[0].cells, 2);
        assert_eq!(cells[4].cells, 1);
        // The caret sits after the three kana (9 bytes in).
        assert_eq!(caret, Some(6));
        assert!(cells.iter().all(|cell| !cell.active));
    }

    #[test]
    fn caret_at_the_end_and_hidden_caret() {
        let preedit = Preedit {
            text: "かな".to_owned(),
            cursor: Some((6, 6)),
        };
        assert_eq!(preedit.layout().2, Some(4));
        let preedit = Preedit {
            text: "かな".to_owned(),
            cursor: None,
        };
        assert_eq!(preedit.layout().2, None);
    }

    #[test]
    fn active_clause_is_marked() {
        // Converting "日本語" + "を": the first clause (9 bytes) is active.
        let preedit = Preedit {
            text: "日本語を".to_owned(),
            cursor: Some((0, 9)),
        };
        let (cells, _, caret) = preedit.layout();
        assert_eq!(
            cells.iter().map(|cell| cell.active).collect::<Vec<_>>(),
            [true, true, true, false]
        );
        assert_eq!(caret, Some(6));
    }
}
