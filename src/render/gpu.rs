//! wgpu setup: surface, the single quad pipeline, and frame submission.

use std::sync::Arc;

use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

/// Solid rectangle.
pub const KIND_RECT: u32 = 0;
/// Glyph from the mask atlas, tinted with the instance color.
pub const KIND_MASK: u32 = 1;
/// Glyph from the color atlas (emoji).
pub const KIND_COLOR: u32 = 2;
/// A rectangle with rounded corners; see `round_kind`.
pub const KIND_ROUND: u32 = 3;

/// An × from corner to corner of the quad; see `cross_kind`.
pub const KIND_CROSS: u32 = 4;

/// The `kind` of a rounded rectangle with corners of `radius` pixels.
pub fn round_kind(radius: f32) -> u32 {
    KIND_ROUND | (((radius * 4.0).round().max(0.0) as u32) << 8)
}

/// The `kind` of an × whose bars are `stroke` pixels thick.
pub fn cross_kind(stroke: f32) -> u32 {
    KIND_CROSS | (((stroke * 4.0).round().max(0.0) as u32) << 8)
}

/// One quad. Layout must match `Instance` in shader.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Instance {
    /// Top-left corner in physical pixels.
    pub pos: [f32; 2],
    pub size: [f32; 2],
    /// Top-left texel in the atlas (glyphs only).
    pub uv: [f32; 2],
    pub color: [u8; 4],
    pub kind: u32,
}

const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Float32x2,
    1 => Float32x2,
    2 => Float32x2,
    3 => Unorm8x4,
    4 => Uint32,
];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    screen: [f32; 2],
    srgb: f32,
    _pad: f32,
}

/// What happened to a frame.
pub enum Presented {
    Done,
    /// The surface had to be reconfigured; draw again.
    Retry,
    /// The window is not visible; nothing to do until it is.
    Skipped,
}

/// A run of instances drawn with one clip rectangle.
#[derive(Clone, Copy, Debug)]
pub struct Batch {
    pub start: u32,
    pub end: u32,
    /// Clip rectangle (x, y, width, height) in physical pixels.
    pub clip: [u32; 4],
}

pub struct Gpu {
    surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    bind_group: Option<wgpu::BindGroup>,
    globals: wgpu::Buffer,
    instances: wgpu::Buffer,
    instance_capacity: usize,
    /// The surface format is sRGB, so the shader linearizes colors on output.
    srgb: bool,
    /// How the surface can be blended with what is behind the window.
    alpha_modes: Vec<wgpu::CompositeAlphaMode>,
    /// Opacity of the frame's background. Below 1.0 only while the surface is
    /// blended with what is behind it.
    opacity: f32,
}

