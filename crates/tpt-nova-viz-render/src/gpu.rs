// SPDX-License-Identifier: MIT OR Apache-2.0
//! The headless renderer. See the crate docs for the conventions it follows.

use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use tpt_nova_viz_core::{DMat4, DVec3, DVec4, RgbaImage, ViewParams, VizError, VizResult};
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("shader.wgsl");
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Format of rendered frames. It is not sRGB, so the 8-bit values written by the shader are
/// the pixel values, the same as the CPU renderers produce.
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// wgpu requires each row copied to a buffer to be a multiple of this many bytes.
const COPY_ROW_ALIGN: u32 = 256;

/// A point in world space. `size` is the edge of its square in pixels; 1 draws a single pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScenePoint {
    pub position: DVec3,
    pub color: [u8; 4],
    pub size: f32,
}

/// A one-pixel line segment, in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneLine {
    pub a: DVec3,
    pub b: DVec3,
    pub color: [u8; 4],
}

/// A triangle in world space. It is shaded flat (one normal from its winding) and drawn
/// two-sided.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneTriangle {
    pub corners: [DVec3; 3],
    pub color: [u8; 4],
    /// Metallic and roughness in `0..=1`. Used when the scene's shading is [`Shading::Pbr`].
    pub metallic: f32,
    pub roughness: f32,
}

/// Everything one frame draws.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    /// Clear colour, as RGBA8.
    pub background: [u8; 4],
    pub points: Vec<ScenePoint>,
    pub lines: Vec<SceneLine>,
    pub triangles: Vec<SceneTriangle>,
    /// How triangles are shaded. Points and lines are never lit.
    pub shading: Shading,
    /// Text glyphs, drawn after the geometry. Not drawn unless `glyph_atlas` is set.
    pub glyphs: Vec<ScreenGlyph>,
    /// The atlas the glyphs read. It is uploaded each frame it is used.
    pub glyph_atlas: Option<GlyphAtlas>,
    /// Screen-space triangles, such as vector text. Drawn after the geometry and before the glyphs.
    pub screen_triangles: Vec<ScreenTriangle>,
}

/// Coverage for text glyphs: one byte per texel, row by row. A glyph reads the texels of its
/// bitmap, so it is drawn at one texel per pixel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlyphAtlas {
    pub width: u32,
    pub height: u32,
    /// One byte per texel, row by row. With `distance_field` set, the byte is a signed distance
    /// remapped so that 128 lies on the glyph's edge, and the glyph is drawn with a smooth edge.
    pub coverage: Vec<u8>,
    /// Whether `coverage` holds a distance field rather than coverage.
    pub distance_field: bool,
}

/// One glyph, drawn screen-aligned over a world point. It is depth-tested like the scene's
/// geometry, so it is hidden by solid triangles in front of its anchor, and it does not write
/// depth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenGlyph {
    pub anchor: DVec3,
    /// Offset from the projected anchor in pixels, with y down.
    pub offset: [f32; 2],
    /// Size in pixels. The glyph's bitmap in the atlas has the same size.
    pub size: [f32; 2],
    /// Top-left texel of the glyph's bitmap in the atlas.
    pub atlas_origin: [f32; 2],
    pub color: [u8; 4],
}

/// One triangle drawn screen-aligned over a world point, such as a piece of vector text. Its corners
/// are pixel offsets from the projected anchor (y down), so the triangle keeps its size on screen.
/// Like a glyph, it is depth-tested and does not write depth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenTriangle {
    pub anchor: DVec3,
    pub corners: [[f32; 2]; 3],
    pub color: [u8; 4],
}

/// Triangle shading.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Shading {
    /// Two-sided Lambert with a fixed light and ambient term.
    #[default]
    Lambert,
    /// Cook-Torrance GGX, the same model as the CPU `PbrModel` in `tpt-nova-viz-cad`, with a
    /// fixed directional light and no ambient term. Each triangle's `metallic` and `roughness`
    /// apply to its own surface. The triangle colour is the base colour.
    Pbr,
}

impl Shading {
    /// Packs the mode for the shader: `[unused, unused, pbr flag, unused]`.
    fn uniform(self) -> [f32; 4] {
        match self {
            Shading::Lambert => [0.0; 4],
            Shading::Pbr => [0.0, 0.0, 1.0, 0.0],
        }
    }
}

