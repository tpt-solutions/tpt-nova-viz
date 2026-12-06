// SPDX-License-Identifier: MIT OR Apache-2.0
//! GPU direct volume rendering. Mirrors the CPU reference renderer in `tpt-nova-viz-volume`.
//!
//! The caller supplies raw samples and a colour/opacity lookup table. The transfer function is
//! evaluated on the CPU into that table, so this module does not depend on the volume crate.
//! Sampling is trilinear, done with `textureLoad` on an unfilterable `R32Float` texture, which
//! keeps the raw values exact. The table is linear over the window-normalised range `0..=1`.

use crate::gpu::{GpuRenderer, RenderTarget};
use bytemuck::{Pod, Zeroable};
use tpt_nova_viz_core::{DVec3, RgbaImage, VizError, VizResult};
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("volume.wgsl");
const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A volume and the rendering settings, in the same units as the CPU renderer.
#[derive(Debug, Clone, Copy)]
pub struct RaycastParams<'a> {
    /// Voxel counts along x, y and z.
    pub dims: [usize; 3],
    /// Voxel size in world units. The volume spans `dims * spacing` from the origin.
    pub spacing: DVec3,
    /// `dims[0] * dims[1] * dims[2]` samples, x fastest.
    pub data: &'a [f32],
    pub window: f32,
    pub level: f32,
    /// Distance between samples along each ray, in world units.
    pub step: f64,
    pub density: f32,
    /// Keeps samples where `normal · p - offset >= 0`.
    pub clip: Option<(DVec3, f64)>,
    /// Colour and unit-step opacity at window-normalised values `i / (len - 1)`. Needs at least
    /// two entries.
    pub lut: &'a [[f32; 4]],
}

/// The camera for a volume render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayView {
    pub eye: DVec3,
    pub target: DVec3,
    pub up: DVec3,
    /// Vertical field of view in radians.
    pub fov_y: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    eye: [f32; 4],
    forward: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    bmax: [f32; 4],
    spacing: [f32; 4],
    dims: [u32; 4],
    shading: [f32; 4],
    clip: [f32; 4],
    screen: [f32; 4],
}

fn vec4(v: DVec3, w: f64) -> [f32; 4] {
    [v.x as f32, v.y as f32, v.z as f32, w as f32]
}

/// Pipeline and bind-group layout for volume rays, created once per device.
pub(crate) struct VolumePipeline {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl VolumePipeline {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("volume-shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("volume-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("volume-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("volume-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TARGET_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        VolumePipeline { layout, pipeline }
    }
}

/// A volume uploaded to the GPU as a 3D texture. Upload it once with
/// [`GpuRenderer::upload_volume`], then render it from any number of views with
/// [`GpuRenderer::render_uploaded_volume`]. Dropping it frees the texture.
pub struct GpuVolume {
    dims: [usize; 3],
    spacing: DVec3,
    _texture: wgpu::Texture,
    samples: wgpu::TextureView,
}

impl GpuVolume {
    /// Voxel counts along x, y and z.
    pub fn dims(&self) -> [usize; 3] {
        self.dims
    }

    /// Voxel size in world units.
    pub fn spacing(&self) -> DVec3 {
        self.spacing
    }
}

impl GpuRenderer {
    /// Uploads `data` (x fastest, then y, then z) as a 3D texture. Blocks on nothing; the copy is
    /// queued with the next submission.
    pub fn upload_volume(
        &mut self,
        dims: [usize; 3],
        spacing: DVec3,
        data: &[f32],
    ) -> VizResult<GpuVolume> {
        check_samples(dims, data.len())?;
        let [nx, ny, nz] = dims;
        let size = wgpu::Extent3d {
            width: nx as u32,
            height: ny as u32,
            depth_or_array_layers: nz as u32,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("volume-samples"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::R32Float,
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
            bytemuck::cast_slice(data),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * nx as u32),
                rows_per_image: Some(ny as u32),
            },
            size,
        );
        let samples = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(GpuVolume {
            dims,
            spacing,
            _texture: texture,
            samples,
        })
    }

    /// Uploads the volume in `params` and renders it. Equivalent to [`upload_volume`] followed
    /// by [`render_uploaded_volume`]; use those two directly to render one volume many times.
    ///
    /// [`upload_volume`]: GpuRenderer::upload_volume
    /// [`render_uploaded_volume`]: GpuRenderer::render_uploaded_volume
    pub fn render_volume(
        &mut self,
        params: &RaycastParams,
        view: &RayView,
        width: u32,
        height: u32,
    ) -> VizResult<RgbaImage> {
        validate_settings(params, width, height)?;
        let volume = self.upload_volume(params.dims, params.spacing, params.data)?;
        self.render_uploaded_volume(&volume, params, view, width, height)
    }

