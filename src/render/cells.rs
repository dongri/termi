//! Terminal grid -> quads: background rectangles, glyphs and the cursor.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Point;
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::search::Match;
use alacritty_terminal::vte::ansi::{Color, CursorShape, Rgb};

use super::atlas::{AtlasFull, GlyphAtlas, GlyphSlot};
use super::gpu::{Gpu, Instance, KIND_COLOR, KIND_MASK, KIND_RECT};
use super::text::{CellMetrics, Fonts, Style};
use crate::config::CursorStyle;
use crate::input::ime::Preedit;
use crate::pane;
use crate::theme::{self, Theme};

/// How far text in an inactive pane is faded toward its background: it keeps 55%
/// of its strength.
const INACTIVE_FADE: f32 = 0.45;

/// Thickness of the bar / underline / hollow cursor, as a fraction of the cell width.
const CURSOR_THICKNESS: f32 = 0.12;

/// Everything needed to turn one pane into quads.
pub struct Frame<'a> {
    pub theme: &'a Theme,
    pub metrics: CellMetrics,
    /// Top-left corner of the grid in physical pixels.
    pub origin: [f32; 2],
    /// Whether the pane receives keyboard input.
    pub focused: bool,
    /// Fade the text toward its background (panes other than the active one).
    pub dimmed: bool,
    /// `false` during the "off" phase of a blinking cursor.
    pub cursor_visible: bool,
    /// Shape of the cursor when the application does not ask for one.
    pub cursor_style: CursorStyle,
    /// Text being composed by the input method, shown at the cursor.
    pub preedit: Option<&'a Preedit>,
    /// Search matches on screen, top to bottom.
    pub matches: &'a [Match],
    /// The match the search is at.
    pub current_match: Option<&'a Match>,
    /// Cells to underline: the URL a click would open.
    pub link: Option<&'a Match>,
}

/// Quads for one frame. Rectangles are drawn first, then glyphs, then overlays.
#[derive(Default)]
pub struct Quads {
    pub rects: Vec<Instance>,
    pub glyphs: Vec<Instance>,
    pub overlays: Vec<Instance>,
    /// Where text is being entered (x, y, width, height in physical pixels), for
    /// placing the input method's candidate window. `None` while scrolled away.
    pub cursor_area: Option<[f32; 4]>,
}