/// One sprite, drawn as an instance: the vertex shader expands it to a square of `size` pixels.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct SpriteInstance {
    position: [f32; 3],
    size: f32,
    color: [f32; 4],
}

impl SpriteInstance {
    const ATTRIBUTES: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32x4];

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SpriteInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

/// One vertex of a text glyph: the anchor relative to the eye, a pixel offset from the projected
/// anchor (y down), the glyph's texel in the atlas, and the colour.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GlyphVertex {
    position: [f32; 3],
    offset: [f32; 2],
    texel: [f32; 2],
    color: [f32; 4],
}

impl GlyphVertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x2, 3 => Float32x4];

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GlyphVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    color: [f32; 4],
    corner: [f32; 2],
    size: f32,
    /// Metallic and roughness for PBR shading. Zero for points and lines.
    material: [f32; 2],
}

impl Vertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2, 4 => Float32, 5 => Float32x2
    ];

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    viewport: [f32; 4],
    /// Triangle shading; see [`Shading::uniform`].
    surface: [f32; 4],
}

fn gpu_err(context: &str, e: impl std::fmt::Debug) -> VizError {
    VizError::Unsupported(format!("GPU {context}: {e:?}"))
}

fn unit_color(c: [u8; 4]) -> [f32; 4] {
    c.map(|v| f32::from(v) / 255.0)
}

/// Items per upload piece: as many as fit in `max_bytes`, rounded down to a multiple of
/// `granule` (and at least one granule).
fn piece_len(max_bytes: u64, item_bytes: u64, granule: usize) -> usize {
    let granule = granule.max(1);
    (((max_bytes / item_bytes) as usize) / granule * granule).max(granule)
}

/// Uploads `items` as one or more buffers, each within `max_bytes`. Every piece holds a multiple
/// of `granule` items, so primitives are never split. Returns each buffer with its item count.
fn upload_pieces<T: Pod>(
    device: &wgpu::Device,
    label: &str,
    items: &[T],
    max_bytes: u64,
    granule: usize,
) -> Vec<(wgpu::Buffer, u32)> {
    let per_piece = piece_len(max_bytes, std::mem::size_of::<T>() as u64, granule);
    items
        .chunks(per_piece)
        .map(|piece| {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(piece),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (buf, piece.len() as u32)
        })
        .collect()
}

/// Vertex data granule: triangles (3), lines (2) and sprite quads (6) all divide six.
const VERTEX_GRANULE: usize = 6;

/// Vertices per sprite: two triangles forming its square, generated in the shader.
const SPRITE_VERTICES: u32 = 6;

/// Glyph vertex buffers, the atlas bind group, and whether the glyphs use distance fields.
type GlyphDraw = (Vec<(wgpu::Buffer, u32)>, wgpu::BindGroup, bool);

/// Corners of a glyph's two triangles, in units of its width and height (y down).
const GLYPH_CORNERS: [[f32; 2]; 6] = [
    [0.0, 0.0],
    [1.0, 0.0],
    [1.0, 1.0],
    [0.0, 0.0],
    [1.0, 1.0],
    [0.0, 1.0],
];

/// Colour and depth targets for one frame size.
struct Target {
    width: u32,
    height: u32,
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
}

impl Target {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render-color"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render-depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Target {
            width,
            height,
            color_view: color.create_view(&wgpu::TextureViewDescriptor::default()),
            depth_view: depth.create_view(&wgpu::TextureViewDescriptor::default()),
            color,
        }
    }
}

/// A headless wgpu device with pipelines for points, lines and triangles.
pub struct GpuRenderer {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    adapter_name: String,
    uniform_layout: wgpu::BindGroupLayout,
    points: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    triangles: wgpu::RenderPipeline,
    sprites: wgpu::RenderPipeline,
    glyph_layout: wgpu::BindGroupLayout,
    glyph_pipeline: wgpu::RenderPipeline,
    glyph_sdf_pipeline: wgpu::RenderPipeline,
    flat_pipeline: wgpu::RenderPipeline,
    pub(crate) volume: crate::raycast::VolumePipeline,
    target: Option<Target>,
    cache: PointCache,
}

impl GpuRenderer {
    /// Picks a GPU and creates the pipelines. Blocks on setup. Fails with
    /// [`VizError::Unsupported`] when no adapter is available.
    pub fn new() -> VizResult<Self> {
        pollster::block_on(Self::new_async())
    }

