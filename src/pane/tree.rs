//! PaneTree: how a window's area is divided among its panes. A binary tree whose
//! leaves are panes and whose inner nodes split a rectangle in two.

use super::{PaneId, Rect};

/// Smallest grid a split leaves to either side, while there is room for it.
const MIN_COLUMNS: f32 = 4.0;
const MIN_ROWS: f32 = 2.0;

/// How a split arranges its two halves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side: first on the left, second on the right.
    Horizontal,
    /// Stacked: first on top, second below.
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    /// The axis of the splits whose divider moves in this direction.
    pub fn axis(self) -> Axis {
        match self {
            Direction::Left | Direction::Right => Axis::Horizontal,
            Direction::Up | Direction::Down => Axis::Vertical,
        }
    }
}

/// The arrangement of a tree with a `T` for each pane, apart from the tree:
/// how a tab is saved and opened again.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape<T> {
    Pane(T),
    Split {
        axis: Axis,
        /// Share of the space given to `first`, between 0 and 1.
        ratio: f32,
        first: Box<Shape<T>>,
        second: Box<Shape<T>>,
    },
}

impl<T> Shape<T> {
    /// The same arrangement with `f` applied to each pane, in reading order.
    pub fn map<U>(self, f: &mut impl FnMut(T) -> U) -> Shape<U> {
        match self {
            Shape::Pane(pane) => Shape::Pane(f(pane)),
            Shape::Split {
                axis,
                ratio,
                first,
                second,
            } => Shape::Split {
                axis,
                ratio,
                first: Box::new(first.map(f)),
                second: Box::new(second.map(f)),
            },
        }
    }
}

#[derive(Debug)]
enum Node {
    Leaf(PaneId),
    Split {
        axis: Axis,
        /// Share of the space given to `first`, between 0 and 1.
        ratio: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}

impl Node {
    fn shape(&self) -> Shape<PaneId> {
        match self {
            Node::Leaf(id) => Shape::Pane(*id),
            Node::Split {
                axis,
                ratio,
                first,
                second,
            } => Shape::Split {
                axis: *axis,
                ratio: *ratio,
                first: Box::new(first.shape()),
                second: Box::new(second.shape()),
            },
        }
    }

    fn from_shape(shape: Shape<PaneId>) -> Self {
        match shape {
            Shape::Pane(id) => Node::Leaf(id),
            Shape::Split {
                axis,
                ratio,
                first,
                second,
            } => Node::Split {
                axis,
                // The layout keeps every pane at its smallest size anyway.
                ratio: if ratio.is_finite() {
                    ratio.clamp(0.0, 1.0)
                } else {
                    0.5
                },
                first: Box::new(Node::from_shape(*first)),
                second: Box::new(Node::from_shape(*second)),
            },
        }
    }

    fn first_leaf(&self) -> PaneId {
        match self {
            Node::Leaf(id) => *id,
            Node::Split { first, .. } => first.first_leaf(),
        }
    }

    fn last_leaf(&self) -> PaneId {
        match self {
            Node::Leaf(id) => *id,
            Node::Split { second, .. } => second.last_leaf(),
        }
    }

    /// The panes in reading order: left before right, top before bottom.
    fn leaves(&self, out: &mut Vec<PaneId>) {
        match self {
            Node::Leaf(id) => out.push(*id),
            Node::Split { first, second, .. } => {
                first.leaves(out);
                second.leaves(out);
            }
        }
    }

    fn contains(&self, id: PaneId) -> bool {
        match self {
            Node::Leaf(leaf) => *leaf == id,
            Node::Split { first, second, .. } => first.contains(id) || second.contains(id),
        }
    }

    fn count(&self) -> usize {
        match self {
            Node::Leaf(_) => 1,
            Node::Split { first, second, .. } => first.count() + second.count(),
        }
    }