impl Quads {
    pub fn clear(&mut self) {
        self.rects.clear();
        self.glyphs.clear();
        self.overlays.clear();
        self.cursor_area = None;
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32, color: Rgb) -> Instance {
    Instance {
        pos: [x, y],
        size: [width, height],
        uv: [0.0, 0.0],
        color: [color.r, color.g, color.b, 255],
        kind: KIND_RECT,
    }
}

/// A glyph with its pen at `x` on the baseline `baseline`. `alpha` only matters
/// for color glyphs (emoji), which ignore `color`.
pub fn glyph(slot: &GlyphSlot, x: f32, baseline: f32, color: Rgb, alpha: u8) -> Instance {
    Instance {
        pos: [x + f32::from(slot.left), baseline + f32::from(slot.top)],
        size: [f32::from(slot.size[0]), f32::from(slot.size[1])],
        uv: [f32::from(slot.uv[0]), f32::from(slot.uv[1])],
        color: [
            color.r,
            color.g,
            color.b,
            if slot.color { alpha } else { 255 },
        ],
        kind: if slot.color { KIND_COLOR } else { KIND_MASK },
    }
}

/// Underline and strikethrough lines for a cell whose top-left corner is (`x`, `y`).
#[allow(clippy::too_many_arguments)]
fn decorations(
    flags: Flags,
    x: f32,
    y: f32,
    width: f32,
    metrics: &CellMetrics,
    text_color: Rgb,
    line_color: Rgb,
    out: &mut Vec<Instance>,
) {
    let stroke = metrics.stroke;
    let top = y + metrics.underline;
    // Pieces `length` long, every `period` pixels, alternating between two heights.
    let mut pieces = |length: f32, period: f32, step: f32| {
        let mut offset = 0.0;
        let mut index = 0;
        while offset < width {
            let lift = if index % 2 == 0 { 0.0 } else { step };
            let length = length.min(width - offset);
            out.push(rect(x + offset, top - lift, length, stroke, line_color));
            offset += period;
            index += 1;
        }
    };
    if flags.contains(Flags::UNDERLINE) {
        pieces(width, width, 0.0);
    } else if flags.contains(Flags::DOUBLE_UNDERLINE) {
        // Keep the second line inside the cell.
        let first = top.min(y + metrics.height - 3.0 * stroke);
        out.push(rect(x, first, width, stroke, line_color));
        out.push(rect(x, first + 2.0 * stroke, width, stroke, line_color));
    } else if flags.contains(Flags::UNDERCURL) {
        pieces(2.0 * stroke, 2.0 * stroke, stroke);
    } else if flags.contains(Flags::DOTTED_UNDERLINE) {
        pieces(stroke, 2.0 * stroke, 0.0);
    } else if flags.contains(Flags::DASHED_UNDERLINE) {
        let dash = (width / 4.0).round().max(1.0);
        pieces(dash, 2.0 * dash, 0.0);
    }
    if flags.contains(Flags::STRIKEOUT) {
        out.push(rect(x, y + metrics.strikeout, width, stroke, text_color));
    }
}

fn resolve(color: Color, colors: &Colors, theme: &Theme) -> Rgb {
    match color {
        Color::Spec(rgb) => rgb,
        // Colors the application redefined (OSC 4 / 10 / 11) win over the theme.
        Color::Named(name) => colors[name].unwrap_or_else(|| theme.named(name)),
        Color::Indexed(index) => colors[usize::from(index)].unwrap_or_else(|| theme.indexed(index)),
    }
}

/// A horizontal run of cells sharing a background color, merged into one rectangle.
struct BackgroundRun {
    row: i32,
    start: usize,
    end: usize,
    color: Rgb,
}

pub fn build<T: EventListener>(
    term: &Term<T>,
    frame: &Frame<'_>,
    atlas: &mut GlyphAtlas,
    fonts: &mut Fonts,
    gpu: &Gpu,
    quads: &mut Quads,
) -> Result<(), AtlasFull> {
    let Frame {
        theme,
        metrics,
        origin,
        focused,
        dimmed,
        cursor_visible,
        cursor_style,
        preedit,
        matches,
        current_match,
        link,
    } = *frame;
    // Color glyphs cannot be tinted, so they are faded with alpha instead.
    let glyph_alpha = if dimmed {
        ((1.0 - INACTIVE_FADE) * 255.0) as u8
    } else {
        255
    };
    let content = term.renderable_content();
    let colors = content.colors;
    let cursor = content.cursor;
    let cursor_shape = pane::cursor_shape(cursor.shape, cursor_style);
    let selection = content.selection;
    let display_offset = content.display_offset as i32;
    // The block cursor is drawn as part of its cell; composing text replaces it.
    let block_cursor =
        focused && cursor_visible && preedit.is_none() && cursor_shape == CursorShape::Block;

    let cell_x = |column: usize| origin[0] + column as f32 * metrics.width;
    let cell_y = |row: i32| origin[1] + row as f32 * metrics.height;

    // Cells come in reading order, like the matches: this is the first match
    // that does not end before the cell at hand.
    let mut next_match = 0;
    let mut run: Option<BackgroundRun> = None;
    let flush = |run: &mut Option<BackgroundRun>, rects: &mut Vec<Instance>| {
        if let Some(run) = run.take() {
            let width = (run.end - run.start) as f32 * metrics.width;
            rects.push(rect(
                cell_x(run.start),
                cell_y(run.row),
                width,
                metrics.height,
                run.color,
            ));
        }
    };

    for indexed in content.display_iter {
        let cell = indexed.cell;
        let flags = cell.flags;
        // The second half of a wide character is drawn with the first.
        if flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let row = indexed.point.line.0 + display_offset;
        let column = indexed.point.column.0;
        let cells = if flags.contains(Flags::WIDE_CHAR) {
            2
        } else {
            1
        };

        let mut fg = resolve(cell.fg, colors, theme);
        let mut bg = resolve(cell.bg, colors, theme);
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if flags.contains(Flags::DIM) {
            fg = theme::mix(fg, bg, 0.4);
        }
        if dimmed {
            fg = theme::mix(fg, bg, INACTIVE_FADE);
        }
        if selection.is_some_and(|range| range.contains(indexed.point)) {
            bg = theme.selection;
        }
        while matches
            .get(next_match)
            .is_some_and(|found| *found.end() < indexed.point)
        {
            next_match += 1;
        }
        if let Some(found) = matches
            .get(next_match)
            .filter(|found| *found.start() <= indexed.point)
        {
            if current_match == Some(found) {
                fg = theme.search_current_text;
                bg = theme.search_current;
            } else {
                bg = theme.search_match;
            }
        }
        // A block cursor is an accent-colored cell with the text in the background color.
        if block_cursor && indexed.point == cursor.point {
            fg = theme.background;
            bg = theme.accent;
        }

        if bg == theme.background {
            flush(&mut run, &mut quads.rects);
        } else {
            match &mut run {
                Some(run) if run.row == row && run.end == column && run.color == bg => {
                    run.end += cells;
                }
                _ => {
                    flush(&mut run, &mut quads.rects);
                    run = Some(BackgroundRun {
                        row,
                        start: column,
                        end: column + cells,
                        color: bg,
                    });
                }
            }
        }

        if flags.contains(Flags::HIDDEN) {
            continue;
        }
        let (x, y) = (cell_x(column), cell_y(row));
        if cell.c != ' ' {
            let style = Style {
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                ui: false,
            };
            let slot = match cell.zerowidth() {
                None => atlas.glyph(fonts, gpu, cell.c, style, cells)?,
                Some(marks) => {
                    let text: String = std::iter::once(cell.c)
                        .chain(marks.iter().copied())
                        .collect();
                    atlas.cluster(fonts, gpu, &text, style, cells)?
                }
            };
            if let Some(slot) = slot {
                quads
                    .glyphs
                    .push(glyph(&slot, x, y + metrics.baseline, fg, glyph_alpha));
            }
        }
        if link.is_some_and(|link| link.contains(&indexed.point)) {
            quads.glyphs.push(rect(
                x,
                y + metrics.underline,
                cells as f32 * metrics.width,
                metrics.stroke,
                fg,
            ));
        }
        if flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT) {
            let line_color = cell
                .underline_color()
                .map_or(fg, |color| resolve(color, colors, theme));
            let width = cells as f32 * metrics.width;
            decorations(
                flags,
                x,
                y,
                width,
                &metrics,
                fg,
                line_color,
                &mut quads.glyphs,
            );
        }
    }
    flush(&mut run, &mut quads.rects);

