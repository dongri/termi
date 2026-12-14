//! Font loading, cell metrics and glyph rasterization (cosmic-text).
//! Shaping and font fallback are cosmic-text's job; this module only asks it for
//! the bitmap of one cell's worth of text.

use cosmic_text::{
    Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, Style as FontStyle, SwashCache,
    SwashContent, SwashImage, Weight,
};

use super::boxdraw;
use crate::platform;

/// Cell geometry in physical pixels. All values are whole numbers.
#[derive(Clone, Copy, Debug)]
pub struct CellMetrics {
    pub width: f32,
    pub height: f32,
    /// Distance from the top of a cell to the text baseline.
    pub baseline: f32,
    /// Thickness of thin lines: box drawing, underlines, the bar cursor.
    pub stroke: f32,
    /// Distance from the top of a cell to the top of an underline.
    pub underline: f32,
    /// Distance from the top of a cell to the top of a strikethrough line.
    pub strikeout: f32,
}

/// Font size of the tab bar in logical pixels. It does not follow the terminal's
/// font size, so the bar keeps its height.
const UI_FONT_SIZE: f32 = 13.0;
const UI_LINE_HEIGHT: f32 = 1.2;

/// Font style of a glyph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    /// Text of the UI (tab titles) instead of the terminal: drawn at the UI font size.
    pub ui: bool,
}

/// A rasterized glyph (or cluster) ready for the atlas.
pub struct Raster {
    /// Offset of the bitmap's left edge from the cell's left edge.
    pub left: i32,
    /// Offset of the bitmap's top edge from the baseline (negative is up).
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// RGBA (emoji) instead of a one-byte-per-pixel coverage mask.
    pub color: bool,
    pub data: Vec<u8>,
}

pub struct Fonts {
    system: FontSystem,
    swash: SwashCache,
    /// Scratch buffer reused for every shaping request.
    buffer: Buffer,
    /// Primary family; `None` uses the system's generic monospace font.
    family: Option<String>,
    /// Font size in logical pixels.
    font_size: f32,
    /// Line height as a multiple of the font size.
    line_height: f32,
    scale: f32,
    /// Font size and line height in physical pixels: terminal, then UI.
    sizes: [(f32, f32); 2],
    /// Which of `sizes` the scratch buffer is set to.
    buffer_ui: Option<bool>,
    metrics: CellMetrics,
    ui_metrics: CellMetrics,
}

fn has_family(system: &FontSystem, name: &str) -> bool {
    system.db().faces().any(|face| {
        face.families
            .iter()
            .any(|(family, _)| family.eq_ignore_ascii_case(name))
    })
}

/// The family to draw with: `font` if it is set and installed, else the first
/// of the OS defaults that is. `None` leaves it to the system's monospace font.
fn choose_family(system: &FontSystem, font: &str) -> Option<String> {
    let family = (!font.is_empty())
        .then_some(font)
        .into_iter()
        .chain(platform::DEFAULT_FONTS.iter().copied())
        .find(|name| {
            let found = has_family(system, name);
            if !found {
                log::debug!("font family {name:?} is not installed");
            }
            found
        })
        .map(str::to_owned);
    log::debug!("font family: {family:?}");
    family
}

impl Fonts {
    /// Scan the system fonts. This is the slowest part of startup (tens to hundreds
    /// of milliseconds), so the app runs it on a background thread.
    pub fn load(font: &str, font_size: f32, line_height: f32) -> Self {
        let mut system = FontSystem::new();
        let family = choose_family(&system, font);

        let buffer = Buffer::new(
            &mut system,
            Metrics::new(font_size, font_size * line_height),
        );
        let unknown = CellMetrics {
            width: 1.0,
            height: 1.0,
            baseline: 1.0,
            stroke: 1.0,
            underline: 1.0,
            strikeout: 0.0,
        };
        let mut fonts = Self {
            system,
            swash: SwashCache::new(),
            buffer,
            family,
            font_size,
            line_height,
            scale: 1.0,
            sizes: [(1.0, 1.0); 2],
            buffer_ui: None,
            metrics: unknown,
            ui_metrics: unknown,
        };
        fonts.update_metrics();
        fonts
    }

    /// The same fonts once more, for another window. Unlike `load` this does
    /// not scan the system: the list of installed fonts is copied.
    pub fn duplicate(&self) -> Self {
        let mut system = FontSystem::new_with_locale_and_db(
            self.system.locale().to_owned(),
            self.system.db().clone(),
        );
        let buffer = Buffer::new(
            &mut system,
            Metrics::new(self.font_size, self.font_size * self.line_height),
        );
        Self {
            system,
            swash: SwashCache::new(),
            buffer,
            family: self.family.clone(),
            font_size: self.font_size,
            line_height: self.line_height,
            scale: self.scale,
            sizes: self.sizes,
            buffer_ui: None,
            metrics: self.metrics,
            ui_metrics: self.ui_metrics,
        }
    }

    /// Whether a font family is installed.
    pub fn has_family(&self, name: &str) -> bool {
        has_family(&self.system, name)
    }