    async fn new_async() -> VizResult<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                ..Default::default()
            })
            .await
            .map_err(|e| gpu_err("adapter request failed", e))?;
        let adapter_name = adapter.get_info().name;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("tpt-nova-viz-render"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::default(),
                ..Default::default()
            })
            .await
            .map_err(|e| gpu_err("device request failed", e))?;

        Ok(Self::from_device(device, queue, adapter_name))
    }

    /// Builds the pipelines on a device the caller created. Use this to share the device with
    /// other passes, such as a UI that samples the rendered frame.
    pub fn from_device(device: wgpu::Device, queue: wgpu::Queue, adapter_name: String) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render-shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render-uniform-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render-pipeline-layout"),
            bind_group_layouts: &[Some(&uniform_layout)],
            immediate_size: 0,
        });
        let points = pipeline(
            &device,
            &shader,
            &layout,
            "render-points",
            wgpu::PrimitiveTopology::PointList,
            None,
        );
        let lines = pipeline(
            &device,
            &shader,
            &layout,
            "render-lines",
            wgpu::PrimitiveTopology::LineList,
            None,
        );
        // Triangles are two-sided, so no culling.
        let triangles = pipeline(
            &device,
            &shader,
            &layout,
            "render-triangles",
            wgpu::PrimitiveTopology::TriangleList,
            None,
        );
        // Sprites are instanced: one instance per point, expanded to a square in `vs_sprite`.
        let sprites = pipeline_with(
            &device,
            &shader,
            &layout,
            "render-sprites",
            "vs_sprite",
            SpriteInstance::layout(),
            wgpu::PrimitiveTopology::TriangleList,
            None,
        );

        // Glyphs read coverage from the atlas, bound at group 1, and blend over what is drawn.
        // They are depth-tested but do not write depth, so a glyph never hides a later glyph.
        let glyph_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render-glyph-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let glyph_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("render-glyph-layout"),
                bind_group_layouts: &[Some(&uniform_layout), Some(&glyph_layout)],
                immediate_size: 0,
            });
        // One pipeline per fragment entry point: coverage glyphs and distance-field glyphs.
        let make_glyph_pipeline =
            |label: &str, layout: &wgpu::PipelineLayout, fragment_entry: &str| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_glyph"),
                        buffers: &[Some(GlyphVertex::layout())],
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fragment_entry),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: TARGET_FORMAT,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };
        let glyph_pipeline =
            make_glyph_pipeline("render-glyphs", &glyph_pipeline_layout, "fs_glyph");
        let glyph_sdf_pipeline =
            make_glyph_pipeline("render-glyphs-sdf", &glyph_pipeline_layout, "fs_glyph_sdf");
        // Screen triangles read no texture, so they need only the uniforms.
        let flat_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render-flat-layout"),
            bind_group_layouts: &[Some(&uniform_layout)],
            immediate_size: 0,
        });
        let flat_pipeline = make_glyph_pipeline("render-screen-triangles", &flat_layout, "fs_flat");

        let volume = crate::raycast::VolumePipeline::new(&device);
        GpuRenderer {
            device,
            queue,
            adapter_name,
            uniform_layout,
            points,
            lines,
            triangles,
            sprites,
            glyph_layout,
            glyph_pipeline,
            glyph_sdf_pipeline,
            flat_pipeline,
            volume,
            target: None,
            cache: PointCache::new(DEFAULT_POINT_BUDGET_BYTES),
        }
    }

    /// Copies `texture` (an `Rgba8Unorm` render target, `width` x `height`) to the CPU. The
    /// copy is appended to `encoder`, which is then submitted.
    pub(crate) fn read_back(
        &self,
        mut encoder: wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> VizResult<RgbaImage> {
        let row_bytes = width * 4;
        let padded_row = row_bytes.div_ceil(COPY_ROW_ALIGN) * COPY_ROW_ALIGN;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render-readback"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| gpu_err("poll failed", e))?;
        rx.recv()
            .map_err(|e| gpu_err("readback channel closed", e))?
            .map_err(|e| gpu_err("readback mapping failed", e))?;

        let mapped = slice
            .get_mapped_range()
            .map_err(|e| gpu_err("readback view failed", e))?;
        let mut pixels = Vec::with_capacity((row_bytes * height) as usize);
        for row in 0..height {
            let start = (row * padded_row) as usize;
            pixels.extend_from_slice(&mapped[start..start + row_bytes as usize]);
        }
        drop(mapped);
        readback.unmap();

        Ok(RgbaImage {
            width,
            height,
            pixels,
        })
    }

    /// The name the driver reports for the GPU in use.
    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    /// Sets how many bytes of point buffers may stay cached between frames. Chunks used in the
    /// current frame are never evicted, so a frame can exceed the budget.
    pub fn set_point_budget(&mut self, bytes: u64) {
        self.cache.budget = bytes;
        self.cache.evict(None);
    }

    /// Cache usage: chunks held, bytes of vertex data, and the budget.
    pub fn cache_stats(&self) -> CacheStats {
        CacheStats {
            chunks: self.cache.entries.len(),
            bytes: self.cache.bytes,
            budget_bytes: self.cache.budget,
        }
    }

    /// Draws `scene` as seen through `view` into a `width` x `height` RGBA image.
    ///
    /// Positions are subtracted from the eye in `f64` before the cast to `f32`, so the scene
    /// can sit far from the world origin. The projection in `view` uses GL depth (-1..1);
    /// this remaps it to the 0..1 depth wgpu expects.
    pub fn render(
        &mut self,
        scene: &Scene,
        view: &ViewParams,
        width: u32,
        height: u32,
    ) -> VizResult<RgbaImage> {
        self.render_with_chunks(scene, &[], view, width, height)
    }

    /// Like [`GpuRenderer::render`], and also draws point chunks whose vertex buffers stay on
    /// the GPU between frames.
    ///
    /// A chunk is identified by its key. When a key is already cached its buffers are reused
    /// and its points are not read, so **a key must change whenever its points change**. A
    /// chunk not seen before is uploaded from the given points. Afterwards, the least recently
    /// used chunks not drawn this frame are evicted until the cache fits its budget.
    pub fn render_with_chunks(
        &mut self,
        scene: &Scene,
        chunks: &[(ChunkKey, &[ScenePoint])],
        view: &ViewParams,
        width: u32,
        height: u32,
    ) -> VizResult<RgbaImage> {
        let target = self.take_target(width, height)?;
        let mut encoder = self.new_encoder();
        self.record_frame(&mut encoder, &target, scene, chunks, view);
        let image = self.read_back(encoder, &target.color, width, height);
        self.target = Some(target);
        image
    }

    /// Draws `scene` and `chunks` into `target` and submits the work, without copying the frame
    /// to the CPU. Keys follow [`GpuRenderer::render_with_chunks`]. The frame is drawn at the
    /// target's size, and a later pass on the same device can sample [`RenderTarget::color_view`].
    pub fn render_into(
        &mut self,
        target: &RenderTarget,
        scene: &Scene,
        chunks: &[(ChunkKey, &[ScenePoint])],
        view: &ViewParams,
    ) {
        let mut encoder = self.new_encoder();
        self.record_frame(&mut encoder, &target.0, scene, chunks, view);
        self.queue.submit(Some(encoder.finish()));
    }

    /// Copies a target's colour texture to the CPU. Use it to check a frame drawn by
    /// [`GpuRenderer::render_into`].
    pub fn read_target(&self, target: &RenderTarget) -> VizResult<RgbaImage> {
        let encoder = self.new_encoder();
        self.read_back(encoder, &target.0.color, target.0.width, target.0.height)
    }

    /// Makes a colour and depth target of the given size for [`GpuRenderer::render_into`].
    pub fn create_render_target(&self, width: u32, height: u32) -> VizResult<RenderTarget> {
        check_size(width, height)?;
        Ok(RenderTarget(Target::new(&self.device, width, height)))
    }

    /// The device the renderer draws on. Other passes can share it.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// The queue the renderer submits to.
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub(crate) fn new_encoder(&self) -> wgpu::CommandEncoder {
        self.device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("render-encoder"),
            })
    }

    /// Takes the cached offscreen target when it has the requested size, and makes a new one
    /// otherwise. The caller stores it back in `self.target`.
    fn take_target(&mut self, width: u32, height: u32) -> VizResult<Target> {
        check_size(width, height)?;
        Ok(match self.target.take() {
            Some(t) if t.width == width && t.height == height => t,
            _ => Target::new(&self.device, width, height),
        })
    }

    /// Records the upload of new chunks and the scene pass into `encoder`, drawing into
    /// `target`. Chunks not drawn this frame are evicted from the cache afterwards.
    /// Uploads the scene's atlas and glyph vertices for this frame. Returns `None` when there is
    /// nothing to draw. Glyphs whose anchor is at or behind the eye are left out.
    fn upload_glyphs(&self, scene: &Scene, view: &ViewParams) -> Option<GlyphDraw> {
        let atlas = scene.glyph_atlas.as_ref()?;
        if scene.glyphs.is_empty() || atlas.width == 0 || atlas.height == 0 {
            return None;
        }
        let mut verts = Vec::with_capacity(scene.glyphs.len() * GLYPH_CORNERS.len());
        for g in &scene.glyphs {
            if (view.view_proj * g.anchor.extend(1.0)).w <= 1e-12 {
                continue;
            }
            let position = (g.anchor - view.eye).as_vec3().to_array();
            let color = unit_color(g.color);
            let [w, h] = g.size;
            let [x0, y0] = g.atlas_origin;
            for c in GLYPH_CORNERS {
                verts.push(GlyphVertex {
                    position,
                    offset: [g.offset[0] + c[0] * w, g.offset[1] + c[1] * h],
                    texel: [x0 + c[0] * w, y0 + c[1] * h],
                    color,
                });
            }
        }
        if verts.is_empty() {
            return None;
        }

        let extent = wgpu::Extent3d {
            width: atlas.width,
            height: atlas.height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render-glyph-atlas"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &atlas.coverage,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(atlas.width),
                rows_per_image: Some(atlas.height),
            },
            extent,
        );
        let texture_view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render-glyph-bg"),
            layout: &self.glyph_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&texture_view),
            }],
        });
        let bufs = upload_pieces(
            &self.device,
            "render-glyph-verts",
            &verts,
            self.device.limits().max_buffer_size,
            VERTEX_GRANULE,
        );
        Some((bufs, bind, atlas.distance_field))
    }

    /// Uploads the scene's screen-space triangles for this frame, as glyph vertices with no
    /// texel. Triangles whose anchor is at or behind the eye are left out.
    fn upload_screen_triangles(
        &self,
        scene: &Scene,
        view: &ViewParams,
    ) -> Option<Vec<(wgpu::Buffer, u32)>> {
        if scene.screen_triangles.is_empty() {
            return None;
        }
        let mut verts = Vec::with_capacity(scene.screen_triangles.len() * 3);
        for t in &scene.screen_triangles {
            if (view.view_proj * t.anchor.extend(1.0)).w <= 1e-12 {
                continue;
            }
            let position = (t.anchor - view.eye).as_vec3().to_array();
            let color = unit_color(t.color);
            for corner in t.corners {
                verts.push(GlyphVertex {
                    position,
                    offset: corner,
                    texel: [0.0; 2],
                    color,
                });
            }
        }
        if verts.is_empty() {
            return None;
        }
        Some(upload_pieces(
            &self.device,
            "render-screen-triangles-verts",
            &verts,
            self.device.limits().max_buffer_size,
            VERTEX_GRANULE,
        ))
    }

    fn record_frame(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &Target,
        scene: &Scene,
        chunks: &[(ChunkKey, &[ScenePoint])],
        view: &ViewParams,
    ) {
        // Upload new chunks and mark every chunk used this frame.
        self.cache.tick += 1;
        let tick = self.cache.tick;
        for (key, points) in chunks {
            match self.cache.entries.get_mut(key) {
                Some(entry) => entry.last_used = tick,
                None => {
                    let entry = build_chunk(&self.device, points, tick);
                    self.cache.bytes += entry.bytes;
                    self.cache.entries.insert(*key, entry);
                }
            }
        }

        let depth_fix = DMat4::from_cols(
            DVec4::X,
            DVec4::Y,
            DVec4::new(0.0, 0.0, 0.5, 0.0),
            DVec4::new(0.0, 0.0, 0.5, 1.0),
        );
        let viewport = [target.width as f32, target.height as f32, 0.0, 0.0];
        let eye = view.eye;
        // Maps positions given relative to `offset` to clip space. Vertices are stored relative
        // to a world point (the eye for the scene, the chunk origin for chunks), so `offset` is
        // that point.
        let surface = scene.shading.uniform();
        let uniform_for = |offset: DVec3| {
            let m = (depth_fix * view.view_proj * DMat4::from_translation(offset)).as_mat4();
            Uniforms {
                view_proj: m.to_cols_array_2d(),
                viewport,
                surface,
            }
        };
        let uniform_bind = |uniforms: Uniforms, label: &str| {
            let buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytemuck::cast_slice(&[uniforms]),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render-uniform-bg"),
                layout: &self.uniform_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            })
        };

        // Scene geometry is rebased to the eye on the CPU each frame.
        let scene_bind = uniform_bind(uniform_for(eye), "render-uniforms");
        let rel = |p: DVec3| (p - eye).as_vec3().to_array();
        let zero = [0.0f32; 3];
        let tri_verts: Vec<Vertex> = scene
            .triangles
            .iter()
            .flat_map(|t| {
                let normal = (t.corners[1] - t.corners[0])
                    .cross(t.corners[2] - t.corners[0])
                    .normalize_or_zero()
                    .as_vec3()
                    .to_array();
                let color = unit_color(t.color);
                t.corners.map(|c| Vertex {
                    position: rel(c),
                    normal,
                    color,
                    corner: [0.0; 2],
                    size: 0.0,
                    material: [t.metallic, t.roughness],
                })
            })
            .collect();
        let line_verts: Vec<Vertex> = scene
            .lines
            .iter()
            .flat_map(|l| {
                let color = unit_color(l.color);
                [l.a, l.b].map(|p| Vertex {
                    position: rel(p),
                    normal: zero,
                    color,
                    corner: [0.0; 2],
                    size: 0.0,
                    material: [0.0; 2],
                })
            })
            .collect();
        // One-pixel points use the point-list pipeline. Larger points become two triangles
        // each, expanded to their square in the vertex shader.
        let (point_verts, sprite_insts) = point_vertices(&scene.points, eye);
        let max_bytes = self.device.limits().max_buffer_size;
        let sprite_bufs = upload_pieces(
            &self.device,
            "render-sprite-instances",
            &sprite_insts,
            max_bytes,
            1,
        );
        let tri_bufs = upload_pieces(
            &self.device,
            "render-tri-verts",
            &tri_verts,
            max_bytes,
            VERTEX_GRANULE,
        );
        let line_bufs = upload_pieces(
            &self.device,
            "render-line-verts",
            &line_verts,
            max_bytes,
            VERTEX_GRANULE,
        );
        let point_bufs = upload_pieces(
            &self.device,
            "render-point-verts",
            &point_verts,
            max_bytes,
            VERTEX_GRANULE,
        );

        // Cached chunks: one uniform per chunk, offset from the eye to the chunk origin.
        let mut chunk_binds: Vec<(wgpu::BindGroup, &CachedChunk)> = Vec::new();
        for (key, _) in chunks {
            if let Some(chunk) = self.cache.entries.get(key) {
                let bind = uniform_bind(uniform_for(chunk.origin), "render-chunk-uniforms");
                chunk_binds.push((bind, chunk));
            }
        }

        let glyph_draw = self.upload_glyphs(scene, view);
        let flat_draw = self.upload_screen_triangles(scene, view);
        {
            let bg = scene.background.map(|v| f64::from(v) / 255.0);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("render-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: bg[0],
                            g: bg[1],
                            b: bg[2],
                            a: bg[3],
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            let scene_draws = [
                (&self.triangles, &tri_bufs),
                (&self.lines, &line_bufs),
                (&self.points, &point_bufs),
            ];
            for (pipeline, pieces) in scene_draws {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &scene_bind, &[]);
                for (buf, count) in pieces {
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..*count, 0..1);
                }
            }
            pass.set_pipeline(&self.sprites);
            pass.set_bind_group(0, &scene_bind, &[]);
            for (buf, count) in &sprite_bufs {
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..SPRITE_VERTICES, 0..*count);
            }
            for (bind, chunk) in &chunk_binds {
                pass.set_bind_group(0, bind, &[]);
                pass.set_pipeline(&self.points);
                for (buf, count) in &chunk.points {
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..*count, 0..1);
                }
                pass.set_pipeline(&self.sprites);
                for (buf, count) in &chunk.sprites {
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..SPRITE_VERTICES, 0..*count);
                }
            }
            if let Some(pieces) = &flat_draw {
                pass.set_pipeline(&self.flat_pipeline);
                pass.set_bind_group(0, &scene_bind, &[]);
                for (buf, count) in pieces {
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..*count, 0..1);
                }
            }
            if let Some((bufs, bind, distance_field)) = &glyph_draw {
                pass.set_pipeline(if *distance_field {
                    &self.glyph_sdf_pipeline
                } else {
                    &self.glyph_pipeline
                });
                pass.set_bind_group(0, &scene_bind, &[]);
                pass.set_bind_group(1, bind, &[]);
                for (buf, count) in bufs {
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..*count, 0..1);
                }
            }
        }
        self.cache.evict(Some(tick));
    }
}

