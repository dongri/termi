//! The menu that opens where a pane is right-clicked.

use unicode_width::UnicodeWidthStr;

use crate::action::Action;
use crate::pane::{PaneId, Rect};

// Dimensions in logical pixels.
const MIN_WIDTH: f32 = 200.0;
const PADDING_X: f32 = 12.0;
const ROW_PADDING_Y: f32 = 4.0;
/// Space above and below the rows, so that they clear the round corners.
const LIST_PADDING: f32 = 4.0;
/// Height of the space a separator takes.
const SEPARATOR_HEIGHT: f32 = 9.0;
/// Least space between an item's name and its shortcut.
const SHORTCUT_GAP: f32 = 24.0;

/// A line of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Item(&'static str, Action),
    Separator,
}

/// What the menu offers, in order.
pub const ENTRIES: &[Entry] = &[
    Entry::Item("Copy", Action::Copy),
    Entry::Item("Paste", Action::Paste),
    Entry::Item("Select All", Action::SelectAll),
    Entry::Separator,
    Entry::Item("Split Right", Action::SplitRight),
    Entry::Item("Split Down", Action::SplitDown),
    Entry::Separator,
    Entry::Item("Clear Scrollback", Action::ClearScrollback),
];

/// The open menu.
#[derive(Debug)]
pub struct ContextMenu {
    /// The pane it was opened on.
    pub pane: PaneId,
    /// Where it was opened, in physical pixels.
    pub anchor: (f32, f32),
    /// There is a selection to copy.
    pub can_copy: bool,
    /// Index into `ENTRIES` of the highlighted item.
    pub highlighted: Option<usize>,
}

impl ContextMenu {
    pub fn new(pane: PaneId, anchor: (f32, f32), can_copy: bool) -> Self {
        Self {
            pane,
            anchor,
            can_copy,
            highlighted: None,
        }
    }

    /// Whether the entry at `index` is an item that can be chosen now.
    pub fn enabled(&self, index: usize) -> bool {
        match ENTRIES.get(index) {
            Some(Entry::Item(_, Action::Copy)) => self.can_copy,
            Some(Entry::Item(..)) => true,
            Some(Entry::Separator) | None => false,
        }
    }

    /// The action of the item at `index`, if it can be chosen.
    pub fn action_at(&self, index: usize) -> Option<Action> {
        match ENTRIES.get(index) {
            Some(&Entry::Item(_, action)) if self.enabled(index) => Some(action),
            _ => None,
        }
    }

    /// Move the highlight to the next item that can be chosen, down
    /// (`forward`) or up, wrapping around.
    pub fn step(&mut self, forward: bool) {
        let count = ENTRIES.len();
        let mut index = self
            .highlighted
            .unwrap_or(if forward { count - 1 } else { 0 });
        for _ in 0..count {
            index = if forward {
                (index + 1) % count
            } else {
                (index + count - 1) % count
            };
            if self.enabled(index) {
                self.highlighted = Some(index);
                return;
            }
        }
    }
}

/// Where the menu is, in physical pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuLayout {
    pub rect: Rect,
    /// One rectangle per entry of `ENTRIES`.
    pub rows: Vec<Rect>,
    /// Space left and right of the text in every row.
    pub padding: f32,
}