    /// Change the font family (empty: the OS default) and the line height.
    /// Returns `true` if something changed, in which case every cached glyph is
    /// stale.
    pub fn set_font(&mut self, font: &str, line_height: f32) -> bool {
        let family = choose_family(&self.system, font);
        if family == self.family && line_height == self.line_height {
            return false;
        }
        self.family = family;
        self.line_height = line_height;
        self.update_metrics();
        true
    }

    pub fn metrics(&self) -> CellMetrics {
        self.metrics
    }

    /// Cell geometry of UI text (`Style::ui`).
    pub fn ui_metrics(&self) -> CellMetrics {
        self.ui_metrics
    }

    /// Set the display scale factor. Returns `true` if the metrics changed, in which
    /// case every cached glyph is stale.
    pub fn set_scale(&mut self, scale: f32) -> bool {
        if scale == self.scale {
            return false;
        }
        self.scale = scale;
        self.update_metrics();
        true
    }

    /// Font size in logical pixels.
    pub fn font_size(&self) -> f32 {
        self.font_size
    }

    /// Returns `true` if the metrics changed, in which case every cached glyph is stale.
    pub fn set_font_size(&mut self, font_size: f32) -> bool {
        if font_size == self.font_size {
            return false;
        }
        self.font_size = font_size;
        self.update_metrics();
        true
    }

    fn update_metrics(&mut self) {
        let size = |font_size: f32, line_height: f32| {
            let font_px = font_size * self.scale;
            (font_px, (font_px * line_height).round().max(1.0))
        };
        self.sizes = [
            size(self.font_size, self.line_height),
            size(UI_FONT_SIZE, UI_LINE_HEIGHT),
        ];
        self.buffer_ui = None;
        self.metrics = self.measure(false);
        self.ui_metrics = self.measure(true);
        log::debug!("cell metrics at scale {}: {:?}", self.scale, self.metrics);
    }

    fn measure(&mut self, ui: bool) -> CellMetrics {
        let (font_px, line_px) = self.sizes[usize::from(ui)];
        let style = Style {
            ui,
            ..Style::default()
        };
        let (advance, baseline) = self
            .shape("M", style)
            .map_or((font_px * 0.6, line_px * 0.8), |shaped| {
                (shaped.width, shaped.baseline)
            });
        let baseline = baseline.round();
        let stroke = (font_px * 0.08).round().max(1.0);
        CellMetrics {
            width: advance.round().max(1.0),
            height: line_px,
            baseline,
            stroke,
            underline: (baseline + stroke).min(line_px - stroke),
            strikeout: baseline - (font_px * 0.3).round(),
        }
    }

    fn shape(&mut self, text: &str, style: Style) -> Option<Shaped> {
        if self.buffer_ui != Some(style.ui) {
            let (font_px, line_px) = self.sizes[usize::from(style.ui)];
            self.buffer.set_metrics(Metrics::new(font_px, line_px));
            self.buffer_ui = Some(style.ui);
        }
        let family = self
            .family
            .as_deref()
            .map_or(Family::Monospace, Family::Name);
        let weight = if style.bold {
            Weight::BOLD
        } else {
            Weight::NORMAL
        };
        let slant = if style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        let attrs = Attrs::new().family(family).weight(weight).style(slant);
        self.buffer.set_text(text, &attrs, Shaping::Advanced, None);
        self.buffer.shape_until_scroll(&mut self.system, false);

        let run = self.buffer.layout_runs().next()?;
        Some(Shaped {
            glyphs: run
                .glyphs
                .iter()
                .map(|glyph| {
                    let physical = glyph.physical((0.0, 0.0), 1.0);
                    (physical.cache_key, physical.x, physical.y)
                })
                .collect(),
            width: run.line_w,
            baseline: run.line_y,
        })
    }

    /// Rasterize the text of one cell. `cells` is how many columns it occupies (2 for
    /// wide characters). Returns `None` when there is nothing to draw.
    pub fn rasterize(&mut self, text: &str, style: Style, cells: usize) -> Option<Raster> {
        if !style.ui
            && let Some(raster) = self.box_drawing(text)
        {
            return Some(raster);
        }
        let shaped = self.shape(text, style)?;
        let cell_width = if style.ui {
            self.ui_metrics.width
        } else {
            self.metrics.width
        };

        // Fallback fonts are not monospace; center wide glyphs in their two cells.
        let center = if cells > 1 {
            ((cells as f32 * cell_width - shaped.width) / 2.0)
                .round()
                .max(0.0) as i32
        } else {
            0
        };

        let mut images = shaped.glyphs.into_iter().filter_map(|(key, x, y)| {
            let image = self.swash.get_image_uncached(&mut self.system, key)?;
            (image.placement.width > 0 && image.placement.height > 0).then_some((image, x, y))
        });
        let (first, x, y) = images.next()?;
        let mut raster = Raster::from_image(first, x + center, y);
        // Anything further is a combining mark or part of a cluster: merge it in.
        for (image, x, y) in images {
            raster.merge(Raster::from_image(image, x + center, y));
        }
        Some(raster)
    }
}

