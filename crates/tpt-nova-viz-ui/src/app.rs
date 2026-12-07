// SPDX-License-Identifier: MIT OR Apache-2.0
//! The window and frame loop: winit events, the wgpu surface, and one egui frame per redraw.
use crate::export::{start_export, ExportContent};
use crate::load::PendingLoad;
use crate::scene::{
    camera, demo_scene, phantom, volume_camera, volume_options, ViewMode, ViewerState,
};
use crate::ui::viewer_ui;
use std::error::Error;
use std::sync::Arc;
use tpt_nova_viz_export::ExportHandle;
use tpt_nova_viz_render::{GpuRenderer, RenderTarget};
use tpt_nova_viz_volume::{GpuVolume, Volume};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

/// Roboto (SIL OFL 1.1, licence in the annotate crate's assets). egui's own bundled fonts need the
/// `default_fonts` feature, which is not used, so the viewer loads this one for all its text.
const UI_FONT: &[u8] = include_bytes!("../../tpt-nova-viz-annotate/assets/Roboto-Variable.ttf");

/// Font set for egui: Roboto for both proportional and monospace text.
fn ui_fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "roboto".to_owned(),
        Arc::new(egui::FontData::from_static(UI_FONT)),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "roboto".to_owned());
    }
    fonts
}

/// Smallest viewport target edge, in pixels. The viewport is created at this size and resized
/// to its panel on the first frame.
const INITIAL_VIEWPORT_PX: u32 = 256;

/// Opens the viewer window and runs until it is closed, or until `frame_limit` frames have been
/// drawn when one is given.
pub fn run(frame_limit: Option<u32>) -> Result<(), Box<dyn Error>> {
    let event_loop = EventLoop::new()?;
    let mut app = App {
        frames_left: frame_limit,
        gfx: None,
        state: ViewerState::default(),
        error: None,
    };
    event_loop.run_app(&mut app)?;
    match app.error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// Everything that exists once the window does: the GPU, the viewport target, and egui.
struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: GpuRenderer,
    target: RenderTarget,
    /// The volume on the GPU: the phantom at start, or the last loaded series.
    volume: GpuVolume,
    /// The same volume on the CPU, normalised. An export uploads it again on its own device,
    /// so it stays in memory for as long as the volume is shown.
    volume_cpu: Arc<Volume>,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
    texture_id: egui::TextureId,
    /// A DICOM series being read on a worker thread, if one is running.
    loading: Option<PendingLoad>,
    /// An image being written on a worker thread, if one is running.
    export: Option<ExportHandle>,
}