    /// Replace the leaf `target` with a split holding it and `new`.
    fn split(&mut self, target: PaneId, axis: Axis, new: PaneId) -> bool {
        match self {
            Node::Leaf(id) if *id == target => {
                *self = Node::Split {
                    axis,
                    ratio: 0.5,
                    first: Box::new(Node::Leaf(target)),
                    second: Box::new(Node::Leaf(new)),
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { first, second, .. } => {
                first.split(target, axis, new) || second.split(target, axis, new)
            }
        }
    }

    /// How many equal shares the subtree needs along `axis`: panes side by
    /// side add up, panes split the other way share one.
    fn weight(&self, axis: Axis) -> f32 {
        match self {
            Node::Leaf(_) => 1.0,
            Node::Split {
                axis: own,
                first,
                second,
                ..
            } if *own == axis => first.weight(axis) + second.weight(axis),
            Node::Split { first, second, .. } => first.weight(axis).max(second.weight(axis)),
        }
    }

    /// Give every pane the same share of the space along each axis.
    fn equalize(&mut self) {
        if let Node::Split {
            axis,
            ratio,
            first,
            second,
        } = self
        {
            let (a, b) = (first.weight(*axis), second.weight(*axis));
            *ratio = a / (a + b);
            first.equalize();
            second.equalize();
        }
    }

    /// The tree without the leaf `id`: its sibling takes over the parent's space.
    /// `heir` receives the pane next to the removed one. `None` if nothing is left.
    fn without(self, id: PaneId, heir: &mut Option<PaneId>) -> Option<Node> {
        match self {
            Node::Leaf(leaf) if leaf == id => None,
            Node::Leaf(_) => Some(self),
            Node::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let first_heir = second.first_leaf();
                let second_heir = first.last_leaf();
                match (first.without(id, heir), second.without(id, heir)) {
                    (Some(first), Some(second)) => Some(Node::Split {
                        axis,
                        ratio,
                        first: Box::new(first),
                        second: Box::new(second),
                    }),
                    (None, Some(rest)) => {
                        *heir = Some(first_heir);
                        Some(rest)
                    }
                    (Some(rest), None) => {
                        *heir = Some(second_heir);
                        Some(rest)
                    }
                    (None, None) => None,
                }
            }
        }
    }

    /// The ratio of the `index`-th split, counting splits parent first, then the
    /// first half, then the second (the order `layout` numbers its dividers in).
    fn ratio_mut(&mut self, index: &mut usize) -> Option<&mut f32> {
        match self {
            Node::Leaf(_) => None,
            Node::Split {
                ratio,
                first,
                second,
                ..
            } => {
                if *index == 0 {
                    return Some(ratio);
                }
                *index -= 1;
                match first.ratio_mut(index) {
                    Some(ratio) => Some(ratio),
                    None => second.ratio_mut(index),
                }
            }
        }
    }

    /// Find the innermost split along `axis` that contains the pane `target`.
    /// Returns whether `target` is in this subtree; the split's number goes to
    /// `found`. `next` is the number of the next split to be visited.
    fn enclosing_split(
        &self,
        target: PaneId,
        axis: Axis,
        next: &mut usize,
        found: &mut Option<usize>,
    ) -> bool {
        match self {
            Node::Leaf(id) => *id == target,
            Node::Split {
                axis: split_axis,
                first,
                second,
                ..
            } => {
                let index = *next;
                *next += 1;
                let inside = first.enclosing_split(target, axis, next, found)
                    || second.enclosing_split(target, axis, next, found);
                // Inner splits were visited first and win.
                if inside && *split_axis == axis && found.is_none() {
                    *found = Some(index);
                }
                inside
            }
        }
    }

    fn layout(&self, rect: Rect, metrics: &LayoutMetrics, next: &mut usize, out: &mut Layout) {
        let (axis, ratio, first, second) = match self {
            Node::Leaf(id) => {
                out.panes.push((*id, rect));
                return;
            }
            Node::Split {
                axis,
                ratio,
                first,
                second,
            } => (*axis, *ratio, first, second),
        };

        let split = *next;
        *next += 1;
        let (start, extent, cell, min_cells) = match axis {
            Axis::Horizontal => (rect.x, rect.width, metrics.cell[0], MIN_COLUMNS),
            Axis::Vertical => (rect.y, rect.height, metrics.cell[1], MIN_ROWS),
        };
        // Space left for the two halves once the divider is taken out.
        let span = (extent - metrics.divider).max(0.0);
        let chrome = 2.0 * metrics.padding;
        let min = chrome + min_cells * cell;
        let (low, high) = if span >= 2.0 * min {
            (min, span - min)
        } else {
            (span / 2.0, span / 2.0)
        };
        let wanted = (span * ratio).clamp(low, high);
        // Give the first half a whole number of cells, so that resizing moves the
        // divider a cell at a time; what is left over goes to the second half.
        let snapped = chrome + ((wanted - chrome) / cell).round() * cell;
        let size = if (low..=high).contains(&snapped) {
            snapped
        } else {
            wanted.round()
        };

        let (first_rect, divider, second_rect) = match axis {
            Axis::Horizontal => (
                Rect::new(rect.x, rect.y, size, rect.height),
                Rect::new(rect.x + size, rect.y, metrics.divider, rect.height),
                Rect::new(
                    rect.x + size + metrics.divider,
                    rect.y,
                    span - size,
                    rect.height,
                ),
            ),
            Axis::Vertical => (
                Rect::new(rect.x, rect.y, rect.width, size),
                Rect::new(rect.x, rect.y + size, rect.width, metrics.divider),
                Rect::new(
                    rect.x,
                    rect.y + size + metrics.divider,
                    rect.width,
                    span - size,
                ),
            ),
        };
        out.dividers.push(Divider {
            rect: divider,
            axis,
            split,
            start,
            span,
            low,
            high,
        });
        first.layout(first_rect, metrics, next, out);
        second.layout(second_rect, metrics, next, out);
    }
}

/// Pixel sizes the layout depends on.
#[derive(Clone, Copy, Debug)]
pub struct LayoutMetrics {
    /// Width and height of a cell.
    pub cell: [f32; 2],
    /// Space between a pane's edge and its grid.
    pub padding: f32,
    /// Thickness of the line between two panes.
    pub divider: f32,
}

/// The line between the two halves of a split.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Divider {
    pub rect: Rect,
    /// Axis of the split: a horizontal split has a vertical line.
    pub axis: Axis,
    /// Which split of the tree this is (see `Node::ratio_mut`).
    split: usize,
    /// Where the split's area begins along its axis.
    start: f32,
    /// Space the two halves share.
    span: f32,
    /// Smallest and largest size of the first half.
    low: f32,
    high: f32,
}

impl Divider {
    /// Where the line is along the split's axis.
    pub fn position(&self) -> f32 {
        match self.axis {
            Axis::Horizontal => self.rect.x,
            Axis::Vertical => self.rect.y,
        }
    }