    let row = cursor.point.line.0 + display_offset;
    if !(0..term.screen_lines() as i32).contains(&row) {
        // The cursor is scrolled out of view.
        return Ok(());
    }
    let (x, y) = (cell_x(cursor.point.column.0), cell_y(row));
    let height = metrics.height;
    let thickness = (metrics.width * CURSOR_THICKNESS).round().max(1.0);
    let accent = theme.accent;

    if let Some(preedit) = preedit {
        // Text being composed: drawn over the grid at the cursor, underlined, with
        // the clause under conversion underlined more heavily.
        let (cells, total, caret) = preedit.layout();
        let columns = term.columns();
        // Keep the text on screen when composing near the right edge.
        let first = cursor.point.column.0.min(columns.saturating_sub(total));
        let mut anchor = None;
        for cell in cells {
            if first + cell.column + cell.cells > columns {
                break;
            }
            let x = cell_x(first + cell.column);
            let width = cell.cells as f32 * metrics.width;
            quads
                .overlays
                .push(rect(x, y, width, height, theme.background));
            if let Some(slot) = atlas.glyph(fonts, gpu, cell.ch, Style::default(), cell.cells)? {
                quads
                    .overlays
                    .push(glyph(&slot, x, y + metrics.baseline, theme.foreground, 255));
            }
            let line = if cell.active {
                2.0 * metrics.stroke
            } else {
                metrics.stroke
            };
            let top = (y + metrics.underline).min(y + height - line);
            quads
                .overlays
                .push(rect(x, top, width, line, theme.foreground));
            if cell.active && anchor.is_none() {
                anchor = Some(x);
            }
        }
        let caret_x = cell_x((first + caret.unwrap_or(total)).min(columns));
        if caret.is_some() {
            quads
                .overlays
                .push(rect(caret_x, y, thickness, height, accent));
        }
        // Candidates belong under the clause being converted, else at the caret.
        quads.cursor_area = Some([anchor.unwrap_or(caret_x), y, metrics.width, height]);
        return Ok(());
    }

    let width = metrics.width * cursor_cells(term, cursor.point) as f32;
    quads.cursor_area = Some([x, y, width, height]);

    // Cursor shapes that are drawn over the text instead of behind it.
    if !block_cursor && cursor_visible {
        let shape = if focused {
            cursor_shape
        } else {
            CursorShape::HollowBlock
        };
        match shape {
            CursorShape::Beam => quads.overlays.push(rect(x, y, thickness, height, accent)),
            CursorShape::Underline => {
                quads
                    .overlays
                    .push(rect(x, y + height - thickness, width, thickness, accent));
            }
            CursorShape::HollowBlock | CursorShape::Block => quads.overlays.extend([
                rect(x, y, width, thickness, accent),
                rect(x, y + height - thickness, width, thickness, accent),
                rect(x, y, thickness, height, accent),
                rect(x + width - thickness, y, thickness, height, accent),
            ]),
            CursorShape::Hidden => (),
        }
    }

    Ok(())
}

/// Number of columns the cursor covers: two when it sits on a wide character.
fn cursor_cells<T>(term: &Term<T>, point: Point) -> usize {
    if term.grid()[point].flags.contains(Flags::WIDE_CHAR) {
        2
    } else {
        1
    }
}
