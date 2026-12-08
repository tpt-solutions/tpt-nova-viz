// SPDX-License-Identifier: MIT OR Apache-2.0
//! The window and frame loop: winit events, the wgpu surface, and one egui frame per redraw.
use crate::cloud::PendingCloud;
use crate::export::{start_export, ExportContent};
use crate::load::PendingLoad;
use crate::report::write_report;
use crate::scene::{
    camera, camera_for_bounds, cloud_scene, demo_scene, phantom, slice_count, slice_point_world,
    volume_camera, volume_options, ViewMode, ViewerState, CLOUD_POINT_BUDGET,
};
use crate::ui::viewer_ui;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use tpt_nova_viz_core::{Aabb, DVec3, RgbaImage};
use tpt_nova_viz_export::ExportHandle;
use tpt_nova_viz_measure::{Measurement, MeasurementHistory, MeasurementKind, MeasurementUnit};
use tpt_nova_viz_pointcloud::Octree;
use tpt_nova_viz_render::{GpuRenderer, RenderTarget};
use tpt_nova_viz_volume::{render_slice, Axis, GpuVolume, Volume};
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

/// Runs a native file or folder dialog on a worker thread. The result arrives on the receiver;
/// `None` inside means the user cancelled.
fn spawn_pick<F>(dialog: F) -> Receiver<Option<PathBuf>>
where
    F: FnOnce() -> Option<PathBuf> + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        // The viewer may have closed by now; a failed send is ignored.
        let _ = tx.send(dialog());
    });
    rx
}