    /// The share of the space the first half gets with the line at `position`.
    fn ratio_at(&self, position: f32) -> f32 {
        if self.span <= 0.0 {
            return 0.5;
        }
        (position - self.start).clamp(self.low, self.high) / self.span
    }
}

/// Where everything goes, in physical pixels.
#[derive(Debug, Default, PartialEq)]
pub struct Layout {
    /// Visible panes and their rectangles.
    pub panes: Vec<(PaneId, Rect)>,
    pub dividers: Vec<Divider>,
}

impl Layout {
    pub fn rect(&self, id: PaneId) -> Option<Rect> {
        self.panes
            .iter()
            .find(|(pane, _)| *pane == id)
            .map(|(_, rect)| *rect)
    }

    /// The pane under a point. `None` on a divider or outside the window.
    pub fn pane_at(&self, x: f32, y: f32) -> Option<(PaneId, Rect)> {
        self.panes
            .iter()
            .copied()
            .find(|(_, rect)| rect.contains(x, y))
    }

    /// The pane closest to `from` in `direction`: the nearest one that way,
    /// preferring the one straight ahead of `from`'s center.
    pub fn neighbor(&self, from: PaneId, direction: Direction) -> Option<PaneId> {
        let current = self.rect(from)?;
        let (center_x, center_y) = current.center();
        // Distance from `value` to the range `low..high` (zero inside it).
        let outside = |value: f32, low: f32, high: f32| (low - value).max(value - high).max(0.0);

        self.panes
            .iter()
            .filter(|(id, _)| *id != from)
            .filter_map(|(id, rect)| {
                let (gap, offset) = match direction {
                    Direction::Left => (
                        current.x - rect.right(),
                        outside(center_y, rect.y, rect.bottom()),
                    ),
                    Direction::Right => (
                        rect.x - current.right(),
                        outside(center_y, rect.y, rect.bottom()),
                    ),
                    Direction::Up => (
                        current.y - rect.bottom(),
                        outside(center_x, rect.x, rect.right()),
                    ),
                    Direction::Down => (
                        rect.y - current.bottom(),
                        outside(center_x, rect.x, rect.right()),
                    ),
                };
                // Panes that are not entirely on that side do not count.
                (gap >= 0.0).then_some((gap.round(), offset.round(), *id))
            })
            .min_by(|a, b| {
                (a.0, a.1)
                    .partial_cmp(&(b.0, b.1))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(_, _, id)| id)
    }
}

#[derive(Debug)]
pub struct PaneTree {
    root: Node,
    /// The pane that receives input.
    focus: PaneId,
    /// The focused pane temporarily fills the whole area.
    zoomed: bool,
}

impl PaneTree {
    pub fn new(pane: PaneId) -> Self {
        Self {
            root: Node::Leaf(pane),
            focus: pane,
            zoomed: false,
        }
    }