impl Fonts {
    /// Box-drawing and block characters are drawn to fill the cell instead of
    /// taken from the font, so lines join across cells at any line height.
    fn box_drawing(&self, text: &str) -> Option<Raster> {
        let mut chars = text.chars();
        let (Some(ch), None) = (chars.next(), chars.next()) else {
            return None;
        };
        let CellMetrics {
            width,
            height,
            baseline,
            stroke,
            ..
        } = self.metrics;
        let data = boxdraw::rasterize(ch, width as u32, height as u32, stroke as u32)?;
        Some(Raster {
            left: 0,
            top: -(baseline as i32),
            width: width as u32,
            height: height as u32,
            color: false,
            data,
        })
    }
}

/// Result of shaping one cell's text.
struct Shaped {
    /// Glyphs with their pen position.
    glyphs: Vec<(CacheKey, i32, i32)>,
    width: f32,
    baseline: f32,
}

impl Raster {
    fn from_image(image: SwashImage, x: i32, y: i32) -> Self {
        Self {
            left: x + image.placement.left,
            top: y - image.placement.top,
            width: image.placement.width,
            height: image.placement.height,
            color: image.content == SwashContent::Color,
            data: image.data,
        }
    }

    fn bytes_per_pixel(&self) -> usize {
        if self.color { 4 } else { 1 }
    }

    /// Convert a coverage mask to white RGBA so it can be merged with color glyphs.
    fn into_color(mut self) -> Self {
        if !self.color {
            self.data = self
                .data
                .iter()
                .flat_map(|&alpha| [255, 255, 255, alpha])
                .collect();
            self.color = true;
        }
        self
    }

    /// Draw `other` over `self`, growing the bitmap to cover both.
    fn merge(&mut self, other: Raster) {
        let color = self.color || other.color;
        let mut base = std::mem::replace(self, Raster::empty(color));
        let mut other = other;
        if color {
            base = base.into_color();
            other = other.into_color();
        }

        let left = base.left.min(other.left);
        let top = base.top.min(other.top);
        let right = (base.left + base.width as i32).max(other.left + other.width as i32);
        let bottom = (base.top + base.height as i32).max(other.top + other.height as i32);
        let (width, height) = ((right - left) as u32, (bottom - top) as u32);
        let bpp = base.bytes_per_pixel();
        let mut data = vec![0u8; width as usize * height as usize * bpp];

        for part in [&base, &other] {
            let dx = (part.left - left) as usize;
            let dy = (part.top - top) as usize;
            for row in 0..part.height as usize {
                let src =
                    &part.data[row * part.width as usize * bpp..][..part.width as usize * bpp];
                let dst = &mut data[((dy + row) * width as usize + dx) * bpp..][..src.len()];
                if color {
                    let (dst, src) = (dst.as_chunks_mut::<4>().0, src.as_chunks::<4>().0);
                    for (dst, src) in dst.iter_mut().zip(src) {
                        // Straight-alpha "over".
                        let (src_a, dst_a) = (u32::from(src[3]), u32::from(dst[3]));
                        let dst_weight = dst_a * (255 - src_a) / 255;
                        let out_a = src_a + dst_weight;
                        if out_a == 0 {
                            continue;
                        }
                        for channel in 0..3 {
                            let blended = u32::from(src[channel]) * src_a
                                + u32::from(dst[channel]) * dst_weight;
                            dst[channel] = (blended / out_a) as u8;
                        }
                        dst[3] = out_a as u8;
                    }
                } else {
                    for (dst, src) in dst.iter_mut().zip(src) {
                        *dst = (*dst).max(*src);
                    }
                }
            }
        }

        *self = Raster {
            left,
            top,
            width,
            height,
            color,
            data,
        };
    }

    fn empty(color: bool) -> Self {
        Self {
            left: 0,
            top: 0,
            width: 0,
            height: 0,
            color,
            data: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(left: i32, top: i32, width: u32, height: u32, value: u8) -> Raster {
        Raster {
            left,
            top,
            width,
            height,
            color: false,
            data: vec![value; (width * height) as usize],
        }
    }

    #[test]
    fn merge_grows_to_cover_both_masks() {
        let mut base = mask(0, -4, 2, 4, 100);
        base.merge(mask(1, -6, 2, 2, 200));
        assert_eq!(
            (base.left, base.top, base.width, base.height),
            (0, -6, 3, 6)
        );
        // Row 0 holds only the mark, shifted right by one pixel.
        assert_eq!(&base.data[0..3], &[0, 200, 200]);
        // Row 2 is the first row of the base glyph.
        assert_eq!(&base.data[6..9], &[100, 100, 0]);
    }

    #[test]
    fn merge_with_color_converts_masks() {
        let mut base = mask(0, 0, 1, 1, 128);
        let emoji = Raster {
            left: 1,
            top: 0,
            width: 1,
            height: 1,
            color: true,
            data: vec![10, 20, 30, 255],
        };
        base.merge(emoji);
        assert!(base.color);
        assert_eq!(base.data, vec![255, 255, 255, 128, 10, 20, 30, 255]);
    }
}
