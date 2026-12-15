//! Renderer: assembles a frame from the terminal state and draws it with wgpu.

mod atlas;
mod boxdraw;
mod cells;
mod chrome;
mod gpu;
mod text;

use std::sync::Arc;

use alacritty_terminal::event::EventListener;
use alacritty_terminal::term::Term;
use alacritty_terminal::term::search::Match;
use alacritty_terminal::vte::ansi::Rgb;
use anyhow::Result;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

pub use self::atlas::AtlasFull;
use self::atlas::GlyphAtlas;
use self::cells::{Frame, Quads};
pub use self::chrome::{
    ConfirmScene, MenuRow, MenuScene, PaletteRow, PaletteScene, SearchBarScene, TabBarScene,
    ToastScene,
};
pub use self::gpu::Presented;
use self::gpu::{Batch, Gpu, Instance};
use self::text::Style;
pub use self::text::{CellMetrics, Fonts};
use crate::config::CursorStyle;
use crate::input::ime::Preedit;
use crate::input::mouse::GridPosition;
use crate::pane::{PaneSize, Rect};
use crate::theme::Theme;
use crate::ui::scrollbar::Scrollbar;

/// Opacity of the visual bell flash (10%).
const BELL_ALPHA: u8 = 26;
/// Opacity of the scrollbar's thumb: faint until the pointer is on it.
const THUMB_ALPHA: u8 = 48;
const THUMB_HELD_ALPHA: u8 = 112;
/// Opacity of the marks for search matches along the scrollbar.
const MARK_ALPHA: u8 = 110;

/// How to draw one pane.
pub struct PaneScene<'a> {
    pub theme: &'a Theme,
    /// The pane's area in physical pixels, padding included.
    pub rect: Rect,
    /// The pane receives keyboard input: it is the active pane of a focused window.
    pub focused: bool,
    /// Fade the text, as in every pane but the active one.
    pub dimmed: bool,
    /// `false` during the "off" phase of a blinking cursor.
    pub cursor_visible: bool,
    /// Shape of the cursor when the application does not ask for one.
    pub cursor_style: CursorStyle,
    /// Text being composed by the input method.
    pub preedit: Option<&'a Preedit>,
    /// The visual bell is flashing.
    pub bell: bool,
    /// Short note shown in the top-right corner (`zoom`).
    pub label: Option<&'a str>,
    /// Search matches on screen, top to bottom.
    pub matches: &'a [Match],
    /// The match the search is at.
    pub current_match: Option<&'a Match>,
    /// Cells to underline: the URL a click would open.
    pub link: Option<&'a Match>,
    /// The scrollbar, when there is scrollback to move through.
    pub scrollbar: Option<&'a Scrollbar>,
    /// The pointer is on the scrollbar, or dragging it.
    pub scrollbar_held: bool,
    /// Lines with a search match, to mark along the scrollbar.
    pub marks: &'a [i32],
}

pub struct Renderer {
    gpu: Gpu,
    fonts: Fonts,
    atlas: GlyphAtlas,
    /// Scratch space for the pane being built.
    quads: Quads,
    /// The frame's quads in draw order, ready to upload.
    instances: Vec<Instance>,
    /// Runs of `instances` and the rectangle each is clipped to.
    batches: Vec<Batch>,
    /// Space around the grid in logical pixels.
    padding: f32,
    scale: f32,
}

fn quad(rect: Rect, color: Rgb, alpha: u8) -> Instance {
    Instance {
        pos: [rect.x, rect.y],
        size: [rect.width, rect.height],
        uv: [0.0, 0.0],
        color: [color.r, color.g, color.b, alpha],
        kind: gpu::KIND_RECT,
    }
}

impl Renderer {
    pub fn new(
        window: Arc<Window>,
        display: OwnedDisplayHandle,
        mut fonts: Fonts,
        padding: f32,
        opacity: f32,
    ) -> Result<Self> {
        let scale = window.scale_factor() as f32;
        fonts.set_scale(scale);
        let mut gpu = Gpu::new(window, display)?;
        gpu.set_opacity(opacity);
        let atlas = GlyphAtlas::new(&mut gpu);
        Ok(Self {
            gpu,
            fonts,
            atlas,
            quads: Quads::default(),
            instances: Vec::new(),
            batches: Vec::new(),
            padding,
            scale,
        })
    }