    /// A tree arranged as `shape`, with the focus on its first pane.
    pub fn from_shape(shape: Shape<PaneId>) -> Self {
        let root = Node::from_shape(shape);
        Self {
            focus: root.first_leaf(),
            root,
            zoomed: false,
        }
    }

    /// How the panes are arranged.
    pub fn shape(&self) -> Shape<PaneId> {
        self.root.shape()
    }

    /// The panes in reading order: left before right, top before bottom.
    pub fn panes(&self) -> Vec<PaneId> {
        let mut panes = Vec::new();
        self.root.leaves(&mut panes);
        panes
    }

    pub fn focus(&self) -> PaneId {
        self.focus
    }

    /// Returns `false` if the pane is not in this tree or is hidden by a zoom.
    pub fn set_focus(&mut self, pane: PaneId) -> bool {
        if self.zoomed || !self.root.contains(pane) {
            return pane == self.focus;
        }
        self.focus = pane;
        true
    }

    pub fn len(&self) -> usize {
        self.root.count()
    }

    /// The pane after the focused one in reading order (before it, going
    /// backward), wrapping around at the ends.
    pub fn cycle(&self, forward: bool) -> PaneId {
        let panes = self.panes();
        let Some(at) = panes.iter().position(|pane| *pane == self.focus) else {
            return self.focus;
        };
        let step = if forward { 1 } else { panes.len() - 1 };
        panes[(at + step) % panes.len()]
    }

    pub fn is_zoomed(&self) -> bool {
        self.zoomed
    }

    /// Let the focused pane fill the whole area, or go back to the split view.
    /// Returns whether anything changed (there is nothing to zoom with one pane).
    pub fn toggle_zoom(&mut self) -> bool {
        if !self.zoomed && self.len() < 2 {
            return false;
        }
        self.zoomed = !self.zoomed;
        true
    }

    /// Split the focused pane and focus the new pane (right or bottom). Every
    /// pane then gets an equal share of the space along its axis.
    pub fn split(&mut self, axis: Axis, new: PaneId) {
        self.zoomed = false;
        if self.root.split(self.focus, axis, new) {
            self.focus = new;
            self.root.equalize();
        }
    }