impl Gfx {
    fn new(event_loop: &ActiveEventLoop) -> Result<Self, Box<dyn Error>> {
        let attributes = Window::default_attributes()
            .with_title("tpt-nova-viz")
            .with_inner_size(LogicalSize::new(1024.0, 640.0));
        let window = Arc::new(event_loop.create_window(attributes)?);

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(event_loop.owned_display_handle()),
        ));
        let surface = instance.create_surface(window.clone())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        }))?;
        let adapter_name = adapter.get_info().name;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("tpt-nova-viz-ui"),
                ..Default::default()
            }))?;

        let size = window.inner_size();
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .ok_or("the surface reports no texture formats")?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);

        let mut renderer = GpuRenderer::from_device(device.clone(), queue.clone(), adapter_name);
        let target = renderer.create_render_target(INITIAL_VIEWPORT_PX, INITIAL_VIEWPORT_PX)?;
        let mut egui_renderer =
            egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        let texture_id = egui_renderer.register_native_texture(
            &device,
            target.color_view(),
            wgpu::FilterMode::Linear,
        );

        let egui_ctx = egui::Context::default();
        egui_ctx.set_fonts(ui_fonts());
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            event_loop.system_theme(),
            None,
        );

        let phantom_volume = phantom()?;
        let volume = tpt_nova_viz_volume::upload_volume(&mut renderer, &phantom_volume)?;

        Ok(Self {
            window,
            surface,
            config,
            device,
            queue,
            renderer,
            target,
            volume,
            volume_cpu: Arc::new(phantom_volume),
            egui_ctx,
            egui_state,
            egui_renderer,
            texture_id,
            loading: None,
            export: None,
        })
    }

    /// Starts an export when the Export button was pressed, and reports a finished one. The
    /// export renders on its own worker thread and GPU device, so the frame is not held up.
    fn update_export(&mut self, state: &mut ViewerState) {
        if state.export_requested {
            state.export_requested = false;
            if self.export.is_some() {
                state.status = "An export is already running".into();
            } else {
                let content = ExportContent::for_view(state, &self.volume_cpu);
                let scale = state.export_scale.max(1);
                let width = self.target.width() * scale;
                let height = self.target.height() * scale;
                match start_export(content, width, height, &state.export_path) {
                    Ok(handle) => {
                        self.export = Some(handle);
                        state.status = format!(
                            "Exporting {width} x {height} to {} ...",
                            state.export_path.trim()
                        );
                    }
                    Err(err) => state.status = format!("Export failed: {err}"),
                }
            }
        }
        let finished = self.export.as_ref().and_then(ExportHandle::try_result);
        let Some(result) = finished else {
            return;
        };
        self.export = None;
        state.status = match result {
            Ok(path) => format!("Saved {}", path.display()),
            Err(err) => format!("Export failed: {err}"),
        };
    }

    /// Starts a background read when the Load button was pressed, and takes the result of a
    /// finished read. The read itself runs on a worker thread; only the GPU upload happens here.
    fn update_load(&mut self, state: &mut ViewerState) {
        if state.load_requested {
            state.load_requested = false;
            if self.loading.is_some() {
                state.status = "A load is already running".into();
            } else {
                state.status = format!("Loading {} ...", state.dicom_path.trim());
                self.loading = Some(PendingLoad::spawn(&state.dicom_path));
            }
        }
        let finished = self.loading.as_ref().and_then(PendingLoad::poll);
        let Some(result) = finished else {
            return;
        };
        self.loading = None;
        state.status = match result {
            Ok(volume) => match tpt_nova_viz_volume::upload_volume(&mut self.renderer, &volume) {
                Ok(uploaded) => {
                    self.volume = uploaded;
                    let [nx, ny, nz] = volume.dims;
                    self.volume_cpu = Arc::new(volume);
                    format!("Loaded {nx} x {ny} x {nz} voxels")
                }
                Err(err) => format!("Load failed: {err}"),
            },
            Err(err) => format!("Load failed: {err}"),
        };
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }

    /// Runs one egui frame, draws the viewport, and presents. A frame whose surface texture
    /// cannot be acquired (timeout, occlusion) is skipped.
    fn draw(&mut self, state: &mut ViewerState) -> Result<(), Box<dyn Error>> {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => return Ok(()),
        };

        let raw_input = self.egui_state.take_egui_input(&self.window);
        let mut viewport_points = egui::Vec2::ZERO;
        let output = self.egui_ctx.run_ui(raw_input, |ui| {
            viewport_points = viewer_ui(ui, state, Some(self.texture_id));
        });
        let egui::FullOutput {
            platform_output,
            mut textures_delta,
            shapes,
            pixels_per_point,
            ..
        } = output;
        self.egui_state
            .handle_platform_output(&self.window, platform_output);

        // The viewport target follows its panel, in device pixels. Egui samples the target by
        // id, so re-registering the new view keeps the same texture id.
        let vw = (viewport_points.x * pixels_per_point).round().max(1.0) as u32;
        let vh = (viewport_points.y * pixels_per_point).round().max(1.0) as u32;
        if vw != self.target.width() || vh != self.target.height() {
            self.target = self.renderer.create_render_target(vw, vh)?;
            self.egui_renderer.update_egui_texture_from_wgpu_texture(
                &self.device,
                self.target.color_view(),
                wgpu::FilterMode::Linear,
                self.texture_id,
            );
        }
        self.update_load(state);
        match state.mode {
            ViewMode::Points => self.renderer.render_into(
                &self.target,
                &demo_scene(state.point_size),
                &[],
                &camera(vw, vh),
            ),
            ViewMode::Volume => tpt_nova_viz_volume::render_dvr_uploaded_into(
                &mut self.renderer,
                &self.target,
                &self.volume,
                &state.transfer,
                &volume_camera(),
                &volume_options(state),
            )?,
        }
        self.update_export(state);

        for (id, deltas) in &textures_delta.set {
            for delta in deltas {
                self.egui_renderer
                    .update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        let primitives = self.egui_ctx.tessellate(shapes, pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ui-encoder"),
            });
        let extra_commands = self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &primitives,
            &screen,
        );
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ui-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.05,
                            g: 0.05,
                            b: 0.07,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            self.egui_renderer.render(&mut pass, &primitives, &screen);
        }
        self.queue
            .submit(extra_commands.into_iter().chain(Some(encoder.finish())));
        self.queue.present(frame);

        for id in &textures_delta.free {
            self.egui_renderer.free_texture(id);
        }
        // Egui panics when a non-empty delta is dropped, so mark this frame's delta as handled.
        textures_delta.clear();
        Ok(())
    }
}

struct App {
    frames_left: Option<u32>,
    gfx: Option<Gfx>,
    state: ViewerState,
    error: Option<Box<dyn Error>>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        match Gfx::new(event_loop) {
            Ok(gfx) => self.gfx = Some(gfx),
            Err(err) => {
                self.error = Some(err);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_mut() else {
            return;
        };
        let response = gfx.egui_state.on_window_event(&gfx.window, &event);
        if response.repaint {
            gfx.window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => gfx.resize(size.width, size.height),
            WindowEvent::RedrawRequested => {
                if let Err(err) = gfx.draw(&mut self.state) {
                    self.error = Some(err);
                    event_loop.exit();
                    return;
                }
                if let Some(left) = self.frames_left.as_mut() {
                    *left = left.saturating_sub(1);
                    if *left == 0 {
                        event_loop.exit();
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
    }
}