    /// Padding in physical pixels.
    pub fn padding_px(&self) -> f32 {
        (self.padding * self.scale).round()
    }

    /// Thickness of dividers (one logical pixel) in physical pixels.
    pub fn line_px(&self) -> f32 {
        self.scale.round().max(1.0)
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The whole surface in physical pixels.
    pub fn surface_rect(&self) -> Rect {
        let (width, height) = self.gpu.size();
        Rect::new(0.0, 0.0, width as f32, height as f32)
    }

    /// The grid that fits in a pane occupying `rect`.
    pub fn pane_size(&self, rect: Rect) -> PaneSize {
        let metrics = self.fonts.metrics();
        let padding = 2.0 * self.padding_px();
        PaneSize::fit(
            rect.width - padding,
            rect.height - padding,
            metrics.width,
            metrics.height,
        )
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.gpu.resize(width, height);
    }

    pub fn set_scale_factor(&mut self, scale: f32) {
        self.scale = scale;
        if self.fonts.set_scale(scale) {
            self.atlas.reset(&mut self.gpu);
        }
    }

    /// The cell under a pixel position, in a pane occupying `rect`.
    pub fn grid_position(&self, rect: Rect, x: f64, y: f64) -> GridPosition {
        let metrics = self.fonts.metrics();
        let padding = f64::from(self.padding_px());
        let size = self.pane_size(rect);
        GridPosition::from_pixel(
            x - f64::from(rect.x) - padding,
            y - f64::from(rect.y) - padding,
            f64::from(metrics.width),
            f64::from(metrics.height),
            usize::from(size.cols),
            usize::from(size.rows),
        )
    }

    pub fn fonts(&self) -> &Fonts {
        &self.fonts
    }

    pub fn metrics(&self) -> CellMetrics {
        self.fonts.metrics()
    }

    /// Cell geometry of the tab bar's text.
    pub fn ui_metrics(&self) -> CellMetrics {
        self.fonts.ui_metrics()
    }

    /// Font size in logical pixels.
    pub fn font_size(&self) -> f32 {
        self.fonts.font_size()
    }

    pub fn set_font_size(&mut self, font_size: f32) {
        if self.fonts.set_font_size(font_size) {
            self.atlas.reset(&mut self.gpu);
        }
    }

    /// Change the font family (empty: the OS default) and the line height.
    pub fn set_font(&mut self, font: &str, line_height: f32) {
        if self.fonts.set_font(font, line_height) {
            self.atlas.reset(&mut self.gpu);
        }
    }

    /// Set the space around the grid, in logical pixels.
    pub fn set_padding(&mut self, padding: f32) {
        self.padding = padding;
    }

    /// Set how opaque the background of the window is.
    pub fn set_opacity(&mut self, opacity: f32) {
        self.gpu.set_opacity(opacity);
    }

    /// Start a new frame. Follow with `draw_pane` / `fill`, then `present`.
    pub fn begin_frame(&mut self) {
        self.instances.clear();
        self.batches.clear();
    }

    /// Throw away the cached glyphs. Needed when the atlas fills up in the middle
    /// of a frame: glyphs placed so far are then invalid, so start the frame over.
    pub fn reset_atlas(&mut self) {
        self.atlas.reset(&mut self.gpu);
    }

    fn clip(&self, rect: Rect) -> [u32; 4] {
        let (width, height) = self.gpu.size();
        let left = rect.x.clamp(0.0, width as f32) as u32;
        let top = rect.y.clamp(0.0, height as f32) as u32;
        let right = rect.right().clamp(0.0, width as f32) as u32;
        let bottom = rect.bottom().clamp(0.0, height as f32) as u32;
        [
            left,
            top,
            right.saturating_sub(left),
            bottom.saturating_sub(top),
        ]
    }

    /// Add a pane to the frame. Call with its terminal locked. Returns where text
    /// is being entered (x, y, width, height in physical pixels), unless that is
    /// scrolled out of view.
    pub fn draw_pane<T: EventListener>(
        &mut self,
        term: &Term<T>,
        scene: &PaneScene<'_>,
    ) -> Result<Option<[f32; 4]>, AtlasFull> {
        let rect = scene.rect;
        let padding = self.padding_px();
        let metrics = self.fonts.metrics();
        let frame = Frame {
            theme: scene.theme,
            metrics,
            origin: [rect.x + padding, rect.y + padding],
            focused: scene.focused,
            dimmed: scene.dimmed,
            cursor_visible: scene.cursor_visible,
            cursor_style: scene.cursor_style,
            preedit: scene.preedit,
            matches: scene.matches,
            current_match: scene.current_match,
            link: scene.link,
        };
        self.quads.clear();
        cells::build(
            term,
            &frame,
            &mut self.atlas,
            &mut self.fonts,
            &self.gpu,
            &mut self.quads,
        )?;

        let start = self.instances.len() as u32;
        self.instances.extend_from_slice(&self.quads.rects);
        self.instances.extend_from_slice(&self.quads.glyphs);
        self.instances.extend_from_slice(&self.quads.overlays);

        if let Some(label) = scene.label {
            // Over the right end of the first line, on a patch of background.
            let width = label.width() as f32 * metrics.width;
            let x = (rect.right() - padding - width).max(rect.x);
            let y = rect.y + padding;
            self.instances.push(quad(
                Rect::new(x - metrics.width, y, width + metrics.width, metrics.height),
                scene.theme.background,
                255,
            ));
            self.text(
                label,
                x,
                y + metrics.baseline,
                scene.theme.muted,
                Style::default(),
            )?;
        }
        if let Some(bar) = scene.scrollbar {
            let scale = self.scale;
            for &line in scene.marks {
                self.instances
                    .push(quad(bar.mark(line, scale), scene.theme.accent, MARK_ALPHA));
            }
            let alpha = if scene.scrollbar_held {
                THUMB_HELD_ALPHA
            } else {
                THUMB_ALPHA
            };
            let thumb = Instance {
                kind: gpu::round_kind(bar.thumb.width / 2.0),
                ..quad(bar.thumb, scene.theme.foreground, alpha)
            };
            self.instances.push(thumb);
        }
        if scene.bell {
            // Visual bell: a faint wash of the accent color over the pane.
            self.instances
                .push(quad(rect, scene.theme.accent, BELL_ALPHA));
        }

        self.batches.push(Batch {
            start,
            end: self.instances.len() as u32,
            clip: self.clip(rect),
        });
        Ok(self.quads.cursor_area)
    }

    /// Append a line of text to the instances, starting at `x` on `baseline`.
    fn text(
        &mut self,
        text: &str,
        x: f32,
        baseline: f32,
        color: Rgb,
        style: Style,
    ) -> Result<(), AtlasFull> {
        let cell = if style.ui {
            self.fonts.ui_metrics().width
        } else {
            self.fonts.metrics().width
        };
        let mut column = 0;
        for ch in text.chars() {
            let cells = ch.width().unwrap_or(0);
            if cells == 0 {
                continue;
            }
            let slot = self
                .atlas
                .glyph(&mut self.fonts, &self.gpu, ch, style, cells)?;
            if let Some(slot) = slot {
                self.instances.push(cells::glyph(
                    &slot,
                    x + column as f32 * cell,
                    baseline,
                    color,
                    255,
                ));
            }
            column += cells;
        }
        Ok(())
    }

    /// Add a solid rectangle (a divider between panes) to the frame.
    pub fn fill(&mut self, rect: Rect, color: Rgb) {
        let start = self.instances.len() as u32;
        self.instances.push(quad(rect, color, 255));
        self.batches.push(Batch {
            start,
            end: start + 1,
            clip: self.clip(rect),
        });
    }

    /// Draw the frame.
    pub fn present(&mut self, theme: &Theme) -> Presented {
        let background = theme.background;
        self.gpu.render(
            &self.instances,
            &self.batches,
            [background.r, background.g, background.b],
        )
    }
}
