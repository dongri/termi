//! The scrollbar along the right edge of a pane: where the view is in the
//! scrollback, and where the search matches are.

use crate::pane::Rect;

// Logical pixels.
const WIDTH: f32 = 6.0;
/// Space between the bar and the pane's right edge.
const MARGIN: f32 = 2.0;
/// Space above and below the track.
const INSET: f32 = 4.0;
/// The bar can be grabbed this far to its left, for the pointer.
const GRAB: f32 = 8.0;
const MIN_THUMB: f32 = 24.0;
const MIN_MARK: f32 = 2.0;

/// Geometry of one pane's scrollbar, in physical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Scrollbar {
    /// The full length of the bar, the thumb's range.
    pub track: Rect,
    /// The part of the bar that stands for the lines on screen.
    pub thumb: Rect,
    /// Lines above the screen.
    history: usize,
    /// Lines on the screen.
    rows: usize,
}

impl Scrollbar {
    /// Place the bar for a view scrolled `offset` lines up from the bottom.
    /// `None` when there is nothing to scroll.
    pub fn layout(
        pane: Rect,
        scale: f32,
        history: usize,
        rows: usize,
        offset: usize,
    ) -> Option<Self> {
        if history == 0 || rows == 0 {
            return None;
        }
        let px = |logical: f32| (logical * scale).round();
        let track = Rect::new(
            pane.right() - px(MARGIN) - px(WIDTH),
            pane.y + px(INSET),
            px(WIDTH),
            (pane.height - 2.0 * px(INSET)).max(0.0),
        );
        let total = (history + rows) as f32;
        let height = (track.height * rows as f32 / total)
            .max(px(MIN_THUMB))
            .min(track.height)
            .round();
        let travel = track.height - height;
        // The thumb is at the top when the view shows the oldest lines.
        let above = (history - offset.min(history)) as f32;
        let y = track.y + (travel * above / history as f32).round();
        let thumb = Rect::new(track.x, y, track.width, height);
        Some(Self {
            track,
            thumb,
            history,
            rows,
        })
    }

    /// Whether a point is on the bar, which reaches a little to the left of
    /// what is drawn.
    pub fn hit(&self, x: f32, y: f32, scale: f32) -> bool {
        x >= self.track.x - (GRAB * scale).round()
            && x < self.track.right()
            && y >= self.track.y
            && y < self.track.bottom()
    }

    /// How many lines up from the bottom the view is with the thumb's top at `y`.
    pub fn offset_at(&self, y: f32) -> usize {
        let travel = self.track.height - self.thumb.height;
        if travel <= 0.0 {
            return 0;
        }
        let above = ((y - self.track.y) / travel).clamp(0.0, 1.0);
        (self.history as f32 * (1.0 - above)).round() as usize
    }

    /// A mark for a line of the terminal, counted from the top of the screen
    /// (negative in the scrollback), at the line's place along the bar.
    pub fn mark(&self, line: i32, scale: f32) -> Rect {
        let total = (self.history + self.rows) as f32;
        let height = (self.track.height / total).max((MIN_MARK * scale).round());
        let index =
            (line + self.history as i32).clamp(0, self.history as i32 + self.rows as i32 - 1);
        let y = self.track.y
            + ((self.track.height - height) * index as f32 / (total - 1.0).max(1.0)).round();
        Rect::new(self.track.x, y, self.track.width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANE: Rect = Rect::new(100.0, 50.0, 400.0, 208.0);

    #[test]
    fn nothing_to_scroll_means_no_bar() {
        assert_eq!(Scrollbar::layout(PANE, 1.0, 0, 24, 0), None);
    }

    #[test]
    fn the_thumb_follows_the_view_through_the_scrollback() {
        // 200 px of track; 24 of 124 lines on screen is a 39 px thumb.
        let bottom = Scrollbar::layout(PANE, 1.0, 100, 24, 0).unwrap();
        assert_eq!(bottom.track, Rect::new(492.0, 54.0, 6.0, 200.0));
        assert_eq!(bottom.thumb.height, 39.0);
        assert_eq!(bottom.thumb.bottom(), bottom.track.bottom());

        let top = Scrollbar::layout(PANE, 1.0, 100, 24, 100).unwrap();
        assert_eq!(top.thumb.y, top.track.y);

        let middle = Scrollbar::layout(PANE, 1.0, 100, 24, 50).unwrap();
        assert_eq!(middle.thumb.y, 54.0 + 81.0);

        // A short view in a long history still gets a thumb one can grab.
        let tiny = Scrollbar::layout(PANE, 2.0, 10_000, 24, 0).unwrap();
        assert_eq!(tiny.thumb.height, 48.0);
    }

    #[test]
    fn dragging_the_thumb_maps_back_to_an_offset() {
        let bar = Scrollbar::layout(PANE, 1.0, 100, 24, 0).unwrap();
        assert_eq!(bar.offset_at(bar.track.y), 100);
        assert_eq!(bar.offset_at(bar.track.bottom()), 0);
        assert_eq!(bar.offset_at(bar.track.y - 50.0), 100);
        let half = bar.track.y + (bar.track.height - bar.thumb.height) / 2.0;
        assert_eq!(bar.offset_at(half), 50);
    }

    #[test]
    fn marks_line_up_with_the_lines_they_stand_for() {
        let bar = Scrollbar::layout(PANE, 1.0, 100, 24, 0).unwrap();
        let oldest = bar.mark(-100, 1.0);
        assert_eq!(oldest.y, bar.track.y);
        assert_eq!(oldest.height, 2.0);
        let newest = bar.mark(23, 1.0);
        assert_eq!(newest.bottom(), bar.track.bottom());
        assert!(bar.mark(0, 1.0).y > bar.mark(-50, 1.0).y);
        assert!(bar.hit(bar.track.x - 3.0, bar.track.y + 10.0, 1.0));
        assert!(!bar.hit(bar.track.x - 30.0, bar.track.y + 10.0, 1.0));
    }
}