/// An offscreen colour and depth target for [`GpuRenderer::render_into`]. The colour texture is
/// `Rgba8Unorm` and can be sampled by passes on the same device.
pub struct RenderTarget(Target);

impl RenderTarget {
    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.0.width
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.0.height
    }

    /// The colour view. Bind it to show the frame in another pass.
    pub fn color_view(&self) -> &wgpu::TextureView {
        &self.0.color_view
    }
}

fn check_size(width: u32, height: u32) -> VizResult<()> {
    if width == 0 || height == 0 {
        return Err(VizError::InvalidArgument(
            "render size must be non-zero".into(),
        ));
    }
    Ok(())
}

/// Identifies a point chunk in the GPU cache. See [`GpuRenderer::render_with_chunks`].
pub type ChunkKey = u64;

/// Default GPU point-buffer budget: 256 MiB.
const DEFAULT_POINT_BUDGET_BYTES: u64 = 256 << 20;

/// Usage of the GPU point cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheStats {
    /// Chunks currently cached.
    pub chunks: usize,
    /// Bytes of vertex data held.
    pub bytes: u64,
    /// The budget in bytes.
    pub budget_bytes: u64,
}

/// One chunk's vertex buffers. Vertices are relative to `origin`, so the buffers stay valid
/// when the eye moves.
struct CachedChunk {
    origin: DVec3,
    points: Vec<(wgpu::Buffer, u32)>,
    /// Sprite instances: one per sprite, each drawn as a six-vertex quad.
    sprites: Vec<(wgpu::Buffer, u32)>,
    bytes: u64,
    last_used: u64,
}