/// Takes the dialog's answer once it is ready. The slot is cleared when the answer is taken,
/// or when the dialog thread has gone without answering.
fn take_pick(slot: &mut Option<Receiver<Option<PathBuf>>>) -> Option<Option<PathBuf>> {
    let rx = slot.as_ref()?;
    match rx.try_recv() {
        Ok(choice) => {
            *slot = None;
            Some(choice)
        }
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => {
            *slot = None;
            None
        }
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
    /// A folder dialog open on a worker thread: `None` inside means the user cancelled.
    browse: Option<Receiver<Option<PathBuf>>>,
    /// A point cloud file dialog open on a worker thread.
    cloud_browse: Option<Receiver<Option<PathBuf>>>,
    /// A point cloud being read and indexed on a worker thread, if one is running.
    cloud_loading: Option<PendingCloud>,
    /// The loaded point cloud and its bounds, when one is shown.
    cloud: Option<(Arc<Octree>, Aabb)>,
    /// Completed measurements, with undo and redo.
    history: MeasurementHistory,
    /// Points placed for the measurement in progress.
    pending: Vec<DVec3>,
    /// Slice texture key: the axis, index, window and level it was drawn with.
    slice_key: Option<(Axis, usize, u32, u32)>,
    /// The slice image shown in the slice view.
    slice_tex: Option<egui::TextureHandle>,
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
            browse: None,
            cloud_browse: None,
            cloud_loading: None,
            cloud: None,
            history: MeasurementHistory::default(),
            pending: Vec::new(),
            slice_key: None,
            slice_tex: None,
        })
    }

    /// Opens the folder dialog when the Browse button was pressed, and takes its choice. The
    /// dialog runs on a worker thread, so the frame keeps drawing while it is open.
    fn update_browse(&mut self, state: &mut ViewerState) {
        if state.browse_requested {
            state.browse_requested = false;
            if self.browse.is_none() {
                let start = state.dicom_path.trim().to_owned();
                self.browse = Some(spawn_pick(move || {
                    let mut dialog = rfd::FileDialog::new().set_title("Choose a DICOM folder");
                    if !start.is_empty() {
                        dialog = dialog.set_directory(&start);
                    }
                    dialog.pick_folder()
                }));
            }
        }
        if let Some(Some(folder)) = take_pick(&mut self.browse) {
            state.dicom_path = folder.display().to_string();
            state.status = "Folder chosen; press Load".into();
        }
    }

    /// Point cloud file dialog, reading of the chosen file, and the octree when it is ready.
    fn update_cloud(&mut self, state: &mut ViewerState) {
        if state.cloud_browse_requested {
            state.cloud_browse_requested = false;
            if self.cloud_browse.is_none() {
                let start = state.cloud_path.trim().to_owned();
                self.cloud_browse = Some(spawn_pick(move || {
                    let mut dialog = rfd::FileDialog::new()
                        .set_title("Choose a point cloud")
                        .add_filter("Point clouds", &["las", "laz", "pts", "xyz", "e57"]);
                    if let Some(dir) = Path::new(&start).parent().filter(|d| d.is_dir()) {
                        dialog = dialog.set_directory(dir);
                    }
                    dialog.pick_file()
                }));
            }
        }
        if let Some(Some(file)) = take_pick(&mut self.cloud_browse) {
            state.cloud_path = file.display().to_string();
            state.status = "Point cloud chosen; press Load".into();
        }
        if state.cloud_requested {
            state.cloud_requested = false;
            if self.cloud_loading.is_some() {
                state.status = "A point cloud is already loading".into();
            } else {
                state.status = format!("Loading {} ...", state.cloud_path.trim());
                self.cloud_loading = Some(PendingCloud::spawn(&state.cloud_path));
            }
        }
        let finished = self.cloud_loading.as_ref().and_then(PendingCloud::poll);
        let Some(result) = finished else {
            return;
        };
        self.cloud_loading = None;
        match result {
            Ok(octree) => {
                let bounds = Aabb::from_points(octree.points().iter().map(|p| p.position));
                state.status = format!("Loaded {} points", octree.points().len());
                self.cloud = Some((Arc::new(octree), bounds));
                state.mode = ViewMode::Points;
            }
            Err(err) => state.status = format!("Point cloud load failed: {err}"),
        }
    }

    /// Keeps the slice index inside the volume, and redraws the slice texture when the slice,
    /// axis, window or level changed. The volume's slice count feeds the slider.
    fn update_slice(&mut self, state: &mut ViewerState) {
        let count = slice_count(self.volume_cpu.dims, state.slice_axis);
        state.slice_count = count;
        state.slice_index = state.slice_index.min(count.saturating_sub(1));
        if state.mode != ViewMode::Slice {
            return;
        }
        let key = (
            state.slice_axis,
            state.slice_index,
            state.window.to_bits(),
            state.level.to_bits(),
        );
        if self.slice_key == Some(key) && self.slice_tex.is_some() {
            return;
        }
        let img = render_slice(
            &self.volume_cpu,
            state.slice_axis,
            state.slice_index,
            state.window,
            state.level,
        );
        let size = [img.width as usize, img.height as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, &img.pixels);
        self.slice_tex = Some(self.egui_ctx.load_texture(
            "tpt-nova-viz-slice",
            color,
            egui::TextureOptions::NEAREST,
        ));
        state.slice_px = Some(size);
        self.slice_key = Some(key);
    }

    /// Applies this frame's measurement input: a click places a point, two points make a
    /// distance, a right click drops the pending point, and undo and redo move through the
    /// history. The panel's lines are rebuilt from the history each frame.
    fn process_measure(&mut self, state: &mut ViewerState) {
        if state.measure_cancel {
            state.measure_cancel = false;
            self.pending.clear();
        }
        if state.undo_requested {
            state.undo_requested = false;
            state.status = if self.history.undo().is_some() {
                "Undid the last measurement".into()
            } else {
                "Nothing to undo".into()
            };
        }
        if state.redo_requested {
            state.redo_requested = false;
            state.status = if self.history.redo().is_some() {
                "Redid a measurement".into()
            } else {
                "Nothing to redo".into()
            };
        }
        if let Some(norm) = state.slice_click.take() {
            if state.mode == ViewMode::Slice {
                let p = slice_point_world(
                    norm,
                    state.slice_axis,
                    state.slice_index,
                    self.volume_cpu.dims,
                    self.volume_cpu.spacing,
                );
                self.pending.push(p);
                if self.pending.len() == 2 {
                    let points = std::mem::take(&mut self.pending);
                    // An invalid pair (coincident points) gives a NaN value, which the history
                    // keeps as an invalid entry.
                    let mut m = Measurement::new(
                        MeasurementKind::Distance,
                        MeasurementUnit::Millimeters,
                        points,
                    );
                    m.label = format!("distance {}", self.history.entries.len() + 1);
                    self.history.push(&m);
                }
            }
        }
        state.pending_points = self.pending.len();
        state.measure_lines = self
            .history
            .entries
            .iter()
            .map(|e| {
                let value = e
                    .value
                    .map(|v| format!("{v:.2} mm"))
                    .unwrap_or_else(|| "invalid".into());
                format!("{}: {value}", e.label)
            })
            .collect();
    }

    /// Writes the measurement report when Save report was pressed. The slice is drawn again at
    /// the viewer's current axis, index, window and level.
    fn update_report(&mut self, state: &mut ViewerState) {
        if !state.report_requested {
            return;
        }
        state.report_requested = false;
        let path = PathBuf::from(state.report_path.trim());
        let index = state
            .slice_index
            .min(slice_count(self.volume_cpu.dims, state.slice_axis).saturating_sub(1));
        let slice: RgbaImage = render_slice(
            &self.volume_cpu,
            state.slice_axis,
            index,
            state.window,
            state.level,
        );
        state.status = match write_report(&path, &slice, "Measurement report", &state.measure_lines)
        {
            Ok(()) => format!("Saved report {}", path.display()),
            Err(err) => format!("Report failed: {err}"),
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
                    // The slice texture was drawn from the old volume.
                    self.slice_key = None;
                    let [nx, ny, nz] = volume.dims;
                    self.volume_cpu = Arc::new(volume);
                    format!("Loaded {nx} x {ny} x {nz} voxels")
                }
                Err(err) => format!("Load failed: {err}"),
            },
            Err(err) => format!("Load failed: {err}"),
        };
    }

    /// Starts an export when Export was pressed, and reports the result when it is written.
    fn update_export(&mut self, state: &mut ViewerState) {
        if state.export_requested {
            state.export_requested = false;
            if self.export.is_some() {
                state.status = "An export is already running".into();
            } else {
                let content = ExportContent::for_view(state, &self.volume_cpu, self.cloud.as_ref());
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

        self.update_browse(state);
        self.update_cloud(state);
        self.update_slice(state);
        state.volume_dims = Some(self.volume_cpu.dims);
        state.volume_spacing_m = Some(self.volume_cpu.spacing.to_array());

        let slice_id = self.slice_tex.as_ref().map(|t| t.id());
        let raw_input = self.egui_state.take_egui_input(&self.window);
        let mut viewport_points = egui::Vec2::ZERO;
        let output = self.egui_ctx.run_ui(raw_input, |ui| {
            viewport_points = viewer_ui(ui, state, Some(self.texture_id), slice_id);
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
            ViewMode::Points => match &self.cloud {
                Some((octree, bounds)) => {
                    let view = camera_for_bounds(bounds, vw, vh);
                    let (scene, stats) = cloud_scene(
                        octree,
                        &view,
                        bounds.center(),
                        state.point_size,
                        CLOUD_POINT_BUDGET,
                    );
                    state.cloud_stats = Some(stats);
                    self.renderer.render_into(&self.target, &scene, &[], &view);
                }
                None => {
                    state.cloud_stats = None;
                    self.renderer.render_into(
                        &self.target,
                        &demo_scene(state.point_size),
                        &[],
                        &camera(vw, vh),
                    );
                }
            },
            ViewMode::Volume => tpt_nova_viz_volume::render_dvr_uploaded_into(
                &mut self.renderer,
                &self.target,
                &self.volume,
                &state.transfer,
                &volume_camera(),
                &volume_options(state),
            )?,
            // The slice view shows the slice texture directly, so there is nothing to draw here.
            ViewMode::Slice => {}
        }
        self.update_export(state);
        self.process_measure(state);
        self.update_report(state);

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
