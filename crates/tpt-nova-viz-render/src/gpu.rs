// SPDX-License-Identifier: MIT OR Apache-2.0
//! The headless renderer. See the crate docs for the conventions it follows.

use bytemuck::{Pod, Zeroable};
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
}

/// Everything one frame draws.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    /// Clear colour, as RGBA8.
    pub background: [u8; 4],
    pub points: Vec<ScenePoint>,
    pub lines: Vec<SceneLine>,
    pub triangles: Vec<SceneTriangle>,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    color: [f32; 4],
    corner: [f32; 2],
    size: f32,
}

impl Vertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2, 4 => Float32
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
}

fn gpu_err(context: &str, e: impl std::fmt::Debug) -> VizError {
    VizError::Unsupported(format!("GPU {context}: {e:?}"))
}

fn unit_color(c: [u8; 4]) -> [f32; 4] {
    c.map(|v| f32::from(v) / 255.0)
}

fn vertex_buffer(device: &wgpu::Device, label: &str, verts: &[Vertex]) -> Option<wgpu::Buffer> {
    (!verts.is_empty()).then(|| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(verts),
            usage: wgpu::BufferUsages::VERTEX,
        })
    })
}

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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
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
    pub(crate) volume: crate::raycast::VolumePipeline,
    target: Option<Target>,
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

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render-shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render-uniform-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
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

        let volume = crate::raycast::VolumePipeline::new(&device);
        Ok(GpuRenderer {
            device,
            queue,
            adapter_name,
            uniform_layout,
            points,
            lines,
            triangles,
            volume,
            target: None,
        })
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
        if width == 0 || height == 0 {
            return Err(VizError::InvalidArgument(
                "render size must be non-zero".into(),
            ));
        }
        if self
            .target
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height)
        {
            self.target = Some(Target::new(&self.device, width, height));
        }
        let target = self.target.as_ref().expect("target was just created");

        let eye = view.eye;
        let depth_fix = DMat4::from_cols(
            DVec4::X,
            DVec4::Y,
            DVec4::new(0.0, 0.0, 0.5, 0.0),
            DVec4::new(0.0, 0.0, 0.5, 1.0),
        );
        let view_proj = (depth_fix * view.view_proj * DMat4::from_translation(eye)).as_mat4();
        let uniforms = Uniforms {
            view_proj: view_proj.to_cols_array_2d(),
            viewport: [width as f32, height as f32, 0.0, 0.0],
        };
        let uniform_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render-uniforms"),
                contents: bytemuck::cast_slice(&[uniforms]),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render-uniform-bg"),
            layout: &self.uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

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
                })
            })
            .collect();
        // One-pixel points use the point-list pipeline. Larger points become two triangles
        // each, expanded to their square in the vertex shader.
        let point_verts: Vec<Vertex> = scene
            .points
            .iter()
            .filter(|p| p.size <= 1.0)
            .map(|p| Vertex {
                position: rel(p.position),
                normal: zero,
                color: unit_color(p.color),
                corner: [0.0; 2],
                size: 0.0,
            })
            .collect();
        const SQUARE: [[f32; 2]; 6] = [
            [-0.5, -0.5],
            [0.5, -0.5],
            [0.5, 0.5],
            [-0.5, -0.5],
            [0.5, 0.5],
            [-0.5, 0.5],
        ];
        let sprite_verts: Vec<Vertex> = scene
            .points
            .iter()
            .filter(|p| p.size > 1.0)
            .flat_map(|p| {
                let position = rel(p.position);
                let color = unit_color(p.color);
                SQUARE.map(|corner| Vertex {
                    position,
                    normal: zero,
                    color,
                    corner,
                    size: p.size,
                })
            })
            .collect();
        let sprite_buf = vertex_buffer(&self.device, "render-sprite-verts", &sprite_verts);
        let tri_buf = vertex_buffer(&self.device, "render-tri-verts", &tri_verts);
        let line_buf = vertex_buffer(&self.device, "render-line-verts", &line_verts);
        let point_buf = vertex_buffer(&self.device, "render-point-verts", &point_verts);

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("render-encoder"),
            });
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
            let draws = [
                (&self.triangles, tri_buf.as_ref(), tri_verts.len()),
                (&self.triangles, sprite_buf.as_ref(), sprite_verts.len()),
                (&self.lines, line_buf.as_ref(), line_verts.len()),
                (&self.points, point_buf.as_ref(), point_verts.len()),
            ];
            for (pipeline, buf, count) in draws {
                if let Some(buf) = buf {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &bind_group, &[]);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..count as u32, 0..1);
                }
            }
        }
        self.read_back(encoder, &target.color, width, height)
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
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(Vertex::layout())],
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