struct PointCache {
    budget: u64,
    tick: u64,
    bytes: u64,
    entries: HashMap<ChunkKey, CachedChunk>,
}

impl PointCache {
    fn new(budget: u64) -> Self {
        Self {
            budget,
            tick: 0,
            bytes: 0,
            entries: HashMap::new(),
        }
    }

    /// Drops least recently used chunks, never one used at `current`, until the cache fits its
    /// budget or nothing else can be dropped.
    fn evict(&mut self, current: Option<u64>) {
        let meta: Vec<(ChunkKey, u64, u64)> = self
            .entries
            .iter()
            .map(|(&k, c)| (k, c.bytes, c.last_used))
            .collect();
        for key in choose_evictions(&meta, self.bytes, self.budget, current) {
            if let Some(c) = self.entries.remove(&key) {
                self.bytes -= c.bytes;
            }
        }
    }
}

/// Which chunks to drop, least recently used first, to bring `total` within `budget`.
/// Each entry is `(key, bytes, last_used)`. Chunks with `last_used == current` are kept.
fn choose_evictions(
    entries: &[(ChunkKey, u64, u64)],
    total: u64,
    budget: u64,
    current: Option<u64>,
) -> Vec<ChunkKey> {
    let mut order: Vec<&(ChunkKey, u64, u64)> = entries
        .iter()
        .filter(|(_, _, used)| Some(*used) != current)
        .collect();
    order.sort_by_key(|(_, _, used)| *used);
    let mut total = total;
    let mut out = Vec::new();
    for &&(key, bytes, _) in &order {
        if total <= budget {
            break;
        }
        total -= bytes;
        out.push(key);
    }
    out
}