impl Gpu {
    pub fn new(window: Arc<Window>, display: OwnedDisplayHandle) -> Result<Self> {
        let size = window.inner_size();

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(display),
        ));
        let surface = instance
            .create_surface(window)
            .context("failed to create a surface")?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            // A terminal does not need the discrete GPU.
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .context("no usable graphics adapter")?;
        log::debug!("adapter: {:?}", adapter.get_info());

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("termi"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .context("failed to open the graphics device")?;

        // Blend in gamma space like other terminals do, so text weight matches them:
        // prefer a non-sRGB surface and pass theme colors through untouched.
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|format| format.remove_srgb_suffix() == *format);
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("the surface is not supported by the graphics adapter")?;
        let srgb = format.is_none();
        config.format = format.unwrap_or(config.format);
        config.present_mode = wgpu::PresentMode::Fifo;
        if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            config.alpha_mode = wgpu::CompositeAlphaMode::Opaque;
        }
        surface.configure(&device, &config);

        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("termi bindings"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
            ],
        });

        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("termi layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("termi quads"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Instance>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &INSTANCE_ATTRIBUTES,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("termi globals"),
            size: size_of::<Globals>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instance_capacity = 4096;
        let instances = Self::create_instance_buffer(&device, instance_capacity);

        let gpu = Self {
            surface,
            device,
            queue,
            config,
            pipeline,
            bind_layout,
            bind_group: None,
            globals,
            instances,
            instance_capacity,
            srgb,
            alpha_modes: caps.alpha_modes,
            opacity: 1.0,
        };
        gpu.write_globals();
        Ok(gpu)
    }

    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("termi instances"),
            size: (capacity * size_of::<Instance>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn write_globals(&self) {
        let globals = Globals {
            screen: [self.config.width as f32, self.config.height as f32],
            srgb: if self.srgb { 1.0 } else { 0.0 },
            _pad: 0.0,
        };
        self.queue
            .write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
    }

    /// Surface size in physical pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width, height) == self.size() {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.write_globals();
    }

    /// Let what is behind the window show through the background of the frame
    /// (`opacity` below 1.0), if the system can do that.
    pub fn set_opacity(&mut self, opacity: f32) {
        use wgpu::CompositeAlphaMode as Mode;

        let supported = |mode| self.alpha_modes.contains(&mode);
        let mode = if opacity < 1.0 && supported(Mode::PreMultiplied) {
            Mode::PreMultiplied
        } else if opacity < 1.0 && supported(Mode::PostMultiplied) {
            Mode::PostMultiplied
        } else if supported(Mode::Opaque) {
            // Also when it is not needed: an opaque surface is cheaper to show.
            Mode::Opaque
        } else {
            self.config.alpha_mode
        };
        let blended = matches!(mode, Mode::PreMultiplied | Mode::PostMultiplied);
        if opacity < 1.0 && !blended {
            log::warn!("this system cannot show a translucent window; `opacity` is ignored");
        }
        self.opacity = if blended { opacity } else { 1.0 };
        if mode != self.config.alpha_mode {
            self.config.alpha_mode = mode;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Point the pipeline at the atlas textures. Call again whenever they are recreated.
    pub fn bind_atlas(&mut self, mask: &wgpu::TextureView, color: &wgpu::TextureView) {
        self.bind_group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("termi bindings"),
            layout: &self.bind_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(mask),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(color),
                },
            ],
        }));
    }

    /// Draw `instances` batch by batch, in order, over `clear` (an sRGB color) and
    /// present the frame.
    pub fn render(
        &mut self,
        instances: &[Instance],
        batches: &[Batch],
        clear: [u8; 3],
    ) -> Presented {
        use wgpu::CurrentSurfaceTexture as Current;

        let (frame, suboptimal) = match self.surface.get_current_texture() {
            Current::Success(frame) => (frame, false),
            Current::Suboptimal(frame) => (frame, true),
            Current::Outdated | Current::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Presented::Retry;
            }
            Current::Timeout => return Presented::Retry,
            Current::Occluded => return Presented::Skipped,
            Current::Validation => {
                log::error!("validation error while acquiring the surface texture");
                return Presented::Skipped;
            }
        };

        if instances.len() > self.instance_capacity {
            self.instance_capacity = instances.len().next_power_of_two();
            self.instances = Self::create_instance_buffer(&self.device, self.instance_capacity);
        }
        self.queue
            .write_buffer(&self.instances, 0, bytemuck::cast_slice(instances));

        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if !self.srgb {
                value
            } else if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        // Everything drawn over the background is blended as premultiplied alpha,
        // so the frame comes out premultiplied if the background starts that way.
        let alpha = f64::from(self.opacity);
        let weight = match self.config.alpha_mode {
            wgpu::CompositeAlphaMode::PreMultiplied => alpha,
            _ => 1.0,
        };
        let clear = wgpu::Color {
            r: channel(clear[0]) * weight,
            g: channel(clear[1]) * weight,
            b: channel(clear[2]) * weight,
            a: alpha,
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("termi frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(bind_group) = &self.bind_group
                && !instances.is_empty()
            {
                let bytes = size_of_val(instances) as wgpu::BufferAddress;
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, bind_group, &[]);
                pass.set_vertex_buffer(0, self.instances.slice(..bytes));
                let (width, height) = (self.config.width, self.config.height);
                for batch in batches {
                    // The scissor rectangle has to lie inside the surface.
                    let [x, y, w, h] = batch.clip;
                    let (x, y) = (x.min(width), y.min(height));
                    let (w, h) = (w.min(width - x), h.min(height - y));
                    let end = batch.end.min(instances.len() as u32);
                    if w == 0 || h == 0 || batch.start >= end {
                        continue;
                    }
                    pass.set_scissor_rect(x, y, w, h);
                    pass.draw(0..4, batch.start..end);
                }
            }
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);

        if suboptimal {
            self.surface.configure(&self.device, &self.config);
        }
        Presented::Done
    }
}
