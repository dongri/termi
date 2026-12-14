//! Mouse input: hit testing, click counting for selection, and xterm mouse reports.

use std::time::{Duration, Instant};

use alacritty_terminal::index::Side;
use alacritty_terminal::term::TermMode;
use winit::event::MouseButton;
use winit::keyboard::ModifiersState;

/// Clicks on the same cell closer together than this form a double / triple click.
pub const MULTI_CLICK_INTERVAL: Duration = Duration::from_millis(400);

/// Report codes (before modifiers) for things that are not a button press.
pub const NO_BUTTON: u8 = 3;
pub const MOTION: u8 = 32;
pub const WHEEL_UP: u8 = 64;
pub const WHEEL_DOWN: u8 = 65;

/// A cell of the visible grid, and which half of it the pointer is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridPosition {
    pub column: usize,
    pub line: usize,
    pub side: Side,
}

impl GridPosition {
    /// The cell under a pixel position relative to the grid's top-left corner.
    /// Positions outside the grid map to the nearest cell.
    pub fn from_pixel(
        x: f64,
        y: f64,
        cell_width: f64,
        cell_height: f64,
        columns: usize,
        lines: usize,
    ) -> Self {
        let last_column = columns.saturating_sub(1);
        let column = (x / cell_width).floor();
        let side = if column < 0.0 {
            Side::Left
        } else if column > last_column as f64 {
            Side::Right
        } else if x - column * cell_width < cell_width / 2.0 {
            Side::Left
        } else {
            Side::Right
        };
        let line = (y / cell_height).floor();
        Self {
            column: (column.max(0.0) as usize).min(last_column),
            line: (line.max(0.0) as usize).min(lines.saturating_sub(1)),
            side,
        }
    }
}

/// Pointer state of one window.
#[derive(Default)]
pub struct Mouse {
    /// Pointer position in physical pixels, relative to the window.
    pub position: (f64, f64),
    /// The pointer is over the window, so `position` is current.
    pub inside: bool,
    /// Button currently held down.
    pub pressed: Option<MouseButton>,
    /// The left button is down and dragging extends the selection.
    pub selecting: bool,
    /// Cell last reported to the application, so motion is reported once per cell.
    pub reported: Option<(usize, usize)>,
    last_click: Option<(Instant, usize, usize)>,
    clicks: u8,
}

impl Mouse {
    /// Count a left-button press: 1 for a single click, 2 for a double click,
    /// 3 for a triple click, then around again.
    pub fn click(&mut self, now: Instant, position: GridPosition) -> u8 {
        let repeated = self.last_click.is_some_and(|(at, column, line)| {
            now.duration_since(at) < MULTI_CLICK_INTERVAL
                && (column, line) == (position.column, position.line)
        });
        self.clicks = if repeated { self.clicks % 3 + 1 } else { 1 };
        self.last_click = Some((now, position.column, position.line));
        self.clicks
    }
}

/// Report code of a button, or `None` for buttons applications are not told about.
pub fn button_code(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Middle => Some(1),
        MouseButton::Right => Some(2),
        _ => None,
    }
}

/// Encode a mouse report for the application. `code` is a button code, optionally
/// plus `MOTION`, or a wheel code; `pressed` is `false` only for button releases.
pub fn report(
    code: u8,
    pressed: bool,
    position: GridPosition,
    mods: ModifiersState,
    mode: TermMode,
) -> Vec<u8> {
    let mut code = code;
    if mods.alt_key() {
        code += 8;
    }
    if mods.control_key() {
        code += 16;
    }
    let (column, line) = (position.column + 1, position.line + 1);

    if mode.contains(TermMode::SGR_MOUSE) {
        let suffix = if pressed { 'M' } else { 'm' };
        return format!("\x1b[<{code};{column};{line}{suffix}").into_bytes();
    }

    // Legacy encoding: a release does not say which button, and everything is
    // offset by 32 to stay printable.
    if !pressed {
        code |= NO_BUTTON;
    }
    let mut bytes = vec![0x1b, b'[', b'M', 32 + code];
    for value in [column, line] {
        let value = 32 + value as u32;
        if mode.contains(TermMode::UTF8_MOUSE) {
            let ch = char::from_u32(value.min(0x7ff)).unwrap_or(' ');
            bytes.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
        } else {
            bytes.push(value.min(255) as u8);
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(column: usize, line: usize) -> GridPosition {
        GridPosition {
            column,
            line,
            side: Side::Left,
        }
    }

    #[test]
    fn pixel_to_cell() {
        let hit = |x, y| GridPosition::from_pixel(x, y, 10.0, 20.0, 80, 24);
        assert_eq!(
            hit(0.0, 0.0),
            GridPosition {
                column: 0,
                line: 0,
                side: Side::Left
            }
        );
        assert_eq!(
            hit(27.0, 45.0),
            GridPosition {
                column: 2,
                line: 2,
                side: Side::Right
            }
        );
        assert_eq!(hit(24.0, 45.0).side, Side::Left);
        // Outside the grid: clamp to the nearest cell.
        assert_eq!(
            hit(-5.0, -5.0),
            GridPosition {
                column: 0,
                line: 0,
                side: Side::Left
            }
        );
        assert_eq!(
            hit(9000.0, 9000.0),
            GridPosition {
                column: 79,
                line: 23,
                side: Side::Right
            }
        );
    }

    #[test]
    fn counts_clicks() {
        let mut mouse = Mouse::default();
        let start = Instant::now();
        let soon = |n: u64| start + Duration::from_millis(100 * n);
        assert_eq!(mouse.click(start, at(3, 1)), 1);
        assert_eq!(mouse.click(soon(1), at(3, 1)), 2);
        assert_eq!(mouse.click(soon(2), at(3, 1)), 3);
        assert_eq!(mouse.click(soon(3), at(3, 1)), 1);
        // A different cell or a long pause starts over.
        assert_eq!(mouse.click(soon(4), at(4, 1)), 1);
        assert_eq!(mouse.click(soon(20), at(4, 1)), 1);
    }

    #[test]
    fn sgr_reports() {
        let mode = TermMode::SGR_MOUSE;
        let none = ModifiersState::empty();
        assert_eq!(report(0, true, at(4, 9), none, mode), b"\x1b[<0;5;10M");
        assert_eq!(report(0, false, at(4, 9), none, mode), b"\x1b[<0;5;10m");
        assert_eq!(
            report(2 + MOTION, true, at(0, 0), none, mode),
            b"\x1b[<34;1;1M"
        );
        assert_eq!(
            report(WHEEL_UP, true, at(0, 0), ModifiersState::CONTROL, mode),
            b"\x1b[<80;1;1M"
        );
    }

    #[test]
    fn legacy_reports() {
        let mode = TermMode::empty();
        let none = ModifiersState::empty();
        assert_eq!(report(0, true, at(0, 0), none, mode), b"\x1b[M\x20\x21\x21");
        // Release is reported as "no button".
        assert_eq!(
            report(0, false, at(0, 0), none, mode),
            b"\x1b[M\x23\x21\x21"
        );
        // Coordinates past the single-byte range are clamped...
        assert_eq!(report(0, true, at(300, 0), none, mode)[4], 255);
        // ...unless the application asked for UTF-8 coordinates.
        let utf8 = report(0, true, at(300, 0), none, TermMode::UTF8_MOUSE);
        assert_eq!(&utf8[4..6], "\u{14d}".as_bytes());
    }
}
