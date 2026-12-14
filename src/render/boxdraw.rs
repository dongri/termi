//! Box-drawing (U+2500-257F) and block-element (U+2580-259F) characters, drawn to
//! fill the cell exactly. Font glyphs for these are designed for the font's natural
//! line height and leave gaps between rows once the line height is stretched.

/// Coverage mask of `width` x `height` pixels for `ch`, or `None` if `ch` is not a
/// character this module draws. `stroke` is the thickness of a light line.
pub fn rasterize(ch: char, width: u32, height: u32, stroke: u32) -> Option<Vec<u8>> {
    let code = ch as u32;
    if !(0x2500..=0x259F).contains(&code) || width == 0 || height == 0 {
        return None;
    }
    let mut canvas = Canvas::new(width as i32, height as i32);
    let stroke = (stroke as i32).clamp(1, (width as i32 / 3).max(1));
    match code {
        0x2504..=0x250B | 0x254C..=0x254F => canvas.dashes(code, stroke),
        0x256D..=0x2570 => canvas.arc(code, stroke),
        0x2571..=0x2573 => canvas.diagonals(code, stroke),
        0x2500..=0x257F => canvas.lines(ARMS[(code - 0x2500) as usize], stroke),
        _ => canvas.block(code),
    }
    Some(canvas.data)
}

/// Line weights of a character's four arms.
#[derive(Clone, Copy)]
struct Arms {
    left: u8,
    up: u8,
    right: u8,
    down: u8,
}

const NONE: u8 = 0;
const LIGHT: u8 = 1;
const HEAVY: u8 = 2;
const DOUBLE: u8 = 3;

const fn a(left: u8, up: u8, right: u8, down: u8) -> Arms {
    Arms {
        left,
        up,
        right,
        down,
    }
}

/// Arms of U+2500..=U+257F. Dashes, arcs and diagonals are drawn separately and
/// have no arms here.
#[rustfmt::skip]
const ARMS: [Arms; 128] = [
    // U+2500: ─ ━ │ ┃, then dashes
    a(1,0,1,0), a(2,0,2,0), a(0,1,0,1), a(0,2,0,2), a(0,0,0,0), a(0,0,0,0), a(0,0,0,0), a(0,0,0,0),
    a(0,0,0,0), a(0,0,0,0), a(0,0,0,0), a(0,0,0,0), a(0,0,1,1), a(0,0,2,1), a(0,0,1,2), a(0,0,2,2),
    // U+2510: ┐ ┑ ┒ ┓ └ ┕ ┖ ┗ ┘ ┙ ┚ ┛ ├ ┝ ┞ ┟
    a(1,0,0,1), a(2,0,0,1), a(1,0,0,2), a(2,0,0,2), a(0,1,1,0), a(0,1,2,0), a(0,2,1,0), a(0,2,2,0),
    a(1,1,0,0), a(2,1,0,0), a(1,2,0,0), a(2,2,0,0), a(0,1,1,1), a(0,1,2,1), a(0,2,1,1), a(0,1,1,2),
    // U+2520: ┠ ┡ ┢ ┣ ┤ ┥ ┦ ┧ ┨ ┩ ┪ ┫ ┬ ┭ ┮ ┯
    a(0,2,1,2), a(0,2,2,1), a(0,1,2,2), a(0,2,2,2), a(1,1,0,1), a(2,1,0,1), a(1,2,0,1), a(1,1,0,2),
    a(1,2,0,2), a(2,2,0,1), a(2,1,0,2), a(2,2,0,2), a(1,0,1,1), a(2,0,1,1), a(1,0,2,1), a(2,0,2,1),
    // U+2530: ┰ ┱ ┲ ┳ ┴ ┵ ┶ ┷ ┸ ┹ ┺ ┻ ┼ ┽ ┾ ┿
    a(1,0,1,2), a(2,0,1,2), a(1,0,2,2), a(2,0,2,2), a(1,1,1,0), a(2,1,1,0), a(1,1,2,0), a(2,1,2,0),
    a(1,2,1,0), a(2,2,1,0), a(1,2,2,0), a(2,2,2,0), a(1,1,1,1), a(2,1,1,1), a(1,1,2,1), a(2,1,2,1),
    // U+2540: ╀ ╁ ╂ ╃ ╄ ╅ ╆ ╇ ╈ ╉ ╊ ╋, then dashes
    a(1,2,1,1), a(1,1,1,2), a(1,2,1,2), a(2,2,1,1), a(1,2,2,1), a(2,1,1,2), a(1,1,2,2), a(2,2,2,1),
    a(2,1,2,2), a(2,2,1,2), a(1,2,2,2), a(2,2,2,2), a(0,0,0,0), a(0,0,0,0), a(0,0,0,0), a(0,0,0,0),
    // U+2550: ═ ║ ╒ ╓ ╔ ╕ ╖ ╗ ╘ ╙ ╚ ╛ ╜ ╝ ╞ ╟
    a(3,0,3,0), a(0,3,0,3), a(0,0,3,1), a(0,0,1,3), a(0,0,3,3), a(3,0,0,1), a(1,0,0,3), a(3,0,0,3),
    a(0,1,3,0), a(0,3,1,0), a(0,3,3,0), a(3,1,0,0), a(1,3,0,0), a(3,3,0,0), a(0,1,3,1), a(0,3,1,3),
    // U+2560: ╠ ╡ ╢ ╣ ╤ ╥ ╦ ╧ ╨ ╩ ╪ ╫ ╬, then arcs and diagonals
    a(0,3,3,3), a(3,1,0,1), a(1,3,0,3), a(3,3,0,3), a(3,0,3,1), a(1,0,1,3), a(3,0,3,3), a(3,1,3,0),
    a(1,3,1,0), a(3,3,3,0), a(3,1,3,1), a(1,3,1,3), a(3,3,3,3), a(0,0,0,0), a(0,0,0,0), a(0,0,0,0),
    // U+2570: arc and diagonals, then ╴ ╵ ╶ ╷ ╸ ╹ ╺ ╻ ╼ ╽ ╾ ╿
    a(0,0,0,0), a(0,0,0,0), a(0,0,0,0), a(0,0,0,0), a(1,0,0,0), a(0,1,0,0), a(0,0,1,0), a(0,0,0,1),
    a(2,0,0,0), a(0,2,0,0), a(0,0,2,0), a(0,0,0,2), a(1,0,2,0), a(0,1,0,2), a(2,0,1,0), a(0,2,0,1),
];