/// Vertices for one-pixel points, and instances for larger sprites, positioned relative to
/// `origin`.
fn point_vertices(points: &[ScenePoint], origin: DVec3) -> (Vec<Vertex>, Vec<SpriteInstance>) {
    let zero = [0.0f32; 3];
    let rel = |p: DVec3| (p - origin).as_vec3().to_array();
    let small = points
        .iter()
        .filter(|p| p.size <= 1.0)
        .map(|p| Vertex {
            position: rel(p.position),
            normal: zero,
            color: unit_color(p.color),
            corner: [0.0; 2],
            size: 0.0,
            material: [0.0; 2],
        })
        .collect();
    let sprites = points
        .iter()
        .filter(|p| p.size > 1.0)
        .map(|p| SpriteInstance {
            position: rel(p.position),
            size: p.size,
            color: unit_color(p.color),
        })
        .collect();
    (small, sprites)
}

/// Builds the vertex buffers for one chunk. Its origin is the centre of its bounds.
fn build_chunk(device: &wgpu::Device, points: &[ScenePoint], tick: u64) -> CachedChunk {
    let origin = if points.is_empty() {
        DVec3::ZERO
    } else {
        let (lo, hi) = points.iter().fold(
            (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(p.position), hi.max(p.position)),
        );
        (lo + hi) * 0.5
    };
    let (small, sprites) = point_vertices(points, origin);
    let bytes = (small.len() * std::mem::size_of::<Vertex>()
        + sprites.len() * std::mem::size_of::<SpriteInstance>()) as u64;
    let max_bytes = device.limits().max_buffer_size;
    CachedChunk {
        origin,
        points: upload_pieces(
            device,
            "render-chunk-points",
            &small,
            max_bytes,
            VERTEX_GRANULE,
        ),
        sprites: upload_pieces(device, "render-chunk-sprites", &sprites, max_bytes, 1),
        bytes,
        last_used: tick,
    }
}

