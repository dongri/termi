//! Glyph atlas: rasterized glyphs packed into two textures (coverage masks and
//! color emoji) plus the cache that maps characters to their place in them.

use std::collections::HashMap;

use super::gpu::Gpu;
use super::text::{Fonts, Raster, Style};

const MASK_INITIAL_SIZE: u32 = 1024;
const COLOR_INITIAL_SIZE: u32 = 512;
const MAX_SIZE: u32 = 4096;

/// The atlas ran out of room. The caller must `reset` it and rebuild the frame,
/// because glyphs it already placed are gone.
#[derive(Debug)]
pub struct AtlasFull;

/// Where a glyph lives in the atlas and how to place it in a cell.
#[derive(Clone, Copy, Debug)]
pub struct GlyphSlot {
    pub uv: [u16; 2],
    pub size: [u16; 2],
    /// Offset from the cell's left edge.
    pub left: i16,
    /// Offset from the baseline (negative is up).
    pub top: i16,
    /// Lives in the color atlas.
    pub color: bool,
}

/// Shelf packer: fills rows left to right, top to bottom.
#[derive(Debug)]
struct Shelf {
    size: u32,
    x: u32,
    y: u32,
    row_height: u32,
}

impl Shelf {
    fn new(size: u32) -> Self {
        Self {
            size,
            x: 0,
            y: 0,
            row_height: 0,
        }
    }

    fn alloc(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width > self.size {
            return None;
        }
        if self.x + width > self.size {
            self.y += self.row_height;
            self.x = 0;
            self.row_height = 0;
        }
        if self.y + height > self.size {
            return None;
        }
        let position = (self.x, self.y);
        self.x += width;
        self.row_height = self.row_height.max(height);
        Some(position)
    }
}

struct Page {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    format: wgpu::TextureFormat,
    shelf: Shelf,
    full: bool,
}

impl Page {
    fn new(gpu: &Gpu, format: wgpu::TextureFormat, size: u32) -> Self {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("termi glyph atlas"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            format,
            shelf: Shelf::new(size),
            full: false,
        }
    }

    fn insert(&mut self, gpu: &Gpu, raster: &Raster) -> Result<[u16; 2], AtlasFull> {
        let Some((x, y)) = self.shelf.alloc(raster.width, raster.height) else {
            self.full = true;
            return Err(AtlasFull);
        };
        let bytes_per_pixel = if raster.color { 4 } else { 1 };
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &raster.data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(raster.width * bytes_per_pixel),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: raster.width,
                height: raster.height,
                depth_or_array_layers: 1,
            },
        );
        Ok([x as u16, y as u16])
    }

    /// Forget every allocation. A page that filled up is replaced by one twice the
    /// size, up to `max_size`.
    fn reset(&mut self, gpu: &Gpu, max_size: u32) {
        let size = self.shelf.size;
        if self.full && size < max_size {
            *self = Self::new(gpu, self.format, (size * 2).min(max_size));
        } else {
            self.shelf = Shelf::new(size);
            self.full = false;
        }
    }
}

pub struct GlyphAtlas {
    mask: Page,
    color: Page,
    max_size: u32,
    /// Single characters, keyed by (char, style). `None` means nothing to draw.
    chars: HashMap<(char, Style), Option<GlyphSlot>>,
    /// Characters with combining marks, keyed by (text, style).
    clusters: HashMap<(Box<str>, Style), Option<GlyphSlot>>,
}

impl GlyphAtlas {
    pub fn new(gpu: &mut Gpu) -> Self {
        let max_size = MAX_SIZE.min(gpu.device.limits().max_texture_dimension_2d);
        let atlas = Self {
            mask: Page::new(
                gpu,
                wgpu::TextureFormat::R8Unorm,
                MASK_INITIAL_SIZE.min(max_size),
            ),
            color: Page::new(
                gpu,
                wgpu::TextureFormat::Rgba8Unorm,
                COLOR_INITIAL_SIZE.min(max_size),
            ),
            max_size,
            chars: HashMap::new(),
            clusters: HashMap::new(),
        };
        gpu.bind_atlas(&atlas.mask.view, &atlas.color.view);
        atlas
    }

    /// Drop every cached glyph: after the atlas filled up, or when the font or
    /// scale changed. Pages that filled up grow.
    pub fn reset(&mut self, gpu: &mut Gpu) {
        self.chars.clear();
        self.clusters.clear();
        self.mask.reset(gpu, self.max_size);
        self.color.reset(gpu, self.max_size);
        gpu.bind_atlas(&self.mask.view, &self.color.view);
    }

    /// Glyph for a single character occupying `cells` columns.
    pub fn glyph(
        &mut self,
        fonts: &mut Fonts,
        gpu: &Gpu,
        ch: char,
        style: Style,
        cells: usize,
    ) -> Result<Option<GlyphSlot>, AtlasFull> {
        if let Some(slot) = self.chars.get(&(ch, style)) {
            return Ok(*slot);
        }
        let raster = fonts.rasterize(ch.encode_utf8(&mut [0; 4]), style, cells);
        let slot = self.store(gpu, raster)?;
        self.chars.insert((ch, style), slot);
        Ok(slot)
    }

    /// Glyph for a character followed by combining marks.
    pub fn cluster(
        &mut self,
        fonts: &mut Fonts,
        gpu: &Gpu,
        text: &str,
        style: Style,
        cells: usize,
    ) -> Result<Option<GlyphSlot>, AtlasFull> {
        let key = (Box::from(text), style);
        if let Some(slot) = self.clusters.get(&key) {
            return Ok(*slot);
        }
        let raster = fonts.rasterize(text, style, cells);
        let slot = self.store(gpu, raster)?;
        self.clusters.insert(key, slot);
        Ok(slot)
    }

    fn store(&mut self, gpu: &Gpu, raster: Option<Raster>) -> Result<Option<GlyphSlot>, AtlasFull> {
        let Some(raster) = raster else {
            return Ok(None);
        };
        if raster.width > self.max_size || raster.height > self.max_size {
            // Larger than the atlas can ever be: undrawable, rather than a reason to
            // reset the atlas on every frame.
            return Ok(None);
        }
        let page = if raster.color {
            &mut self.color
        } else {
            &mut self.mask
        };
        let uv = page.insert(gpu, &raster)?;
        Ok(Some(GlyphSlot {
            uv,
            size: [raster.width as u16, raster.height as u16],
            left: raster.left as i16,
            top: raster.top as i16,
            color: raster.color,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_fills_rows_then_wraps() {
        let mut shelf = Shelf::new(10);
        assert_eq!(shelf.alloc(4, 3), Some((0, 0)));
        assert_eq!(shelf.alloc(4, 5), Some((4, 0)));
        // Does not fit in the remaining 2 pixels: starts a new row below the tallest glyph.
        assert_eq!(shelf.alloc(4, 2), Some((0, 5)));
        assert_eq!(shelf.alloc(6, 2), Some((4, 5)));
    }

    #[test]
    fn shelf_reports_when_full() {
        let mut shelf = Shelf::new(8);
        assert_eq!(shelf.alloc(8, 8), Some((0, 0)));
        assert_eq!(shelf.alloc(1, 1), None);
        assert_eq!(Shelf::new(8).alloc(9, 1), None);
        assert_eq!(Shelf::new(8).alloc(1, 9), None);
    }
}