    /// Renders an already uploaded volume through `view`. `params.dims` and `params.spacing`
    /// must match the volume; `params.data` is not read, so it may be empty. The other fields
    /// set the window, step, density, clip plane and lookup table.
    pub fn render_uploaded_volume(
        &mut self,
        volume: &GpuVolume,
        params: &RaycastParams,
        view: &RayView,
        width: u32,
        height: u32,
    ) -> VizResult<RgbaImage> {
        validate_settings(params, width, height)?;
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("volume-color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.new_encoder();
        self.record_volume(
            &mut encoder,
            &color_view,
            (width, height),
            volume,
            params,
            view,
        )?;
        self.read_back(encoder, &color, width, height)
    }

    /// Renders an uploaded volume into `target` and submits the work, without reading it back.
    /// The result is the same image [`GpuRenderer::render_uploaded_volume`] returns. Sampling
    /// the target afterwards needs no copy.
    pub fn render_uploaded_volume_into(
        &mut self,
        target: &RenderTarget,
        volume: &GpuVolume,
        params: &RaycastParams,
        view: &RayView,
    ) -> VizResult<()> {
        let size = (target.width(), target.height());
        validate_settings(params, size.0, size.1)?;
        let mut encoder = self.new_encoder();
        self.record_volume(
            &mut encoder,
            target.color_view(),
            size,
            volume,
            params,
            view,
        )?;
        self.queue.submit(Some(encoder.finish()));
        Ok(())
    }

    /// Records the volume pass into `encoder`, drawing into `color_view`, which is `size` pixels.
    fn record_volume(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        size: (u32, u32),
        volume: &GpuVolume,
        params: &RaycastParams,
        view: &RayView,
    ) -> VizResult<()> {
        let (width, height) = size;
        if params.dims != volume.dims || params.spacing != volume.spacing {
            return Err(VizError::InvalidArgument(
                "params dims and spacing must match the uploaded volume".into(),
            ));
        }
        let forward = (view.target - view.eye)
            .try_normalize()
            .ok_or_else(|| VizError::InvalidArgument("camera eye equals target".into()))?;
        let right = forward
            .cross(view.up)
            .try_normalize()
            .ok_or_else(|| VizError::InvalidArgument("camera up parallel to view".into()))?;
        let up = right.cross(forward);

        let [nx, ny, nz] = params.dims;
        let samples = &volume.samples;
        let lut = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("volume-lut"),
                contents: bytemuck::cast_slice(params.lut),
                usage: wgpu::BufferUsages::STORAGE,
            });

        let (clip_normal, clip_offset, clip_on) = match params.clip {
            Some((n, o)) => (n, o, 1.0),
            None => (DVec3::ZERO, 0.0, 0.0),
        };
        let uniforms = Uniforms {
            eye: vec4(view.eye, 0.0),
            forward: vec4(forward, 0.0),
            right: vec4(right, 0.0),
            up: vec4(up, (view.fov_y * 0.5).tan()),
            bmax: vec4(
                DVec3::new(nx as f64, ny as f64, nz as f64) * params.spacing,
                0.0,
            ),
            spacing: vec4(params.spacing, 0.0),
            dims: [nx as u32, ny as u32, nz as u32, 0],
            shading: [
                params.step as f32,
                params.density,
                params.window,
                params.level,
            ],
            clip: vec4(clip_normal, clip_offset),
            screen: [
                width as f32,
                height as f32,
                width as f32 / height as f32,
                clip_on,
            ],
        };
        let uniform_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("volume-uniforms"),
                contents: bytemuck::cast_slice(&[uniforms]),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("volume-bg"),
            layout: &self.volume.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(samples),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: lut.as_entire_binding(),
                },
            ],
        });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("volume-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.volume.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        Ok(())
    }
}

/// Checks that `len` samples fill a non-empty grid of `dims`.
fn check_samples(dims: [usize; 3], len: usize) -> VizResult<()> {
    let [nx, ny, nz] = dims;
    if nx == 0 || ny == 0 || nz == 0 {
        return Err(VizError::InvalidArgument(
            "volume dimensions must be non-zero".into(),
        ));
    }
    if len != nx * ny * nz {
        return Err(VizError::InvalidArgument(format!(
            "expected {} samples, got {len}",
            nx * ny * nz
        )));
    }
    Ok(())
}

/// Checks the image size and render settings, not the samples.
fn validate_settings(params: &RaycastParams, width: u32, height: u32) -> VizResult<()> {
    if width == 0 || height == 0 {
        return Err(VizError::InvalidArgument(
            "render size must be non-zero".into(),
        ));
    }
    if params.step.is_nan() || params.step <= 0.0 {
        return Err(VizError::InvalidArgument("step must be positive".into()));
    }
    if params.lut.len() < 2 {
        return Err(VizError::InvalidArgument(
            "lookup table needs at least two entries".into(),
        ));
    }
    Ok(())
}