    /// Remove a pane; the others share its space equally, and its sibling takes
    /// the focus if the pane had it. Returns `false`, leaving the tree alone, if
    /// it is the last pane.
    pub fn remove(&mut self, pane: PaneId) -> bool {
        if matches!(self.root, Node::Leaf(id) if id == pane) {
            return false;
        }
        let mut heir = None;
        let root = std::mem::replace(&mut self.root, Node::Leaf(pane));
        // Not `None`: the root is not the leaf being removed.
        self.root = root.without(pane, &mut heir).unwrap_or(Node::Leaf(pane));
        self.root.equalize();
        if self.focus == pane {
            self.focus = heir.unwrap_or_else(|| self.root.first_leaf());
            self.zoomed = false;
        }
        if self.len() < 2 {
            self.zoomed = false;
        }
        true
    }

    /// Place the panes in `bounds`.
    pub fn layout(&self, bounds: Rect, metrics: &LayoutMetrics) -> Layout {
        let mut layout = Layout::default();
        if self.zoomed {
            layout.panes.push((self.focus, bounds));
        } else {
            self.root.layout(bounds, metrics, &mut 0, &mut layout);
        }
        layout
    }

    /// Move a divider of the current layout to `position` (a pixel coordinate
    /// along its split's axis). Returns whether the split changed.
    pub fn move_divider(&mut self, divider: &Divider, position: f32) -> bool {
        let wanted = divider.ratio_at(position);
        let mut index = divider.split;
        match self.root.ratio_mut(&mut index) {
            Some(ratio) if (*ratio - wanted).abs() > f32::EPSILON => {
                *ratio = wanted;
                true
            }
            _ => false,
        }
    }