impl MenuLayout {
    /// Open the menu at `anchor`, down and to the right of it, or up and to
    /// the left where the window `bounds` ends. `cell` is the size of a cell of
    /// UI text, and `shortcut_cells` the width of the widest shortcut.
    pub fn new(
        anchor: (f32, f32),
        bounds: Rect,
        scale: f32,
        cell: [f32; 2],
        shortcut_cells: usize,
    ) -> Self {
        let px = |logical: f32| (logical * scale).round();
        let [cell_width, line] = cell;
        let padding = px(PADDING_X);
        let name_cells = ENTRIES
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item(name, _) => Some(name.width()),
                Entry::Separator => None,
            })
            .max()
            .unwrap_or(0);
        let shortcut = if shortcut_cells > 0 {
            px(SHORTCUT_GAP) + shortcut_cells as f32 * cell_width
        } else {
            0.0
        };
        let width = (name_cells as f32 * cell_width + shortcut + 2.0 * padding)
            .max(px(MIN_WIDTH))
            .min(bounds.width);
        let row_height = line + 2.0 * px(ROW_PADDING_Y);
        let separator = px(SEPARATOR_HEIGHT);
        let list = px(LIST_PADDING);
        let height = 2.0 * list
            + ENTRIES
                .iter()
                .map(|entry| match entry {
                    Entry::Item(..) => row_height,
                    Entry::Separator => separator,
                })
                .sum::<f32>();

        let (anchor_x, anchor_y) = anchor;
        let x = if anchor_x + width > bounds.right() {
            anchor_x - width
        } else {
            anchor_x
        };
        let y = if anchor_y + height > bounds.bottom() {
            anchor_y - height
        } else {
            anchor_y
        };
        let x = x.min(bounds.right() - width).max(bounds.x).round();
        let y = y.min(bounds.bottom() - height).max(bounds.y).round();

        let mut top = y + list;
        let rows = ENTRIES
            .iter()
            .map(|entry| {
                let height = match entry {
                    Entry::Item(..) => row_height,
                    Entry::Separator => separator,
                };
                let row = Rect::new(x, top, width, height);
                top += height;
                row
            })
            .collect();
        Self {
            rect: Rect::new(x, y, width, height),
            rows,
            padding,
        }
    }

    /// The entry at a point: `Some(None)` for a point in the menu but on no
    /// entry, `None` outside the menu.
    pub fn hit(&self, x: f32, y: f32) -> Option<Option<usize>> {
        if !self.rect.contains(x, y) {
            return None;
        }
        Some(self.rows.iter().position(|row| row.contains(x, y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(can_copy: bool) -> ContextMenu {
        ContextMenu::new(PaneId::next(), (0.0, 0.0), can_copy)
    }

    #[test]
    fn copy_needs_a_selection() {
        assert_eq!(menu(false).action_at(0), None);
        assert_eq!(menu(true).action_at(0), Some(Action::Copy));
        assert_eq!(menu(false).action_at(1), Some(Action::Paste));
        // Separators are never chosen.
        assert_eq!(menu(true).action_at(3), None);
    }

    #[test]
    fn the_highlight_skips_what_cannot_be_chosen() {
        let mut menu = menu(false);
        menu.step(true);
        assert_eq!(menu.highlighted, Some(1));
        menu.step(true);
        menu.step(true);
        // Over the separator.
        assert_eq!(menu.highlighted, Some(4));
        menu.step(false);
        assert_eq!(menu.highlighted, Some(2));
        menu.step(false);
        // Over Copy, which is disabled, around to the end.
        menu.step(false);
        assert_eq!(menu.highlighted, Some(ENTRIES.len() - 1));
        let mut menu = self::menu(true);
        menu.step(false);
        assert_eq!(menu.highlighted, Some(ENTRIES.len() - 1));
    }

    #[test]
    fn the_menu_opens_beside_the_pointer_and_stays_in_the_window() {
        let bounds = Rect::new(0.0, 0.0, 1000.0, 600.0);
        let cell = [8.0, 16.0];
        let layout = MenuLayout::new((100.0, 50.0), bounds, 1.0, cell, 3);
        assert_eq!((layout.rect.x, layout.rect.y), (100.0, 50.0));
        assert_eq!(layout.rect.width, 200.0);
        assert_eq!(layout.rows.len(), ENTRIES.len());
        assert_eq!(layout.rows[0].y, 54.0);
        assert_eq!(
            layout.rect.bottom(),
            layout.rows.last().unwrap().bottom() + 4.0
        );

        // Near the bottom right corner it opens up and to the left.
        let layout = MenuLayout::new((990.0, 590.0), bounds, 1.0, cell, 3);
        assert_eq!(layout.rect.right(), 990.0);
        assert_eq!(layout.rect.bottom(), 590.0);
    }

    #[test]
    fn clicks_find_their_entry() {
        let bounds = Rect::new(0.0, 0.0, 1000.0, 600.0);
        let layout = MenuLayout::new((100.0, 50.0), bounds, 1.0, [8.0, 16.0], 3);
        let (x, y) = layout.rows[1].center();
        assert_eq!(layout.hit(x, y), Some(Some(1)));
        assert_eq!(layout.hit(x, layout.rect.y + 1.0), Some(None));
        assert_eq!(layout.hit(10.0, 10.0), None);
    }
}