fn pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    label: &str,
    topology: wgpu::PrimitiveTopology,
    cull_mode: Option<wgpu::Face>,
) -> wgpu::RenderPipeline {
    pipeline_with(
        device,
        shader,
        layout,
        label,
        "vs_main",
        Vertex::layout(),
        topology,
        cull_mode,
    )
}

/// A pipeline with the given vertex entry point and vertex buffer layout.
#[allow(clippy::too_many_arguments)]
fn pipeline_with(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    label: &str,
    vertex_entry: &str,
    vertex_buffer: wgpu::VertexBufferLayout<'_>,
    topology: wgpu::PrimitiveTopology,
    cull_mode: Option<wgpu::Face>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex_entry),
            buffers: &[Some(vertex_buffer)],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: TARGET_FORMAT,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology,
            cull_mode,
            front_face: wgpu::FrontFace::Ccw,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn evicts_least_recently_used_first_until_within_budget() {
        // (key, bytes, last_used); total 300 with a budget of 150.
        let entries = [(1, 100, 1), (2, 100, 3), (3, 100, 2)];
        assert_eq!(choose_evictions(&entries, 300, 150, Some(4)), vec![1, 3]);
    }

    #[test]
    fn chunks_used_this_frame_are_never_evicted() {
        let entries = [(1, 100, 5), (2, 100, 4)];
        // Key 1 is in use this frame (tick 5). Only key 2 may go, which is enough.
        assert_eq!(choose_evictions(&entries, 200, 100, Some(5)), vec![2]);
        // Both over budget, but only key 2 is evictable, so key 1 stays.
        assert_eq!(choose_evictions(&entries, 200, 50, Some(5)), vec![2]);
    }

    #[test]
    fn nothing_is_evicted_within_budget() {
        let entries = [(1, 100, 1)];
        assert!(choose_evictions(&entries, 100, 100, None).is_empty());
    }
}

#[cfg(test)]
mod piece_tests {
    use super::*;

    #[test]
    fn pieces_fit_the_limit_and_hold_whole_primitives() {
        // The default device limit is 256 MiB; a vertex is 60 bytes.
        let max = 256u64 << 20;
        let per = piece_len(max, 60, VERTEX_GRANULE);
        assert_eq!(per % 6, 0);
        assert!(per as u64 * 60 <= max);
        assert!(
            (per as u64 + 6) * 60 > max,
            "the piece is as large as allowed"
        );
        // A tiny limit still gives one whole primitive.
        assert_eq!(piece_len(1, 60, VERTEX_GRANULE), 6);
        // Instances need no granule: a piece may hold any count that fits.
        assert_eq!(piece_len(1 << 20, 32, 1), (1 << 20) / 32);
    }
}