    /// Move the divider nearest to the focused pane by `amount` pixels in
    /// `direction`. `layout` is the current layout. Returns whether it moved.
    pub fn resize_focused(&mut self, direction: Direction, amount: f32, layout: &Layout) -> bool {
        let mut found = None;
        self.root
            .enclosing_split(self.focus, direction.axis(), &mut 0, &mut found);
        let Some(divider) = layout
            .dividers
            .iter()
            .find(|divider| Some(divider.split) == found)
        else {
            return false;
        };
        let delta = match direction {
            Direction::Left | Direction::Up => -amount,
            Direction::Right | Direction::Down => amount,
        };
        self.move_divider(divider, divider.position() + delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const METRICS: LayoutMetrics = LayoutMetrics {
        cell: [10.0, 20.0],
        padding: 5.0,
        divider: 1.0,
    };
    const BOUNDS: Rect = Rect::new(0.0, 0.0, 1001.0, 801.0);

    fn ids<const N: usize>() -> [PaneId; N] {
        std::array::from_fn(|_| PaneId::next())
    }

    /// a | (b / c), with c split again into c | d.
    fn nested() -> (PaneTree, [PaneId; 4]) {
        let [a, b, c, d] = ids();
        let mut tree = PaneTree::new(a);
        tree.split(Axis::Horizontal, b);
        tree.split(Axis::Vertical, c);
        tree.split(Axis::Horizontal, d);
        (tree, [a, b, c, d])
    }

    #[test]
    fn split_halves_the_focused_pane_and_focuses_the_new_one() {
        let [a, b] = ids();
        let mut tree = PaneTree::new(a);
        tree.split(Axis::Horizontal, b);
        assert_eq!(tree.focus(), b);

        let layout = tree.layout(BOUNDS, &METRICS);
        let (left, right) = (layout.rect(a).unwrap(), layout.rect(b).unwrap());
        assert_eq!(left, Rect::new(0.0, 0.0, 500.0, 801.0));
        assert_eq!(right, Rect::new(501.0, 0.0, 500.0, 801.0));
        assert_eq!(layout.dividers.len(), 1);
        assert_eq!(layout.dividers[0].rect, Rect::new(500.0, 0.0, 1.0, 801.0));
    }

    #[test]
    fn panes_along_an_axis_share_it_equally_across_nested_splits() {
        let [a, b, c] = ids();
        let mut tree = PaneTree::new(a);
        tree.split(Axis::Vertical, b);
        tree.split(Axis::Vertical, c);
        let layout = tree.layout(BOUNDS, &METRICS);
        let heights: Vec<f32> = [a, b, c]
            .iter()
            .map(|id| layout.rect(*id).unwrap().height)
            .collect();
        // 801 - 2 dividers = 799 to share; rows are 20 px, so within a row.
        for height in &heights {
            assert!((height - 799.0 / 3.0).abs() <= 20.0, "{heights:?}");
        }

        // a | (b / (c | d)): a, c and d stand side by side, so each gets a third.
        let (tree, [a, b, c, d]) = nested();
        let layout = tree.layout(BOUNDS, &METRICS);
        let width = |id| layout.rect(id).unwrap().width;
        assert!(
            (width(a) - 1000.0 / 3.0).abs() <= METRICS.cell[0],
            "{}",
            width(a)
        );
        assert!((width(c) - width(d)).abs() <= METRICS.cell[0]);
        assert!((width(b) - width(c) - width(d) - 1.0).abs() <= METRICS.cell[0]);
    }

    #[test]
    fn the_first_half_holds_whole_cells() {
        let [a, b] = ids();
        let mut tree = PaneTree::new(a);
        tree.split(Axis::Horizontal, b);
        // 777 - 1 = 776 to share; half is 388, which snaps to 10 + 38 cells.
        let layout = tree.layout(Rect::new(0.0, 0.0, 777.0, 300.0), &METRICS);
        let left = layout.rect(a).unwrap();
        assert_eq!(left.width, 390.0);
        assert_eq!(layout.rect(b).unwrap().x, 391.0);
        assert_eq!(layout.rect(b).unwrap().right(), 777.0);
    }

    #[test]
    fn nested_splits_tile_the_area_without_gaps_or_overlap() {
        let (tree, panes) = nested();
        let layout = tree.layout(BOUNDS, &METRICS);
        assert_eq!(layout.panes.len(), 4);
        assert_eq!(layout.dividers.len(), 3);

        let area = |rect: &Rect| rect.width * rect.height;
        let total: f32 = layout.panes.iter().map(|(_, rect)| area(rect)).sum::<f32>()
            + layout.dividers.iter().map(|d| area(&d.rect)).sum::<f32>();
        assert_eq!(total, BOUNDS.width * BOUNDS.height);
        for (index, (_, a)) in layout.panes.iter().enumerate() {
            assert!(a.width > 0.0 && a.height > 0.0);
            for (_, b) in &layout.panes[index + 1..] {
                let apart =
                    a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y;
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
        for pane in panes {
            assert!(layout.rect(pane).is_some());
        }
    }

    #[test]
    fn a_tiny_area_is_still_shared() {
        let (tree, _) = nested();
        let layout = tree.layout(Rect::new(0.0, 0.0, 30.0, 20.0), &METRICS);
        for (_, rect) in &layout.panes {
            assert!(rect.width >= 0.0 && rect.height >= 0.0);
            assert!(rect.right() <= 30.0 && rect.bottom() <= 20.0);
        }
    }

    #[test]
    fn focus_moves_to_the_nearest_pane_in_a_direction() {
        // +---+-------+
        // |   |   b   |
        // | a +---+---+
        // |   | c | d |
        // +---+---+---+
        // a, c and d are thirds, so the middle of b is over d.
        let (tree, [a, b, c, d]) = nested();
        let layout = tree.layout(BOUNDS, &METRICS);
        assert_eq!(layout.neighbor(a, Direction::Right), Some(b));
        assert_eq!(layout.neighbor(a, Direction::Left), None);
        assert_eq!(layout.neighbor(b, Direction::Left), Some(a));
        assert_eq!(layout.neighbor(b, Direction::Down), Some(d));
        assert_eq!(layout.neighbor(c, Direction::Right), Some(d));
        assert_eq!(layout.neighbor(c, Direction::Left), Some(a));
        assert_eq!(layout.neighbor(d, Direction::Up), Some(b));
        assert_eq!(layout.neighbor(d, Direction::Left), Some(c));
        assert_eq!(layout.neighbor(d, Direction::Down), None);
    }

    #[test]
    fn focus_cycles_through_the_panes_in_reading_order() {
        let (mut tree, [a, b, c, d]) = nested();
        assert_eq!(tree.focus(), d);
        assert_eq!(tree.cycle(true), a);
        assert_eq!(tree.cycle(false), c);
        tree.set_focus(a);
        assert_eq!(tree.cycle(true), b);
        assert_eq!(tree.cycle(false), d);
        tree.set_focus(b);
        assert_eq!(tree.cycle(true), c);

        let only = PaneId::next();
        assert_eq!(PaneTree::new(only).cycle(true), only);
        assert_eq!(PaneTree::new(only).cycle(false), only);
    }

    #[test]
    fn removing_a_pane_gives_its_space_and_focus_to_the_sibling() {
        let (mut tree, [a, b, c, d]) = nested();
        assert_eq!(tree.focus(), d);
        assert!(tree.remove(d));
        assert_eq!(tree.focus(), c);
        assert_eq!(tree.len(), 3);

        // Removing a pane that is not focused leaves the focus alone.
        assert!(tree.remove(a));
        assert_eq!(tree.focus(), c);
        let layout = tree.layout(BOUNDS, &METRICS);
        assert_eq!(layout.rect(b).unwrap().width, BOUNDS.width);

        assert!(tree.remove(c));
        assert_eq!(tree.focus(), b);
        // The last pane stays.
        assert!(!tree.remove(b));
        assert_eq!(tree.len(), 1);
    }

    #[test]
    fn dragging_a_divider_resizes_only_its_split() {
        let (mut tree, [a, b, c, d]) = nested();
        let before = tree.layout(BOUNDS, &METRICS);
        // The line between c and d.
        let divider = *before
            .dividers
            .iter()
            .find(|divider| divider.rect.x == before.rect(d).unwrap().x - 1.0)
            .unwrap();
        assert_eq!(divider.axis, Axis::Horizontal);

        assert!(tree.move_divider(&divider, divider.position() + 100.0));
        let after = tree.layout(BOUNDS, &METRICS);
        assert_eq!(
            after.rect(c).unwrap().width,
            before.rect(c).unwrap().width + 100.0
        );
        assert_eq!(
            after.rect(d).unwrap().width,
            before.rect(d).unwrap().width - 100.0
        );
        assert_eq!(after.rect(a), before.rect(a));
        assert_eq!(after.rect(b), before.rect(b));

        // Dragging past the edge stops at the smallest pane.
        assert!(tree.move_divider(&divider, 5000.0));
        let after = tree.layout(BOUNDS, &METRICS);
        assert_eq!(after.rect(d).unwrap().width, 2.0 * 5.0 + MIN_COLUMNS * 10.0);
        assert_eq!(after.rect(d).unwrap().right(), BOUNDS.width);
    }

    #[test]
    fn keyboard_resize_moves_the_nearest_divider_on_that_axis() {
        // Focus is on d (bottom right). Left/Right move the c|d line, Up/Down the
        // b/(c|d) line.
        let (mut tree, [a, b, c, d]) = nested();
        let before = tree.layout(BOUNDS, &METRICS);
        assert!(tree.resize_focused(Direction::Left, 40.0, &before));
        let after = tree.layout(BOUNDS, &METRICS);
        assert_eq!(
            after.rect(c).unwrap().width,
            before.rect(c).unwrap().width - 40.0
        );
        assert_eq!(
            after.rect(d).unwrap().width,
            before.rect(d).unwrap().width + 40.0
        );
        assert_eq!(after.rect(a), before.rect(a));

        assert!(tree.resize_focused(Direction::Down, 40.0, &after));
        let last = tree.layout(BOUNDS, &METRICS);
        assert_eq!(
            last.rect(b).unwrap().height,
            after.rect(b).unwrap().height + 40.0
        );
        assert_eq!(
            last.rect(d).unwrap().height,
            after.rect(d).unwrap().height - 40.0
        );

        // From a, only the a|rest line can move, and there is no vertical split.
        tree.set_focus(a);
        assert!(tree.resize_focused(Direction::Right, 40.0, &last));
        assert_eq!(
            tree.layout(BOUNDS, &METRICS).rect(a).unwrap().width,
            last.rect(a).unwrap().width + 40.0
        );
        let layout = tree.layout(BOUNDS, &METRICS);
        assert!(!tree.resize_focused(Direction::Up, 40.0, &layout));
    }

    #[test]
    fn zoom_shows_only_the_focused_pane() {
        let (mut tree, [a, _, _, d]) = nested();
        assert!(tree.toggle_zoom());
        let layout = tree.layout(BOUNDS, &METRICS);
        assert_eq!(layout.panes, vec![(d, BOUNDS)]);
        assert!(layout.dividers.is_empty());
        // Hidden panes cannot take the focus.
        assert!(!tree.set_focus(a));
        assert_eq!(tree.focus(), d);

        assert!(tree.toggle_zoom());
        assert_eq!(tree.layout(BOUNDS, &METRICS).panes.len(), 4);
        assert!(tree.set_focus(a));
    }

    #[test]
    fn a_tree_rebuilt_from_its_shape_lays_out_the_same() {
        let (mut tree, panes) = nested();
        let before = tree.layout(BOUNDS, &METRICS);
        let divider = before.dividers[0];
        assert!(tree.move_divider(&divider, divider.position() + 120.0));
        let moved = tree.layout(BOUNDS, &METRICS);

        let rebuilt = PaneTree::from_shape(tree.shape());
        assert_eq!(rebuilt.layout(BOUNDS, &METRICS), moved);
        assert_eq!(rebuilt.panes(), panes);
        assert_eq!(rebuilt.focus(), panes[0]);

        // New ids in place of the old ones, in reading order.
        let fresh: [PaneId; 4] = ids();
        let mut next = fresh.iter().copied();
        let renamed = PaneTree::from_shape(tree.shape().map(&mut |_| next.next().unwrap()));
        assert_eq!(renamed.panes(), fresh);
    }

    #[test]
    fn a_broken_ratio_in_a_shape_is_mended() {
        let [a, b] = ids();
        let shape = |ratio| Shape::Split {
            axis: Axis::Horizontal,
            ratio,
            first: Box::new(Shape::Pane(a)),
            second: Box::new(Shape::Pane(b)),
        };
        let ratio = |tree: PaneTree| match tree.shape() {
            Shape::Split { ratio, .. } => ratio,
            Shape::Pane(_) => panic!("not split"),
        };
        assert_eq!(ratio(PaneTree::from_shape(shape(f32::NAN))), 0.5);
        assert_eq!(ratio(PaneTree::from_shape(shape(7.0))), 1.0);
        assert_eq!(ratio(PaneTree::from_shape(shape(0.25))), 0.25);
    }

    #[test]
    fn zoom_ends_when_panes_change() {
        let (mut tree, [_, _, c, d]) = nested();
        tree.toggle_zoom();
        tree.remove(d);
        assert!(!tree.is_zoomed());
        assert_eq!(tree.focus(), c);

        tree.toggle_zoom();
        tree.split(Axis::Vertical, PaneId::next());
        assert!(!tree.is_zoomed());

        let mut single = PaneTree::new(PaneId::next());
        assert!(!single.toggle_zoom());
    }
}