/// `count` eighths of `length`, in whole pixels.
fn eighth(length: i32, count: u32) -> i32 {
    (length as f32 * count as f32 / 8.0).round() as i32
}

fn half(length: i32) -> i32 {
    eighth(length, 4)
}

struct Canvas {
    width: i32,
    height: i32,
    data: Vec<u8>,
}

impl Canvas {
    fn new(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            data: vec![0; (width * height) as usize],
        }
    }

    /// Fill the pixels in `x0..x1`, `y0..y1`, clipped to the cell.
    fn fill(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, value: u8) {
        let (x0, x1) = (x0.clamp(0, self.width), x1.clamp(0, self.width));
        let (y0, y1) = (y0.clamp(0, self.height), y1.clamp(0, self.height));
        for y in y0..y1 {
            let row = (y * self.width) as usize;
            for pixel in &mut self.data[row + x0 as usize..row + x1.max(x0) as usize] {
                *pixel = (*pixel).max(value);
            }
        }
    }

    /// `fill` in axis-relative coordinates: `along` runs in the direction of a line
    /// and `cross` runs across it. Vertical lines swap the two.
    fn fill_axis(&mut self, vertical: bool, along: (i32, i32), cross: (i32, i32)) {
        if vertical {
            self.fill(cross.0, along.0, cross.1, along.1, 255);
        } else {
            self.fill(along.0, cross.0, along.1, cross.1, 255);
        }
    }

    fn lines(&mut self, arms: Arms, stroke: i32) {
        self.axis(false, [arms.left, arms.right], [arms.up, arms.down], stroke);
        self.axis(true, [arms.up, arms.down], [arms.left, arms.right], stroke);
    }

    /// Draw the two arms lying on one axis. `arms` are the arm toward the origin
    /// (left / up) and the arm away from it (right / down); `across` are the arms
    /// of the other axis in the same order. The arms must end where they join those:
    /// corners stay sharp, and double lines keep their gap open.
    fn axis(&mut self, vertical: bool, arms: [u8; 2], across: [u8; 2], stroke: i32) {
        let (length, breadth) = if vertical {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        };
        let thickness = |weight: u8| match weight {
            NONE => 0,
            LIGHT => stroke,
            HEAVY => stroke * 2,
            _ => stroke * 3,
        };
        // Span along this axis covered by the lines of the other axis.
        let across_thickness = thickness(across[0]).max(thickness(across[1]));
        let (join0, join1) = if across_thickness == 0 {
            (length / 2, length / 2)
        } else {
            let start = (length - across_thickness) / 2;
            (start, start + across_thickness)
        };
        let both_across_double = across == [DOUBLE, DOUBLE];

        for (index, weight) in arms.into_iter().enumerate() {
            let toward_origin = index == 0;
            let opposite = arms[1 - index];
            match weight {
                NONE => (),
                LIGHT | HEAVY => {
                    // Reach through the other axis' lines, unless this arm merely
                    // touches the nearer line of a double line.
                    let attach_near = both_across_double && opposite == NONE;
                    let along = match (toward_origin, attach_near) {
                        (true, true) => (0, join0 + stroke),
                        (true, false) => (0, join1),
                        (false, true) => (join1 - stroke, length),
                        (false, false) => (join0, length),
                    };
                    let start = (breadth - thickness(weight)) / 2;
                    self.fill_axis(vertical, along, (start, start + thickness(weight)));
                }
                _ => {
                    // Two parallel lines; each one pairs with the arm of the other
                    // axis on its side.
                    let start = (breadth - stroke * 3) / 2;
                    for side in 0..2 {
                        let (own, other) = (across[side], across[1 - side]);
                        let along = match (toward_origin, own) {
                            // Inner corner: stop at the nearer line.
                            (true, DOUBLE) => (0, join0 + stroke),
                            (false, DOUBLE) => (join1 - stroke, length),
                            // Outer corner or crossing: reach the far edge.
                            (true, _) if own != NONE || other != NONE => (0, join1),
                            (false, _) if own != NONE || other != NONE => (join0, length),
                            (true, _) => (0, length / 2),
                            (false, _) => (length / 2, length),
                        };
                        let offset = start + side as i32 * stroke * 2;
                        self.fill_axis(vertical, along, (offset, offset + stroke));
                    }
                }
            }
        }
    }

    fn dashes(&mut self, code: u32, stroke: i32) {
        let (count, vertical) = match code {
            0x2504 | 0x2505 => (3, false),
            0x2506 | 0x2507 => (3, true),
            0x2508 | 0x2509 => (4, false),
            0x250A | 0x250B => (4, true),
            0x254C | 0x254D => (2, false),
            _ => (2, true),
        };
        // Heavy variants have odd code points.
        let thickness = if code % 2 == 1 { stroke * 2 } else { stroke };
        let (length, breadth) = if vertical {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        };
        let gap = (length / (count * 3)).max(1);
        let start = (breadth - thickness) / 2;
        for index in 0..count {
            let from = index * length / count;
            let to = ((index + 1) * length / count - gap).max(from + 1);
            self.fill_axis(vertical, (from, to), (start, start + thickness));
        }
    }

    /// Set each pixel to the coverage of a `stroke`-wide line whose distance from
    /// the pixel center is given by `distance`.
    fn stroke_by_distance(&mut self, stroke: i32, distance: impl Fn(f32, f32) -> f32) {
        let half = stroke as f32 / 2.0;
        for y in 0..self.height {
            for x in 0..self.width {
                let coverage = half + 0.5 - distance(x as f32 + 0.5, y as f32 + 0.5);
                let value = (coverage.clamp(0.0, 1.0) * 255.0) as u8;
                let pixel = &mut self.data[(y * self.width + x) as usize];
                *pixel = (*pixel).max(value);
            }
        }
    }

    /// Rounded corners ╭ ╮ ╯ ╰: a quarter circle plus a straight run to the cell edge.
    fn arc(&mut self, code: u32, stroke: i32) {
        // Direction of the two arms: +1 is right / down.
        let (sx, sy) = match code {
            0x256D => (1.0, 1.0),
            0x256E => (-1.0, 1.0),
            0x256F => (-1.0, -1.0),
            _ => (1.0, -1.0),
        };
        let (width, height) = (self.width as f32, self.height as f32);
        // Center lines of light vertical and horizontal strokes, to line up with them.
        let cx = ((self.width - stroke) / 2) as f32 + stroke as f32 / 2.0;
        let cy = ((self.height - stroke) / 2) as f32 + stroke as f32 / 2.0;
        let reach_x = if sx > 0.0 { width - cx } else { cx };
        let reach_y = if sy > 0.0 { height - cy } else { cy };
        let radius = reach_x.min(reach_y);
        let (ox, oy) = (cx + sx * radius, cy + sy * radius);

        self.stroke_by_distance(stroke, |x, y| {
            let (dx, dy) = ((x - ox) * sx, (y - oy) * sy);
            if dx <= 0.0 && dy <= 0.0 {
                // The quadrant holding the quarter circle.
                (dx.hypot(dy) - radius).abs()
            } else if dy > 0.0 && dx <= 0.0 {
                // Past the circle toward the vertical arm's edge.
                (x - cx).abs()
            } else if dx > 0.0 && dy <= 0.0 {
                (y - cy).abs()
            } else {
                f32::MAX
            }
        });
    }

    fn diagonals(&mut self, code: u32, stroke: i32) {
        let (width, height) = (self.width as f32, self.height as f32);
        let length = width.hypot(height);
        // Distance from the line through (0, y0) and (width, y1).
        let line =
            |x: f32, y: f32, y0: f32, y1: f32| ((y1 - y0) * x - width * (y - y0)).abs() / length;
        self.stroke_by_distance(stroke, |x, y| {
            let rising = line(x, y, height, 0.0);
            let falling = line(x, y, 0.0, height);
            match code {
                0x2571 => rising,
                0x2572 => falling,
                _ => rising.min(falling),
            }
        });
    }

    /// Fill quadrants given as bits: upper left, upper right, lower left, lower right.
    fn quadrants(&mut self, bits: u8) {
        let (width, height) = (self.width, self.height);
        let (half_x, half_y) = (half(width), half(height));
        let rects = [
            (0, 0, half_x, half_y),
            (half_x, 0, width, half_y),
            (0, half_y, half_x, height),
            (half_x, half_y, width, height),
        ];
        for (bit, (x0, y0, x1, y1)) in rects.into_iter().enumerate() {
            if bits & (1 << bit) != 0 {
                self.fill(x0, y0, x1, y1, 255);
            }
        }
    }

    fn block(&mut self, code: u32) {
        let (width, height) = (self.width, self.height);
        let (half_x, half_y) = (half(width), half(height));
        match code {
            0x2580 => self.fill(0, 0, width, half_y, 255),
            // Lower one eighth up to the full block.
            0x2581..=0x2588 => self.fill(0, eighth(height, 0x2588 - code), width, height, 255),
            // Left seven eighths down to one eighth.
            0x2589..=0x258F => self.fill(0, 0, eighth(width, 0x2590 - code), height, 255),
            0x2590 => self.fill(half_x, 0, width, height, 255),
            0x2591 => self.fill(0, 0, width, height, 64),
            0x2592 => self.fill(0, 0, width, height, 128),
            0x2593 => self.fill(0, 0, width, height, 191),
            0x2594 => self.fill(0, 0, width, eighth(height, 1), 255),
            0x2595 => self.fill(width - eighth(width, 1), 0, width, height, 255),
            0x2596 => self.quadrants(0b0100),
            0x2597 => self.quadrants(0b1000),
            0x2598 => self.quadrants(0b0001),
            0x2599 => self.quadrants(0b1101),
            0x259A => self.quadrants(0b1001),
            0x259B => self.quadrants(0b0111),
            0x259C => self.quadrants(0b1011),
            0x259D => self.quadrants(0b0010),
            0x259E => self.quadrants(0b0110),
            _ => self.quadrants(0b1110),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 9;
    const H: u32 = 17;

    /// Render as rows of '#' (covered) and '.' (empty).
    fn draw(ch: char, stroke: u32) -> Vec<String> {
        let data = rasterize(ch, W, H, stroke).unwrap();
        data.chunks(W as usize)
            .map(|row| {
                row.iter()
                    .map(|&v| if v > 127 { '#' } else { '.' })
                    .collect()
            })
            .collect()
    }

    fn column(rows: &[String], x: usize) -> String {
        rows.iter().map(|row| row.as_bytes()[x] as char).collect()
    }

    #[test]
    fn ignores_other_characters() {
        assert!(rasterize('a', W, H, 1).is_none());
        assert!(rasterize('→', W, H, 1).is_none());
    }

    #[test]
    fn straight_lines_span_the_whole_cell() {
        let horizontal = draw('─', 1);
        assert_eq!(horizontal[8], "#########");
        assert_eq!(horizontal.iter().filter(|row| row.contains('#')).count(), 1);

        let vertical = draw('│', 1);
        assert!(vertical.iter().all(|row| row == "....#...."));

        let heavy = draw('┃', 1);
        assert!(heavy.iter().all(|row| row == "...##...."));
    }

    #[test]
    fn corner_joins_without_overshoot() {
        let rows = draw('┌', 1);
        // Nothing above or to the left of the corner.
        assert!(rows[..8].iter().all(|row| !row.contains('#')));
        assert_eq!(rows[8], "....#####");
        assert!(rows[9..].iter().all(|row| row == "....#...."));
    }

    #[test]
    fn cross_is_symmetric() {
        let rows = draw('┼', 1);
        assert_eq!(rows[8], "#########");
        assert_eq!(column(&rows, 4), "#".repeat(H as usize));
    }

    #[test]
    fn half_lines_stop_at_the_center() {
        let rows = draw('╴', 1);
        assert_eq!(rows[8], "####.....");
        let rows = draw('╶', 1);
        assert_eq!(rows[8], "....#####");
    }

    #[test]
    fn double_lines_keep_their_gap() {
        let rows = draw('═', 1);
        assert_eq!(&rows[7..10], ["#########", ".........", "#########"]);

        // ╔: the outer line turns at the outer corner, the inner one at the inner.
        let rows = draw('╔', 1);
        assert_eq!(rows[7], "...######");
        assert_eq!(rows[8], "...#.....");
        assert_eq!(rows[9], "...#.####");
        assert_eq!(rows[16], "...#.#...");

        // ╬: the center stays open.
        let rows = draw('╬', 1);
        assert_eq!(rows[7], "####.####");
        assert_eq!(rows[8], ".........");
        assert_eq!(rows[9], "####.####");
        assert_eq!(rows[0], "...#.#...");
    }

    #[test]
    fn single_line_meets_double_line() {
        // ╟: the single arm touches only the nearer vertical line.
        let rows = draw('╟', 1);
        assert_eq!(rows[8], "...#.####");
        // ╫: the single line crosses both.
        let rows = draw('╫', 1);
        assert_eq!(rows[8], "#########");
        // ╤: the stem hangs from the lower line.
        let rows = draw('╤', 1);
        assert_eq!(
            &rows[7..11],
            ["#########", ".........", "#########", "....#...."]
        );
    }

    #[test]
    fn blocks() {
        assert!(draw('█', 1).iter().all(|row| row == "#########"));
        let lower_half = draw('▄', 1);
        assert_eq!(
            lower_half.iter().filter(|row| *row == "#########").count(),
            8
        );
        assert_eq!(lower_half[8], ".........");
        assert_eq!(lower_half[9], "#########");
        let left_half = draw('▌', 1);
        assert!(left_half.iter().all(|row| row == "#####...."));
        let quadrant = draw('▘', 1);
        assert_eq!(quadrant[0], "#####....");
        assert_eq!(quadrant[16], ".........");
        // Shades are uniform partial coverage.
        assert!(rasterize('▒', W, H, 1).unwrap().iter().all(|&v| v == 128));
    }

    #[test]
    fn arcs_reach_the_cell_edges() {
        let rows = draw('╭', 1);
        // Leaves through the bottom and the right edge, in line with │ and ─.
        assert_eq!(rows[16], "....#....");
        assert_eq!(rows[8].as_bytes()[8], b'#');
        assert!(rows[..7].iter().all(|row| !row.contains('#')));
    }
}
