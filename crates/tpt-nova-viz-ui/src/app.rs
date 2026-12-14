// SPDX-License-Identifier: MIT OR Apache-2.0
//! The window and frame loop on tpt-window. Window events become viewer state. Each frame is drawn
//! on the CPU, with the viewport and the controls in one image, and shown with `present_rgba`.
use crate::cad::{
    exploded, isolated, pick_at, pick_point, project_point, render_cad_image, section_plane,
    sectioned, Orbit, PendingCad, PICK_SLOP_PX,
};
use crate::cloud::PendingCloud;
use crate::export::{render_content, start_export, ExportContent};
use crate::gpu::GpuPath;
use crate::load::PendingLoad;
use crate::open::{classify, SourceKind};
use crate::report::write_report;
use crate::scene::{
    camera, camera_for_bounds, cloud_scene, demo_scene, phantom, slice_count, slice_point_world,
    ViewMode, ViewerState, CLOUD_POINT_BUDGET,
};
use crate::session::{
    read_session, session_path, write_session, Session, SessionNote, SessionTransfer,
    SESSION_VERSION,
};
use crate::ui::{
    fill_rect, shortcut_overlay, sidebar, status_bar, CANVAS_BG, MENU_H, MENU_MODES, PANEL_BG,
    SIDEBAR_W, STATUS_H,
};
use std::collections::hash_map::DefaultHasher;
use std::error::Error;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;
use tpt_nova_viz_cad::{plane_segments, CadModel};
use tpt_nova_viz_core::{Aabb, DVec3, RgbaImage, ViewParams, VizResult};
use tpt_nova_viz_export::{write_image, ExportHandle};
use tpt_nova_viz_gui::{draw_text, open_file, open_folder, Input, Ui, UiState, GAP, GLYPH, ROW};
use tpt_nova_viz_measure::{Measurement, MeasurementHistory, MeasurementKind, MeasurementUnit};
use tpt_nova_viz_pointcloud::Octree;
use tpt_nova_viz_soft::{composite_premultiplied_over, ScenePoint, SoftRenderer};
use tpt_nova_viz_volume::{render_slice, Axis, TransferFunction, Volume};
use tpt_window::{
    new_event_loop, ElementState, EventQueue, EventSink, ImeEvent, ImeText, KeyCode, LogicalSize,
    ModifiersState, MouseButton, MouseScrollDelta, PathAssembler, PollStatus, Window,
    WindowBuilder, WindowEvent, DEFAULT_CAPACITY,
};

/// Padding inside the sidebar and the status line, in pixels.
const PAD: u32 = 4;
/// How long one loop turn waits for events before drawing the next frame.
const FRAME_WAIT: Duration = Duration::from_millis(16);
/// Pixels per wheel line, for trackpads that report pixels.
const PIXELS_PER_LINE: f32 = 40.0;

/// Opens the viewer window and runs until it is closed, or until `frame_limit` frames have been
/// drawn when one is given. A file given as `open` is opened at start-up, as if it were dropped.
pub fn run(frame_limit: Option<u32>, open: Option<PathBuf>) -> Result<(), Box<dyn Error>> {
    let mut event_loop = new_event_loop().map_err(|e| e.to_string())?;
    let window = WindowBuilder::new()
        .with_title("tpt-nova-viz")
        .with_inner_size(LogicalSize::new(1024.0, 640.0))
        .build(&event_loop)
        .map_err(|e| e.to_string())?;
    let mut viewer = Viewer::new(phantom()?);
    viewer.recent_file = crate::recent::config_file();
    if let Some(file) = &viewer.recent_file {
        viewer.state.recent = crate::recent::load(file);
    }
    if let Some(path) = open {
        viewer.open_path(&path);
    }
    let mut queue = EventQueue::with_capacity(DEFAULT_CAPACITY);
    let mut frames_left = frame_limit;
    loop {
        let status = event_loop.step(&mut EventSink::new(&mut queue), FRAME_WAIT);
        let mut close = false;
        for ev in queue.drain() {
            match &ev.event {
                WindowEvent::CloseRequested => close = true,
                WindowEvent::FileDropped { chunk, continued } => {
                    viewer.on_file_chunk(chunk, *continued)
                }
                WindowEvent::FileHovered { .. } => {
                    viewer.state.status = "Drop a file to open it".into()
                }
                _ => viewer.on_event(&ev.event),
            }
        }
        viewer.frame(&window)?;
        if close || status == PollStatus::Exit {
            break;
        }
        if let Some(left) = frames_left.as_mut() {
            *left = left.saturating_sub(1);
            if *left == 0 {
                break;
            }
        }
    }
    Ok(())
}

/// Runs a native dialog on a worker thread. The result arrives on the receiver; `None` inside
/// means the user cancelled.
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

/// The CAD settings that change the model as drawn: explode, and the section plane. Each is a bit
/// pattern, so the comparison is exact.
/// What the CAD display copy was built from: the scalar settings, then the picked nodes when
/// isolating (they only change the copy then).
type CadDisplayKey = ([u32; 6], Vec<usize>);

/// Where each mode button of the menu bar is drawn: its label, mode, left edge and width.
fn menu_layout() -> Vec<(&'static str, ViewMode, u32, u32)> {
    let mut x = PAD;
    MENU_MODES
        .iter()
        .map(|&(label, mode)| {
            let width = label.chars().count() as u32 * GLYPH + 2 * PAD;
            let item = (label, mode, x, width);
            x += width + GAP;
            item
        })
        .collect()
}

/// Sets a pixel when it is inside the image, and does nothing when it is not.
fn put_clipped(img: &mut RgbaImage, x: i64, y: i64, c: [u8; 4]) {
    if x >= 0 && y >= 0 && (x as u32) < img.width && (y as u32) < img.height {
        img.set(x as u32, y as u32, c);
    }
}

/// A hash of the notes' texts and points, so a change to them draws the viewport again.
fn notes_hash(notes: &[crate::scene::Note]) -> u64 {
    let mut h = DefaultHasher::new();
    for n in notes {
        n.text.hash(&mut h);
        n.at.to_array().map(f64::to_bits).hash(&mut h);
    }
    h.finish()
}

/// How close, in pixels, the pointer must be to a drawn point for a note to be placed on it.
const CLOUD_PICK_PX: f32 = 10.0;

/// Draws each note: a marker at its point, and its number and text beside it. `project` gives the
/// pixel of a point, or `None` when it is not drawn.
fn draw_note_markers(
    img: &mut RgbaImage,
    notes: &[crate::scene::Note],
    project: impl Fn(DVec3) -> Option<[f32; 2]>,
) {
    const MARK: [u8; 4] = [255, 190, 60, 255];
    const TEXT: [u8; 4] = [230, 230, 230, 255];
    for (i, note) in notes.iter().enumerate() {
        let Some([x, y]) = project(note.at) else {
            continue;
        };
        let (x, y) = (x.round() as i64, y.round() as i64);
        for dy in -2..=2 {
            for dx in -2..=2 {
                put_clipped(img, x + dx, y + dy, MARK);
            }
        }
        let label = format!("{}: {}", i + 1, note.text);
        let (bx, by) = (x + 6, y - i64::from(ROW / 2));
        let width = label.chars().count() as u32 * GLYPH + 6;
        for yy in 0..i64::from(ROW) {
            for xx in 0..i64::from(width) {
                put_clipped(img, bx + xx, by + yy, PANEL_BG);
            }
        }
        let (tx, ty) = (bx + 3, by + i64::from((ROW - GLYPH) / 2));
        if tx >= 0 && ty >= 0 {
            draw_text(img, tx as u32, ty as u32, &label, TEXT);
        }
    }
}

/// The pixel where `p` is drawn by `view`, counted from the top left corner. `p` is in the
/// coordinates the view is centred on. None when `p` is behind the eye.
fn project_view(view: &ViewParams, width: u32, height: u32, p: DVec3) -> Option<[f32; 2]> {
    let clip = view.view_proj * p.extend(1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    let x = (ndc.x * 0.5 + 0.5) * f64::from(width);
    let y = (1.0 - (ndc.y * 0.5 + 0.5)) * f64::from(height);
    Some([x as f32, y as f32])
}

/// The point, in the cloud's coordinates, of the drawn point nearest the pixel `(x, y)`, when it
/// is within `CLOUD_PICK_PX`. `points` are relative to `center`, as `cloud_scene` draws them.
fn nearest_drawn_point(
    points: &[ScenePoint],
    view: &ViewParams,
    center: DVec3,
    width: u32,
    height: u32,
    x: f32,
    y: f32,
) -> Option<DVec3> {
    let mut best: Option<(f32, DVec3)> = None;
    for sp in points {
        let Some([sx, sy]) = project_view(view, width, height, sp.position) else {
            continue;
        };
        let d = (sx - x).hypot(sy - y);
        let closer = match best {
            Some((bd, _)) => d < bd,
            None => true,
        };
        if d <= CLOUD_PICK_PX && closer {
            best = Some((d, sp.position + center));
        }
    }
    best.map(|(_, at)| at)
}

/// Notes as they are saved in a session file.
fn session_notes(notes: &[crate::scene::Note]) -> Vec<SessionNote> {
    notes
        .iter()
        .map(|n| SessionNote {
            text: n.text.clone(),
            at: n.at.to_array(),
        })
        .collect()
}

/// Notes as they are read from a session file.
fn scene_notes(notes: &[SessionNote]) -> Vec<crate::scene::Note> {
    notes
        .iter()
        .map(|n| crate::scene::Note {
            text: n.text.clone(),
            at: DVec3::from_array(n.at),
        })
        .collect()
}

fn cad_display_key(state: &ViewerState) -> CadDisplayKey {
    let bits = [
        state.explode.to_bits(),
        u32::from(state.section_on),
        state.section_axis as u32,
        state.section_pos.to_bits(),
        u32::from(state.section_flip),
        u32::from(state.isolate),
    ];
    let nodes = if state.isolate {
        state.picked_nodes.clone()
    } else {
        Vec::new()
    };
    (bits, nodes)
}

/// What the viewport image was drawn from. A change to any part of it draws the image again.
#[derive(Clone, PartialEq)]
struct ViewKey {
    mode: ViewMode,
    size: (u32, u32),
    /// Volume settings: window, level and transfer function. Unused for points.
    window: u32,
    level: u32,
    transfer: Option<TransferFunction>,
    /// Whether the volume is drawn on the GPU. Unused for points.
    gpu: bool,
    /// Point size, for points. Unused for the volume.
    point_size: u32,
    /// Generation of the volume or the point cloud shown, so a new file redraws.
    generation: u64,
    /// Yaw, pitch, zoom and pan of the CAD view, as bits. Unused for the other views.
    orbit: [u64; 5],
    /// Explode and section settings of the CAD view, as bits. Unused for the other views.
    display: CadDisplayKey,
    /// Hash of the CAD notes, so placing or removing one draws the image again.
    notes: u64,
    /// Generation of the CAD model shown. Unused for the other views.
    cad_gen: u64,
}

/// All viewer state that lives between frames.
struct Viewer {
    state: ViewerState,
    ui_state: UiState,
    /// Pointer and text for the current frame. Edge flags are cleared after each frame.
    input: Input,
    right_pressed: bool,
    modifiers: ModifiersState,
    /// Scroll position of the sidebar, in pixels, and its content height from the last frame.
    sidebar_scroll: f32,
    sidebar_content: f32,
    /// The volume on the CPU, normalised. It stays in memory for as long as it is shown.
    volume_cpu: Arc<Volume>,
    volume_gen: u64,
    /// The Vulkan device for the volume view, when one opened. The volume stays uploaded to it.
    gpu: Option<GpuPath>,
    /// A point cloud, with its octree and bounds, when one is loaded.
    cloud: Option<(Arc<Octree>, Aabb)>,
    cloud_gen: u64,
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
    /// Completed measurements, with undo and redo.
    history: MeasurementHistory,
    /// Points placed for the measurement in progress.
    pending: Vec<DVec3>,
    /// Slice image key: the axis, index, window and level it was drawn with.
    slice_key: Option<(Axis, usize, u32, u32)>,
    /// The slice image, at the volume's resolution, and where it was last drawn in the window.
    slice_img: Option<RgbaImage>,
    slice_rect: Option<[u32; 4]>,
    /// The viewport image for the points or volume view, and the key it was drawn with.
    view_img: Option<RgbaImage>,
    view_key: Option<ViewKey>,
    /// Size of the viewport in pixels, from the last frame.
    viewport_px: (u32, u32),
    /// The CAD model shown in the CAD view, its generation, and the read in progress.
    cad: Option<Arc<CadModel>>,
    cad_gen: u64,
    /// The model as drawn, with the display settings and model generation it was made for.
    display: Option<(CadDisplayKey, u64, Arc<CadModel>)>,
    /// Segments where the section plane crosses the model, drawn as the cut's outline. Empty when
    /// the section is off.
    section_lines: Vec<(DVec3, DVec3)>,
    /// Where the left button went down in the CAD viewport. A short press picks a part.
    press_at: Option<[f32; 2]>,
    /// Whether Shift was held when the left button went down. A pick is read from this, so a
    /// Shift lifted just before the release still counts as held for the click.
    press_shift: bool,
    cad_loading: Option<PendingCad>,
    cad_path: String,
    cad_requested: bool,
    /// The orbit of the CAD view, and where a drag in the viewport started.
    orbit: Orbit,
    drag_from: Option<[f32; 2]>,
    /// Where a middle-button pan last saw the pointer.
    pan_from: Option<[f32; 2]>,
    middle_down: bool,
    /// Where the recent-sources list is saved, when the viewer is run from `run`.
    recent_file: Option<PathBuf>,
    /// The last file opened, so a session can name it.
    source: Option<(SourceKind, PathBuf)>,
    /// The mode a session asked for. It is applied when the session's source has loaded.
    session_mode: Option<ViewMode>,
    /// Joins the chunks of a dropped path.
    drop_path: PathAssembler,
    /// Set by F12. The next frame's picture is saved as a PNG.
    screenshot_due: bool,
    /// DPI scale of the window, from the last frame. The UI is laid out in logical pixels and
    /// scaled up to the window's physical pixels when it is presented.
    scale: f32,
}

impl Viewer {
    fn new(volume: Volume) -> Self {
        let mut state = ViewerState::default();
        // Open the GPU once, here. A failure leaves the CPU in charge and says why in the status.
        let gpu = match GpuPath::open() {
            Ok(gpu) => {
                state.gpu_available = true;
                state.use_gpu = true;
                state.status = format!("Renderer: GPU ({})", gpu.device_name());
                Some(gpu)
            }
            Err(err) => {
                if cfg!(feature = "gpu") {
                    state.status = format!("GPU unavailable, drawing on the CPU: {err}");
                }
                None
            }
        };
        Self {
            state,
            ui_state: UiState::default(),
            input: Input::default(),
            right_pressed: false,
            modifiers: ModifiersState::empty(),
            sidebar_scroll: 0.0,
            sidebar_content: 0.0,
            volume_cpu: Arc::new(volume),
            volume_gen: 0,
            gpu,
            cloud: None,
            cloud_gen: 0,
            loading: None,
            export: None,
            browse: None,
            cloud_browse: None,
            cloud_loading: None,
            history: MeasurementHistory::default(),
            pending: Vec::new(),
            slice_key: None,
            slice_img: None,
            slice_rect: None,
            view_img: None,
            view_key: None,
            viewport_px: (1, 1),
            cad: None,
            cad_gen: 0,
            display: None,
            section_lines: Vec::new(),
            press_at: None,
            press_shift: false,
            cad_loading: None,
            cad_path: String::new(),
            cad_requested: false,
            orbit: Orbit::default(),
            drag_from: None,
            pan_from: None,
            middle_down: false,
            recent_file: None,
            source: None,
            session_mode: None,
            drop_path: PathAssembler::new(),
            screenshot_due: false,
            scale: 1.0,
        }
    }

    /// Adds one chunk of a dropped path. The file opens when the path is complete.
    fn on_file_chunk(&mut self, chunk: &ImeText, continued: bool) {
        if let Some(path) = self.drop_path.push(chunk, continued) {
            self.open_path(Path::new(&path));
        }
    }

    /// Opens a file. A volume, point cloud or CAD model starts its read on a worker thread. A
    /// session file restores its view, then opens its source. Anything else is reported in the
    /// status line.
    fn open_path(&mut self, path: &Path) {
        let Some(kind) = classify(path) else {
            self.state.status = format!(
                "Cannot open {}: not a volume, point cloud, CAD model or session",
                path.display()
            );
            return;
        };
        if kind == SourceKind::Session {
            match read_session(path) {
                Ok(session) => self.apply_session(session),
                Err(err) => self.state.status = format!("Session failed: {err}"),
            }
            return;
        }
        let text = path.display().to_string();
        match kind {
            SourceKind::Volume => {
                self.state.dicom_path = text.clone();
                self.state.load_requested = true;
            }
            SourceKind::Points => {
                self.state.cloud_path = text.clone();
                self.state.cloud_requested = true;
            }
            SourceKind::Cad => {
                self.cad_path = text.clone();
                self.cad_requested = true;
            }
            SourceKind::Session => unreachable!("session files are handled above"),
        }
        self.source = Some((kind, path.to_path_buf()));
        self.remember(path);
        self.state.status = format!("Opening {text} ...");
    }

    /// Adds `path` to the recent sources and saves the list, when a list file is set.
    fn remember(&mut self, path: &Path) {
        crate::recent::push(&mut self.state.recent, &path.display().to_string());
        if let Some(file) = &self.recent_file {
            // A list that cannot be saved is not worth stopping the viewer for.
            let _ = crate::recent::save(file, &self.state.recent);
        }
    }

    /// Restores the view a session saved, then opens its source. A session that names another
    /// session, or a file the viewer does not read, is refused, so sessions cannot loop.
    fn apply_session(&mut self, session: Session) {
        let Some(mode) = parse_mode(&session.mode) else {
            self.state.status = format!("Session names an unknown view {:?}", session.mode);
            return;
        };
        let source = Path::new(&session.source);
        match classify(source) {
            Some(SourceKind::Session) | None => {
                self.state.status = format!("Session source {} cannot be opened", session.source);
                return;
            }
            Some(_) => {}
        }
        self.state.window = session.window;
        self.state.level = session.level;
        self.state.point_size = session.point_size;
        self.orbit = Orbit {
            yaw: session.yaw,
            pitch: session.pitch,
            zoom: session.zoom,
            pan: [session.pan_x, session.pan_y],
        };
        self.history.entries = session.measurements.clone();
        self.history.undone.clear();
        self.state.notes = scene_notes(&session.notes);
        self.state.cloud_notes = scene_notes(&session.cloud_notes);
        self.state.volume_notes = scene_notes(&session.volume_notes);
        if let Some(transfer) = &session.transfer {
            self.state.transfer = transfer.to_function();
        }
        self.session_mode = Some(mode);
        self.open_path(source);
    }

    /// Writes a session beside the source that is open: its name with `.nviz.json` added.
    fn save_session(&mut self) {
        let Some((kind, source)) = self.source.clone() else {
            self.state.status = "Open a model before saving a session".into();
            return;
        };
        let session = Session {
            version: SESSION_VERSION,
            source: source.display().to_string(),
            kind: kind_name(kind).into(),
            mode: mode_name(self.state.mode).into(),
            window: self.state.window,
            level: self.state.level,
            point_size: self.state.point_size,
            yaw: self.orbit.yaw,
            pitch: self.orbit.pitch,
            zoom: self.orbit.zoom,
            pan_x: self.orbit.pan[0],
            pan_y: self.orbit.pan[1],
            measurements: self.history.entries.clone(),
            notes: session_notes(&self.state.notes),
            cloud_notes: session_notes(&self.state.cloud_notes),
            volume_notes: session_notes(&self.state.volume_notes),
            transfer: Some(SessionTransfer::from_function(&self.state.transfer)),
        };
        let path = session_path(&source);
        self.state.status = match write_session(&path, &session) {
            Ok(()) => format!("Saved session {}", path.display()),
            Err(err) => format!("Session save failed: {err}"),
        };
    }

    /// Starts the CAD read when one was asked for, and takes the model when it is ready.
    fn update_cad(&mut self) {
        if self.cad_requested {
            self.cad_requested = false;
            if self.cad_loading.is_some() {
                self.state.status = "A CAD model is already loading".into();
            } else {
                self.state.status = format!("Loading {} ...", self.cad_path.trim());
                self.cad_loading = Some(PendingCad::spawn(&self.cad_path));
            }
        }
        let finished = self.cad_loading.as_ref().and_then(PendingCad::poll);
        let Some(result) = finished else {
            return;
        };
        self.cad_loading = None;
        match result {
            Ok(model) => {
                let triangles = model.triangle_count();
                self.cad = Some(Arc::new(model));
                self.cad_gen += 1;
                self.state.picked = None;
                self.state.picked_nodes.clear();
                // A model opened by hand is framed from the default orbit. A session keeps the
                // orbit it saved.
                if self.session_mode.is_none() {
                    self.orbit = Orbit::default();
                    self.state.notes.clear();
                    self.state.placing_note = false;
                }
                self.state.mode = self.session_mode.take().unwrap_or(ViewMode::Cad);
                self.state.status = format!("Loaded {triangles} triangles");
            }
            Err(err) => self.state.status = format!("CAD load failed: {err}"),
        }
    }

    /// Orbits and zooms the CAD view from the pointer. A drag that starts in the viewport turns
    /// the model, and the wheel zooms while the pointer is over the viewport.
    fn update_orbit(&mut self, vw: u32, vh: u32) {
        // Placing a note on the point cloud or the volume needs only the click: those views do not
        // orbit.
        if self.state.placing_note && matches!(self.state.mode, ViewMode::Points | ViewMode::Volume)
        {
            self.update_note_click(vw, vh);
            return;
        }
        if self.state.mode != ViewMode::Cad {
            self.drag_from = None;
            self.press_at = None;
            return;
        }
        let p = self.input.pos;
        let in_view = p[0] >= SIDEBAR_W as f32
            && p[0] < (SIDEBAR_W + vw) as f32
            && p[1] >= 0.0
            && p[1] < vh as f32;
        // A press always sets the drag's start, so a press outside the viewport drags nothing.
        if self.input.pressed {
            self.drag_from = in_view.then_some(p);
            self.press_at = in_view.then_some(p);
        }
        if !self.input.down {
            self.drag_from = None;
        }
        if let Some(from) = self.drag_from {
            self.orbit.drag(p[0] - from[0], p[1] - from[1]);
            self.drag_from = Some(p);
        }
        // Middle-button drag pans. It starts inside the viewport and carries on out of it.
        if self.middle_down && self.pan_from.is_none() && in_view {
            self.pan_from = Some(p);
        }
        if !self.middle_down {
            self.pan_from = None;
        }
        if let Some(from) = self.pan_from {
            self.orbit.pan_by(p[0] - from[0], p[1] - from[1], vw, vh);
            self.pan_from = Some(p);
        }
        // A release close to where the press began is a click, and a click names the part under it.
        if self.input.released {
            if let Some(from) = self.press_at.take() {
                if (p[0] - from[0]).hypot(p[1] - from[1]) < PICK_SLOP_PX {
                    if self.state.placing_note {
                        self.place_note_at_pointer(vw, vh);
                    } else {
                        self.pick_at_pointer(vw, vh, self.press_shift);
                    }
                }
            }
        }
        if in_view && self.input.scroll != 0.0 {
            self.orbit.zoom_by(self.input.scroll);
        }
    }

    /// Names the part under the pointer, or clears the name when the pointer is off the model.
    fn pick_at_pointer(&mut self, vw: u32, vh: u32, shift: bool) {
        let Some(model) = self.display_cad() else {
            return;
        };
        let p = self.input.pos;
        let x = f64::from(p[0] - SIDEBAR_W as f32);
        let y = f64::from(p[1]);
        let hit = pick_at(&model, self.orbit, vw, vh, x, y).map(|hit| hit.node);
        match hit {
            // Shift adds the part, or removes it when it is already picked. A plain click picks
            // only this part.
            Some(node) => {
                if shift {
                    if let Some(at) = self.state.picked_nodes.iter().position(|&n| n == node) {
                        self.state.picked_nodes.remove(at);
                    } else {
                        self.state.picked_nodes.push(node);
                    }
                } else {
                    self.state.picked_nodes = vec![node];
                }
            }
            // A click on nothing clears the pick, but a shift-click on nothing keeps it.
            None if !shift => self.state.picked_nodes.clear(),
            None => {}
        }
        // The label names the last part in the selection, or none when it is empty.
        self.state.picked = self.state.picked_nodes.last().and_then(|&node| {
            model.nodes.get(node).map(|node| {
                if node.name.is_empty() {
                    "Unnamed part".to_owned()
                } else {
                    node.name.clone()
                }
            })
        });
    }

    /// The model as it is drawn: the loaded model, moved apart by the explode slider and cut by
    /// the section plane. The copy is rebuilt only when those settings or the loaded model change.
    fn display_cad(&mut self) -> Option<Arc<CadModel>> {
        let model = self.cad.clone()?;
        let bits = cad_display_key(&self.state);
        if let Some((b, g, shown)) = &self.display {
            if *b == bits && *g == self.cad_gen {
                return Some(Arc::clone(shown));
            }
        }
        let moved = if self.state.explode > 0.0 {
            Arc::new(exploded(&model, self.state.explode))
        } else {
            Arc::clone(&model)
        };
        // Isolating keeps the picked part and the parts under it. With no part picked there is
        // nothing to keep, so every part stays.
        let moved = if self.state.isolate && !self.state.picked_nodes.is_empty() {
            Arc::new(isolated(&moved, &self.state.picked_nodes))
        } else {
            moved
        };
        let mut section_lines = Vec::new();
        let shown = match section_plane(
            &model.bounds,
            self.state.section_axis,
            self.state.section_pos,
            self.state.section_flip,
        ) {
            Some(plane) if self.state.section_on => {
                // The outline is where the plane crosses the model before it is cut.
                section_lines = plane_segments(&moved, &plane);
                Arc::new(sectioned(&moved, &plane))
            }
            _ => moved,
        };
        self.section_lines = section_lines;
        self.display = Some((bits, self.cad_gen, Arc::clone(&shown)));
        Some(shown)
    }

    /// Places a note at the model point under the pointer. Notes are kept in the loaded model's
    /// coordinates, so a note is placed only with Explode at zero, when the parts are where they
    /// were loaded. A miss keeps placing mode on, so the next click can try again.
    fn place_note_at_pointer(&mut self, vw: u32, vh: u32) {
        if self.state.explode > 0.0 {
            self.state.status = "Set Explode to 0 to place a note".into();
            return;
        }
        let Some(model) = self.display_cad() else {
            return;
        };
        let p = self.input.pos;
        let x = f64::from(p[0] - SIDEBAR_W as f32);
        let y = f64::from(p[1]);
        match pick_point(&model, self.orbit, vw, vh, x, y) {
            Some(at) => {
                let text = crate::scene::note_text(&self.state.note_text);
                self.state.notes.push(crate::scene::Note { text, at });
                self.state.placing_note = false;
                self.state.status = format!("Added note {}", self.state.notes.len());
            }
            None => {
                self.state.status = "No part under the pointer to place a note on".into();
            }
        }
    }

    /// Places a note on a click in the viewport, for the point cloud or the volume. A press and a
    /// release close together is a click; a drag is not.
    fn update_note_click(&mut self, vw: u32, vh: u32) {
        let p = self.input.pos;
        let in_view = p[0] >= SIDEBAR_W as f32
            && p[0] < (SIDEBAR_W + vw) as f32
            && p[1] >= 0.0
            && p[1] < vh as f32;
        if self.input.pressed {
            self.press_at = in_view.then_some(p);
        }
        if self.input.released {
            if let Some(from) = self.press_at.take() {
                if (p[0] - from[0]).hypot(p[1] - from[1]) < PICK_SLOP_PX {
                    match self.state.mode {
                        ViewMode::Volume => self.place_volume_note_at_pointer(vw, vh),
                        _ => self.place_cloud_note_at_pointer(vw, vh),
                    }
                }
            }
        }
    }

    /// Places a note on the volume where the ray through the pointer first meets opaque material.
    /// The note is kept in the unit cube the volume camera frames, so it stays put as the window
    /// and level change.
    fn place_volume_note_at_pointer(&mut self, vw: u32, vh: u32) {
        let p = self.input.pos;
        let x = f64::from(p[0] - SIDEBAR_W as f32);
        let y = f64::from(p[1]);
        let spacing = crate::scene::render_spacing(&self.volume_cpu);
        let hit = crate::scene::volume_pick(
            &self.volume_cpu,
            spacing,
            &self.state.transfer,
            self.state.window,
            self.state.level,
            &crate::scene::volume_camera(),
            (vw, vh),
            (x, y),
        );
        match hit {
            Some(at) => {
                let text = crate::scene::note_text(&self.state.note_text);
                self.state
                    .volume_notes
                    .push(crate::scene::Note { text, at });
                self.state.placing_note = false;
                self.state.status = format!("Added note {}", self.state.volume_notes.len());
            }
            None => {
                self.state.status = "No visible volume under the pointer to place a note on".into();
            }
        }
    }

    /// Places a note on the point cloud at the drawn point nearest the pointer. The note keeps the
    /// cloud's own coordinates, so it stays on the same point when the view moves.
    fn place_cloud_note_at_pointer(&mut self, vw: u32, vh: u32) {
        let Some((octree, bounds)) = self.cloud.clone() else {
            self.state.status = "Open a point cloud to place a note".into();
            return;
        };
        let center = bounds.center();
        let view = camera_for_bounds(&bounds, vw, vh);
        let (scene, _) = cloud_scene(
            &octree,
            &view,
            center,
            self.state.point_size,
            CLOUD_POINT_BUDGET,
        );
        let p = self.input.pos;
        let x = p[0] - SIDEBAR_W as f32;
        match nearest_drawn_point(&scene.points, &view, center, vw, vh, x, p[1]) {
            Some(at) => {
                let text = crate::scene::note_text(&self.state.note_text);
                self.state.cloud_notes.push(crate::scene::Note { text, at });
                self.state.placing_note = false;
                self.state.status = format!("Added note {}", self.state.cloud_notes.len());
            }
            None => {
                self.state.status = "No point under the pointer to place a note on".into();
            }
        }
    }

    /// Draws the CAD notes over the model.
    fn draw_notes(&self, img: &mut RgbaImage, model: &CadModel, vw: u32, vh: u32) {
        draw_note_markers(img, &self.state.notes, |at| {
            project_point(model, self.orbit, vw, vh, at)
        });
    }

    /// Draws the CAD model from the orbit camera, over the canvas colour. With no model it shows
    /// the canvas alone.
    fn render_cad_view(&mut self, vw: u32, vh: u32) -> VizResult<RgbaImage> {
        let model = self.display_cad();
        let mut img = render_cad_image(model.as_deref(), self.orbit, vw, vh, &self.section_lines)?;
        if let Some(model) = model.as_deref() {
            self.draw_notes(&mut img, model, vw, vh);
        }
        Ok(img)
    }

    /// Records one window event as pointer or text input, or as a keyboard shortcut.
    fn on_event(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                // The body is laid out below the menu bar, so its pointer is moved up by the bar.
                let p = logical_pos([position.x as f32, position.y as f32], self.scale);
                self.input.pos = [p[0], p[1] - MENU_H as f32];
            }
            WindowEvent::MouseInput { state, button } => match (button, state) {
                (MouseButton::Left, ElementState::Pressed) => {
                    self.input.down = true;
                    self.input.pressed = true;
                    self.press_shift = self.modifiers.shift();
                }
                (MouseButton::Left, ElementState::Released) => {
                    self.input.down = false;
                    self.input.released = true;
                }
                (MouseButton::Middle, ElementState::Pressed) => self.middle_down = true,
                (MouseButton::Middle, ElementState::Released) => self.middle_down = false,
                (MouseButton::Right, ElementState::Pressed) => self.right_pressed = true,
                _ => {}
            },
            WindowEvent::MouseWheel { delta, .. } => match delta {
                MouseScrollDelta::LineDelta { y, .. } => self.input.scroll += *y,
                MouseScrollDelta::PixelDelta { y, .. } => {
                    self.input.scroll += *y as f32 / PIXELS_PER_LINE
                }
            },
            WindowEvent::ModifiersChanged(m) => self.modifiers = *m,
            WindowEvent::KeyboardInput {
                state: ElementState::Pressed,
                key_code,
                ..
            } => self.on_key(*key_code),
            WindowEvent::Ime(ImeEvent::Commit { text, .. }) => {
                self.input.text.push_str(text.as_str())
            }
            _ => {}
        }
    }

    /// The keyboard shortcuts. Letters go to a focused text field instead.
    fn on_key(&mut self, key: KeyCode) {
        if key == KeyCode::Backspace {
            self.input.backspace = true;
            return;
        }
        if self.ui_state.editing() {
            return;
        }
        let ctrl = self.modifiers.control();
        let shift = self.modifiers.shift();
        match key {
            KeyCode::V if !ctrl => self.state.mode = ViewMode::Volume,
            KeyCode::P if !ctrl => self.state.mode = ViewMode::Points,
            KeyCode::S if !ctrl => self.state.mode = ViewMode::Slice,
            KeyCode::S if ctrl => self.save_session(),
            KeyCode::C if !ctrl => self.state.mode = ViewMode::Cad,
            KeyCode::R if !ctrl => self.orbit = Orbit::default(),
            KeyCode::Z if ctrl && shift => self.state.redo_requested = true,
            KeyCode::Z if ctrl => self.state.undo_requested = true,
            KeyCode::Y if ctrl => self.state.redo_requested = true,
            // `?` is Shift+Slash on most layouts.
            KeyCode::Slash if shift => self.state.show_shortcuts = !self.state.show_shortcuts,
            KeyCode::F1 => self.state.show_shortcuts = !self.state.show_shortcuts,
            KeyCode::F12 => self.screenshot_due = true,
            KeyCode::Escape => self.state.show_shortcuts = false,
            _ => {}
        }
    }

    /// Runs one frame: the requests from last frame's controls, then the drawing, then the
    /// present. The edge flags of the input are cleared at the end.
    fn frame(&mut self, window: &Window) -> Result<(), Box<dyn Error>> {
        let size = window.size();
        let (pw, ph) = (size.width.max(1), size.height.max(1));
        self.scale = window_scale(window);
        let (w, h) = (logical_size(pw, self.scale), logical_size(ph, self.scale));
        // The body (viewport, sidebar and status bar) is laid out below the menu bar.
        let body_h = h.saturating_sub(MENU_H).max(1);
        let vw = w.saturating_sub(SIDEBAR_W).max(1);
        let vh = body_h.saturating_sub(STATUS_H).max(1);
        self.viewport_px = (vw, vh);

        self.update_browse();
        self.update_cloud();
        self.update_slice();
        self.state.volume_dims = Some(self.volume_cpu.dims);
        self.state.volume_spacing_m = Some(self.volume_cpu.spacing.to_array());
        self.update_load();
        self.update_cad();
        self.update_orbit(vw, vh);
        self.update_viewport(vw, vh);
        self.update_export();
        self.process_measure();
        self.update_report();

        // The body is drawn first, from the top of its own area.
        let mut body = RgbaImage::new(w, body_h);
        fill_rect(&mut body, 0, 0, w, body_h, CANVAS_BG);
        self.draw_viewport(&mut body, vw, vh);
        self.draw_sidebar(&mut body, body_h);
        fill_rect(
            &mut body,
            SIDEBAR_W,
            body_h - STATUS_H,
            vw,
            STATUS_H,
            PANEL_BG,
        );
        {
            let input = self.pointer_input(false, [0.0, 0.0]);
            let mut ui = Ui::new(
                &mut body,
                input,
                &mut self.ui_state,
                [SIDEBAR_W + PAD, body_h - STATUS_H + GAP],
                vw.saturating_sub(2 * PAD),
            );
            status_bar(&mut ui, &self.state);
        }
        if self.state.show_shortcuts {
            let (x, y) = (SIDEBAR_W + 16, 16);
            let rows = crate::ui::SHORTCUTS.len() as u32;
            let box_h = rows * (ROW + GAP) + 2 * PAD;
            fill_rect(&mut body, x, y, 420, box_h, PANEL_BG);
            let input = self.pointer_input(false, [0.0, 0.0]);
            let mut ui = Ui::new(
                &mut body,
                input,
                &mut self.ui_state,
                [x + PAD, y + PAD],
                412,
            );
            shortcut_overlay(&mut ui);
        }
        // The window: the menu bar on top, the body under it.
        let mut canvas = RgbaImage::new(w, h);
        fill_rect(&mut canvas, 0, 0, w, MENU_H.min(h), PANEL_BG);
        let start = (MENU_H.min(h) as usize) * w as usize * 4;
        let n = body.pixels.len().min(canvas.pixels.len() - start);
        canvas.pixels[start..start + n].copy_from_slice(&body.pixels[..n]);
        self.draw_menu(&mut canvas, w);
        self.slice_pointer();
        // The screenshot is the window as presented, so it is taken from the scaled frame.
        let frame = to_physical(canvas, pw, ph);
        if std::mem::take(&mut self.screenshot_due) {
            let path = screenshot_path(self.source.as_ref().map(|(_, p)| p.as_path()));
            self.state.status = match write_image(&frame, &path) {
                Ok(()) => format!("Saved screenshot to {}", path.display()),
                Err(e) => format!("Screenshot failed: {e}"),
            };
        }

        tpt_nova_viz_window::present(window, &frame).map_err(|e| e.to_string())?;
        self.end_frame_input();
        Ok(())
    }

    /// Draws the menu bar's mode choices in the top rows of `canvas`, and switches the mode when
    /// one is clicked. The pointer is in body coordinates, so it is moved back into the bar.
    fn draw_menu(&mut self, canvas: &mut RgbaImage, w: u32) {
        let p = self.input.pos;
        let inside = p[0] >= 0.0 && p[0] < w as f32 && p[1] >= -(MENU_H as f32) && p[1] < 0.0;
        let mut clicked = None;
        for (label, mode, x, width) in menu_layout() {
            let input = self.pointer_input(inside, [0.0, -(MENU_H as f32)]);
            let selected = self.state.mode == mode;
            let mut ui = Ui::new(canvas, input, &mut self.ui_state, [x, GAP], width);
            if ui.choice(label, selected) {
                clicked = Some(mode);
            }
        }
        if let Some(mode) = clicked {
            self.state.mode = mode;
        }
    }

    /// The input the widgets see this frame. `inside` is false when the pointer is over another
    /// area, so the widgets there cannot be hit; `offset` moves the pointer into their image.
    fn pointer_input(&self, inside: bool, offset: [f32; 2]) -> Input {
        let mut input = self.input.clone();
        input.pos = if inside {
            [self.input.pos[0] - offset[0], self.input.pos[1] - offset[1]]
        } else {
            [-1.0, -1.0]
        };
        if !inside {
            input.scroll = 0.0;
        }
        input
    }

    /// Clears the per-frame parts of the input.
    fn end_frame_input(&mut self) {
        self.input.pressed = false;
        self.input.released = false;
        self.input.scroll = 0.0;
        self.input.text.clear();
        self.input.backspace = false;
        self.right_pressed = false;
    }

    /// Draws the controls into their own image, scrolled, then copies the visible part into the
    /// canvas. Widgets see the pointer in the scrolled image's coordinates.
    fn draw_sidebar(&mut self, canvas: &mut RgbaImage, h: u32) {
        let visible = h.saturating_sub(STATUS_H);
        let pointer = self.input.pos;
        let inside = pointer[0] >= 0.0
            && pointer[0] < SIDEBAR_W as f32
            && pointer[1] >= 0.0
            && pointer[1] < visible as f32;
        if inside && self.input.scroll != 0.0 {
            self.sidebar_scroll -= self.input.scroll * (ROW + GAP) as f32;
        }
        let max_scroll = (self.sidebar_content + 2.0 * GAP as f32 - visible as f32).max(0.0);
        self.sidebar_scroll = self.sidebar_scroll.clamp(0.0, max_scroll);

        // Tall enough for the content seen last frame, so nothing is cut off after a resize.
        let scratch_h = visible.max(self.sidebar_content as u32 + 2 * GAP + ROW);
        let mut scratch = RgbaImage::new(SIDEBAR_W, scratch_h);
        fill_rect(&mut scratch, 0, 0, SIDEBAR_W, scratch_h, PANEL_BG);
        let offset = [0.0, -self.sidebar_scroll];
        let input = self.pointer_input(inside, offset);
        {
            let mut ui = Ui::new(
                &mut scratch,
                input,
                &mut self.ui_state,
                [PAD, PAD],
                SIDEBAR_W - 2 * PAD,
            );
            sidebar(&mut ui, &mut self.state);
            self.sidebar_content = ui.bottom() as f32;
        }

        let top = self.sidebar_scroll as u32;
        let copy_w = SIDEBAR_W.min(canvas.width) as usize;
        let scratch_row = SIDEBAR_W as usize * 4;
        let canvas_row = canvas.width as usize * 4;
        for y in 0..visible.min(canvas.height) {
            let sy = y + top;
            if sy >= scratch_h {
                break;
            }
            let src = sy as usize * scratch_row;
            let dst = y as usize * canvas_row;
            canvas.pixels[dst..dst + copy_w * 4]
                .copy_from_slice(&scratch.pixels[src..src + copy_w * 4]);
        }
    }

    /// Copies the viewport image, or the slice, into the canvas beside the controls.
    fn draw_viewport(&mut self, canvas: &mut RgbaImage, vw: u32, vh: u32) {
        if self.state.mode == ViewMode::Slice {
            self.draw_slice(canvas, vw, vh);
            return;
        }
        self.slice_rect = None;
        let Some(img) = &self.view_img else { return };
        for y in 0..vh.min(img.height) {
            for x in 0..vw.min(img.width) {
                canvas.set(SIDEBAR_W + x, y, img.get(x, y));
            }
        }
    }

    /// Draws the slice image scaled to fit the viewport, keeping its aspect ratio, and records
    /// where it went so clicks can be mapped back to the slice.
    fn draw_slice(&mut self, canvas: &mut RgbaImage, vw: u32, vh: u32) {
        self.slice_rect = None;
        let Some(img) = &self.slice_img else { return };
        // A zero-size slice or viewport has nothing to draw. A minimized window has a 0 x 0
        // viewport, and `clamp(1, 0)` panics, so this check must come first.
        if img.width == 0 || img.height == 0 || vw == 0 || vh == 0 {
            return;
        }
        let scale = (vw as f32 / img.width as f32).min(vh as f32 / img.height as f32);
        let dw = ((img.width as f32 * scale).floor() as u32).clamp(1, vw);
        let dh = ((img.height as f32 * scale).floor() as u32).clamp(1, vh);
        let ox = SIDEBAR_W + (vw - dw) / 2;
        let oy = (vh - dh) / 2;
        for y in 0..dh {
            let sy = ((y as f32 / scale) as u32).min(img.height - 1);
            for x in 0..dw {
                let sx = ((x as f32 / scale) as u32).min(img.width - 1);
                canvas.set(ox + x, oy + y, img.get(sx, sy));
            }
        }
        self.slice_rect = Some([ox, oy, dw, dh]);
    }

    /// Turns the pointer over the slice into a click for the measurement, and a right click into
    /// a request to drop the first point.
    fn slice_pointer(&mut self) {
        let Some([x, y, w, h]) = self.slice_rect else {
            return;
        };
        let p = self.input.pos;
        let inside =
            p[0] >= x as f32 && p[0] < (x + w) as f32 && p[1] >= y as f32 && p[1] < (y + h) as f32;
        if !inside {
            return;
        }
        if self.input.pressed {
            self.state.slice_click =
                Some([(p[0] - x as f32) / w as f32, (p[1] - y as f32) / h as f32]);
        }
        if self.right_pressed {
            self.state.measure_cancel = true;
        }
    }

    /// Draws the points or volume view for a viewport of `vw` by `vh` pixels, when the settings
    /// it was drawn from changed. The slice view has its own image.
    fn update_viewport(&mut self, vw: u32, vh: u32) {
        if self.state.mode == ViewMode::Slice {
            return;
        }
        let state = &self.state;
        let volume_view = state.mode == ViewMode::Volume;
        let key = ViewKey {
            mode: state.mode,
            size: (vw, vh),
            window: if volume_view {
                state.window.to_bits()
            } else {
                0
            },
            level: if volume_view {
                state.level.to_bits()
            } else {
                0
            },
            transfer: volume_view.then(|| state.transfer.clone()),
            gpu: volume_view && state.use_gpu,
            point_size: if volume_view {
                0
            } else {
                state.point_size.to_bits()
            },
            generation: if volume_view {
                self.volume_gen
            } else {
                self.cloud_gen
            },
            orbit: if state.mode == ViewMode::Cad {
                [
                    self.orbit.yaw.to_bits(),
                    self.orbit.pitch.to_bits(),
                    self.orbit.zoom.to_bits(),
                    self.orbit.pan[0].to_bits(),
                    self.orbit.pan[1].to_bits(),
                ]
            } else {
                [0; 5]
            },
            display: if state.mode == ViewMode::Cad {
                cad_display_key(state)
            } else {
                ([0; 6], Vec::new())
            },
            notes: match state.mode {
                ViewMode::Cad => notes_hash(&state.notes),
                ViewMode::Points => notes_hash(&state.cloud_notes),
                ViewMode::Volume => notes_hash(&state.volume_notes),
                _ => 0,
            },
            cad_gen: if state.mode == ViewMode::Cad {
                self.cad_gen
            } else {
                0
            },
        };
        if self.view_key.as_ref() == Some(&key) && self.view_img.is_some() {
            return;
        }
        match self.render_viewport(vw, vh) {
            Ok(img) => self.view_img = Some(img),
            Err(err) => {
                self.view_img = None;
                self.state.status = format!("Drawing failed: {err}");
            }
        }
        self.view_key = Some(key);
    }

    fn render_viewport(&mut self, vw: u32, vh: u32) -> VizResult<RgbaImage> {
        match self.state.mode {
            ViewMode::Volume => {
                let volume = match self.gpu_volume(vw, vh) {
                    Some(img) => img,
                    None => {
                        let content =
                            ExportContent::Volume(Arc::clone(&self.volume_cpu), self.state.clone());
                        render_content(&content, vw, vh)?
                    }
                };
                // The volume is premultiplied, so it goes over the background to give an opaque image.
                let mut base = RgbaImage::new(vw, vh);
                fill_rect(&mut base, 0, 0, vw, vh, CANVAS_BG);
                composite_premultiplied_over(&mut base, &volume)?;
                let camera = crate::scene::volume_camera();
                draw_note_markers(&mut base, &self.state.volume_notes, |at| {
                    crate::scene::project_volume(&camera, vw, vh, at)
                });
                Ok(base)
            }
            ViewMode::Points => match &self.cloud {
                Some((octree, bounds)) => {
                    let view = camera_for_bounds(bounds, vw, vh);
                    let (scene, stats) = cloud_scene(
                        octree,
                        &view,
                        bounds.center(),
                        self.state.point_size,
                        CLOUD_POINT_BUDGET,
                    );
                    self.state.cloud_stats = Some(stats);
                    let mut img = SoftRenderer::new().render(&scene, &view, vw, vh)?;
                    let center = bounds.center();
                    // The cloud's notes are in its own coordinates; the scene is drawn relative to
                    // the centre, so the notes are too.
                    draw_note_markers(&mut img, &self.state.cloud_notes, |at| {
                        project_view(&view, vw, vh, at - center)
                    });
                    Ok(img)
                }
                None => {
                    self.state.cloud_stats = None;
                    SoftRenderer::new().render(
                        &demo_scene(self.state.point_size),
                        &camera(vw, vh),
                        vw,
                        vh,
                    )
                }
            },
            ViewMode::Cad => self.render_cad_view(vw, vh),
            ViewMode::Slice => unreachable!("the slice view has its own image"),
        }
    }

    /// Draws the volume on the GPU when it is switched on and a device is open. On failure it sets
    /// the status line and returns `None`, so the CPU draws this frame instead.
    fn gpu_volume(&mut self, vw: u32, vh: u32) -> Option<RgbaImage> {
        if !self.state.use_gpu {
            return None;
        }
        let gpu = self.gpu.as_mut()?;
        match gpu.render(&self.volume_cpu, self.volume_gen, &self.state, vw, vh) {
            Ok(img) => Some(img),
            Err(err) => {
                self.state.status = format!("GPU drawing failed, using the CPU: {err}");
                None
            }
        }
    }

    /// Opens the folder dialog when the Browse button was pressed, and takes its choice. The
    /// dialog runs on a worker thread, so the frame keeps drawing while it is open.
    fn update_browse(&mut self) {
        if self.state.browse_requested {
            self.state.browse_requested = false;
            if self.browse.is_none() {
                let start = self.state.dicom_path.trim().to_owned();
                self.browse = Some(spawn_pick(move || {
                    open_folder("Choose a DICOM folder", Some(Path::new(&start)))
                }));
            }
        }
        if let Some(Some(folder)) = take_pick(&mut self.browse) {
            self.state.dicom_path = folder.display().to_string();
            self.state.status = "Folder chosen; press Load".into();
        }
    }

    /// Point cloud file dialog, reading of the chosen file, and the octree when it is ready.
    fn update_cloud(&mut self) {
        if self.state.cloud_browse_requested {
            self.state.cloud_browse_requested = false;
            if self.cloud_browse.is_none() {
                let start = self.state.cloud_path.trim().to_owned();
                self.cloud_browse = Some(spawn_pick(move || {
                    let dir = Path::new(&start).parent().map(Path::to_path_buf);
                    open_file(
                        "Choose a point cloud",
                        &["las", "pts", "xyz", "e57"],
                        dir.as_deref(),
                    )
                }));
            }
        }
        if let Some(Some(file)) = take_pick(&mut self.cloud_browse) {
            self.state.cloud_path = file.display().to_string();
            self.state.status = "Point cloud chosen; press Load".into();
        }
        if self.state.cloud_requested {
            self.state.cloud_requested = false;
            if self.cloud_loading.is_some() {
                self.state.status = "A point cloud is already loading".into();
            } else {
                self.state.status = format!("Loading {} ...", self.state.cloud_path.trim());
                self.cloud_loading = Some(PendingCloud::spawn(&self.state.cloud_path));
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
                self.state.status = format!("Loaded {} points", octree.points().len());
                self.cloud = Some((Arc::new(octree), bounds));
                self.cloud_gen += 1;
                // A cloud opened by hand starts without notes. A session keeps its notes.
                if self.session_mode.is_none() {
                    self.state.cloud_notes.clear();
                    self.state.placing_note = false;
                }
                self.state.mode = self.session_mode.take().unwrap_or(ViewMode::Points);
            }
            Err(err) => self.state.status = format!("Point cloud load failed: {err}"),
        }
    }

    /// Keeps the slice index inside the volume, and redraws the slice image when the slice,
    /// axis, window or level changed. The volume's slice count feeds the slider.
    fn update_slice(&mut self) {
        let count = slice_count(self.volume_cpu.dims, self.state.slice_axis);
        self.state.slice_count = count;
        self.state.slice_index = self.state.slice_index.min(count.saturating_sub(1));
        if self.state.mode != ViewMode::Slice {
            return;
        }
        let state = &self.state;
        let key = (
            state.slice_axis,
            state.slice_index,
            state.window.to_bits(),
            state.level.to_bits(),
        );
        if self.slice_key == Some(key) && self.slice_img.is_some() {
            return;
        }
        let img = render_slice(
            &self.volume_cpu,
            state.slice_axis,
            state.slice_index,
            state.window,
            state.level,
        );
        self.state.slice_px = Some([img.width as usize, img.height as usize]);
        self.slice_img = Some(img);
        self.slice_key = Some(key);
    }

    /// Applies this frame's measurement input: a click places a point, two points make a
    /// distance, a right click drops the pending point, and undo and redo move through the
    /// history. The panel's lines are rebuilt from the history each frame.
    fn process_measure(&mut self) {
        let state = &mut self.state;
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
    fn update_report(&mut self) {
        if !self.state.report_requested {
            return;
        }
        self.state.report_requested = false;
        let path = PathBuf::from(self.state.report_path.trim());
        // The report shows the view as the viewport has drawn it, so it matches the screen.
        let view = if self.state.mode == ViewMode::Slice {
            self.slice_img.clone()
        } else {
            self.view_img.clone()
        };
        let Some(view) = view else {
            self.state.status = "Nothing in the viewport to report yet".into();
            return;
        };
        let notes: Vec<String> = self
            .state
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                format!(
                    "Note {}: {} at ({:.2}, {:.2}, {:.2}) model units",
                    i + 1,
                    n.text,
                    n.at.x,
                    n.at.y,
                    n.at.z
                )
            })
            .collect();
        self.state.status = match write_report(
            &path,
            &view,
            "Measurement report",
            &self.state.measure_lines,
            &notes,
        ) {
            Ok(()) => format!("Saved report {}", path.display()),
            Err(err) => format!("Report failed: {err}"),
        };
    }

    /// Starts a background read when the Load button was pressed, and takes the result of a
    /// finished read. The read itself runs on a worker thread.
    fn update_load(&mut self) {
        if let Some(path) = self.state.open_recent.take() {
            self.open_path(Path::new(&path));
        }
        if self.state.load_requested {
            self.state.load_requested = false;
            if self.loading.is_some() {
                self.state.status = "A load is already running".into();
            } else {
                self.state.status = format!("Loading {} ...", self.state.dicom_path.trim());
                self.loading = Some(PendingLoad::spawn(&self.state.dicom_path));
            }
        }
        let finished = self.loading.as_ref().and_then(PendingLoad::poll);
        let Some(result) = finished else {
            return;
        };
        self.loading = None;
        self.state.status = match result {
            Ok(volume) => {
                let [nx, ny, nz] = volume.dims;
                self.volume_cpu = Arc::new(volume);
                self.volume_gen += 1;
                // A volume opened by hand starts without notes. A session keeps its notes.
                if self.session_mode.is_none() {
                    self.state.volume_notes.clear();
                    self.state.placing_note = false;
                }
                self.state.mode = self.session_mode.take().unwrap_or(ViewMode::Volume);
                // The slice image was drawn from the old volume.
                self.slice_key = None;
                format!("Loaded {nx} x {ny} x {nz} voxels")
            }
            Err(err) => format!("Load failed: {err}"),
        };
    }

    /// Starts an export when Export was pressed, and reports the result when it is written. The
    /// export is drawn at the viewport size times the scale, on a worker thread.
    fn update_export(&mut self) {
        if self.state.export_requested {
            self.state.export_requested = false;
            if self.export.is_some() {
                self.state.status = "An export is already running".into();
            } else {
                let content = ExportContent::for_view(
                    &self.state,
                    &self.volume_cpu,
                    self.cloud.as_ref(),
                    self.cad.as_ref(),
                    self.orbit,
                );
                let scale = self.state.export_scale.max(1);
                let width = self.viewport_px.0 * scale;
                let height = self.viewport_px.1 * scale;
                match start_export(content, width, height, &self.state.export_path) {
                    Ok(handle) => {
                        self.export = Some(handle);
                        self.state.status = format!(
                            "Exporting {width} x {height} to {} ...",
                            self.state.export_path.trim()
                        );
                    }
                    Err(err) => self.state.status = format!("Export failed: {err}"),
                }
            }
        }
        let finished = self.export.as_ref().and_then(ExportHandle::try_result);
        let Some(result) = finished else {
            return;
        };
        self.export = None;
        self.state.status = match result {
            Ok(path) => format!("Saved {}", path.display()),
            Err(err) => format!("Export failed: {err}"),
        };
    }
}

/// The word a session file uses for a view mode.
/// Where F12 saves the window: beside the source, as `<name>.screenshot-N.png`, with the first N
/// that is not taken. With no source, the name is `view` in the current folder.
fn screenshot_path(source: Option<&Path>) -> PathBuf {
    let (dir, stem) = match source {
        Some(p) => (
            p.parent().unwrap_or(Path::new(".")).to_path_buf(),
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "view".into()),
        ),
        None => (PathBuf::from("."), "view".into()),
    };
    let mut n = 1u32;
    loop {
        let candidate = dir.join(format!("{stem}.screenshot-{n}.png"));
        if !candidate.exists() || n == u32::MAX {
            return candidate;
        }
        n += 1;
    }
}

fn mode_name(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Volume => "volume",
        ViewMode::Points => "points",
        ViewMode::Slice => "slice",
        ViewMode::Cad => "cad",
    }
}

fn parse_mode(word: &str) -> Option<ViewMode> {
    Some(match word {
        "volume" => ViewMode::Volume,
        "points" => ViewMode::Points,
        "slice" => ViewMode::Slice,
        "cad" => ViewMode::Cad,
        _ => return None,
    })
}

/// The word a session file uses for a source kind.
fn kind_name(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Volume => "volume",
        SourceKind::Points => "points",
        SourceKind::Cad => "cad",
        SourceKind::Session => "session",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screenshot_takes_the_next_free_number_beside_the_source() {
        let dir = std::env::temp_dir().join("tpt-nova-viz-screenshot-names");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("bracket.obj");
        assert_eq!(
            screenshot_path(Some(&source)),
            dir.join("bracket.obj.screenshot-1.png")
        );
        std::fs::write(dir.join("bracket.obj.screenshot-1.png"), b"x").unwrap();
        std::fs::write(dir.join("bracket.obj.screenshot-2.png"), b"x").unwrap();
        assert_eq!(
            screenshot_path(Some(&source)),
            dir.join("bracket.obj.screenshot-3.png")
        );
    }

    pub(super) fn bracket() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/bracket.obj")
    }

    #[test]
    fn a_minimized_or_empty_window_draws_the_slice_without_panicking() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.slice_img = Some(RgbaImage::new(8, 8));
        let mut canvas = RgbaImage::new(64, 64);
        // A minimized window reports a 0 x 0 viewport: clamp(1, 0) used to panic here.
        viewer.draw_slice(&mut canvas, 0, 0);
        viewer.draw_slice(&mut canvas, 0, 40);
        viewer.draw_slice(&mut canvas, 40, 0);
        assert!(viewer.slice_rect.is_none());
        // An empty slice image draws nothing either.
        viewer.slice_img = Some(RgbaImage::new(0, 0));
        viewer.draw_slice(&mut canvas, 40, 40);
        assert!(viewer.slice_rect.is_none());
    }

    #[test]
    fn moving_the_explode_slider_or_the_pan_draws_the_view_again() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.cad = Some(Arc::new(
            tpt_nova_viz_cad::load_cad(&super::tests::bracket()).unwrap(),
        ));
        viewer.state.mode = ViewMode::Cad;
        viewer.update_viewport(160, 120);
        let first = viewer.view_key.clone();
        viewer.state.explode = 0.5;
        viewer.update_viewport(160, 120);
        assert!(
            viewer.view_key != first,
            "the explode slider redraws the view"
        );
        let second = viewer.view_key.clone();
        viewer.orbit.pan = [0.1, 0.0];
        viewer.update_viewport(160, 120);
        assert!(viewer.view_key != second, "a pan redraws the view");
        let third = viewer.view_key.clone();
        viewer.state.section_on = true;
        viewer.update_viewport(160, 120);
        assert!(
            viewer.view_key != third,
            "turning the section on redraws the view"
        );
    }

    #[test]
    fn a_section_outlines_the_cut_and_only_while_it_is_on() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.cad = Some(Arc::new(
            tpt_nova_viz_cad::load_cad(&super::tests::bracket()).unwrap(),
        ));
        viewer.state.mode = ViewMode::Cad;
        viewer.display_cad();
        assert!(
            viewer.section_lines.is_empty(),
            "no outline with the section off"
        );
        viewer.state.section_on = true;
        viewer.display_cad();
        assert!(!viewer.section_lines.is_empty(), "the cut has an outline");
        viewer.state.section_on = false;
        viewer.display_cad();
        assert!(
            viewer.section_lines.is_empty(),
            "the outline goes with the section"
        );
    }

    #[test]
    fn the_explode_copy_is_reused_until_the_slider_moves_and_a_click_names_a_part() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.cad = Some(Arc::new(
            tpt_nova_viz_cad::load_cad(&super::tests::bracket()).unwrap(),
        ));
        viewer.state.mode = ViewMode::Cad;
        let still = viewer.display_cad().unwrap();
        viewer.state.explode = 0.5;
        let moved = viewer.display_cad().unwrap();
        let again = viewer.display_cad().unwrap();
        assert!(
            !Arc::ptr_eq(&still, &moved),
            "the moved copy differs from the loaded model"
        );
        assert!(
            Arc::ptr_eq(&moved, &again),
            "the moved copy is reused while nothing changes"
        );
        let mut named = false;
        for gy in 0..24 {
            for gx in 0..32 {
                viewer.input.pos = [
                    SIDEBAR_W as f32 + gx as f32 * 5.0 + 2.5,
                    gy as f32 * 5.0 + 2.5,
                ];
                viewer.pick_at_pointer(160, 120, false);
                named |= viewer.state.picked.is_some();
            }
        }
        assert!(named, "a point on the bracket names a part");
    }

    #[test]
    fn shift_click_adds_and_removes_parts_and_a_plain_click_starts_again() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.cad = Some(Arc::new(
            tpt_nova_viz_cad::load_cad(&super::tests::bracket()).unwrap(),
        ));
        viewer.state.mode = ViewMode::Cad;
        // Scan a grid once: note a point on each part and one point on nothing.
        let mut on_part: Vec<([f32; 2], usize)> = Vec::new();
        let mut on_nothing: Option<[f32; 2]> = None;
        for gy in 0..24 {
            for gx in 0..32 {
                let p = [
                    SIDEBAR_W as f32 + gx as f32 * 5.0 + 2.5,
                    gy as f32 * 5.0 + 2.5,
                ];
                viewer.input.pos = p;
                viewer.pick_at_pointer(160, 120, false);
                match viewer.state.picked_nodes.first() {
                    Some(&node) => on_part.push((p, node)),
                    None => on_nothing = on_nothing.or(Some(p)),
                }
            }
        }
        let (pa, na) = on_part[0];
        let (pb, nb) = on_part
            .iter()
            .copied()
            .find(|&(_, n)| n != na)
            .expect("the bracket has two visible parts");
        let empty = on_nothing.expect("the grid has a point off the model");

        let click = |viewer: &mut Viewer, p: [f32; 2], shift: bool| {
            viewer.input.pos = p;
            viewer.pick_at_pointer(160, 120, shift);
        };
        click(&mut viewer, pa, false);
        assert_eq!(viewer.state.picked_nodes, vec![na]);
        click(&mut viewer, pb, true);
        assert_eq!(viewer.state.picked_nodes, vec![na, nb], "shift adds a part");
        click(&mut viewer, pa, true);
        assert_eq!(
            viewer.state.picked_nodes,
            vec![nb],
            "shift on a picked part removes it"
        );
        click(&mut viewer, empty, true);
        assert_eq!(
            viewer.state.picked_nodes,
            vec![nb],
            "shift on nothing keeps the pick"
        );
        click(&mut viewer, empty, false);
        assert!(
            viewer.state.picked_nodes.is_empty(),
            "a plain click on nothing clears"
        );
        assert!(viewer.state.picked.is_none());
    }

    #[test]
    fn a_cad_model_is_drawn_over_the_background() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.cad = Some(Arc::new(
            tpt_nova_viz_cad::load_cad(&super::tests::bracket()).unwrap(),
        ));
        viewer.state.mode = ViewMode::Cad;
        let img = viewer.render_cad_view(160, 120).unwrap();
        let mut background = 0usize;
        for y in 0..img.height {
            for x in 0..img.width {
                if img.get(x, y) == CANVAS_BG {
                    background += 1;
                }
            }
        }
        let total = (img.width * img.height) as usize;
        assert!(background > 0, "the background shows around the model");
        assert!(background < total, "the model covers part of the image");
    }

    #[test]
    fn dragging_in_the_viewport_orbits_and_wheel_zooms() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.state.mode = ViewMode::Cad;
        let start = viewer.orbit;
        viewer.input.pos = [SIDEBAR_W as f32 + 10.0, 10.0];
        viewer.input.pressed = true;
        viewer.input.down = true;
        viewer.update_orbit(200, 100);
        viewer.input.pressed = false;
        viewer.input.pos = [SIDEBAR_W as f32 + 40.0, 10.0];
        viewer.update_orbit(200, 100);
        assert_ne!(viewer.orbit.yaw, start.yaw, "the drag turned the view");

        // A drag that starts on the sidebar does not turn the model.
        viewer.input.down = false;
        viewer.end_frame_input();
        let before = viewer.orbit;
        viewer.input.pos = [10.0, 10.0];
        viewer.input.pressed = true;
        viewer.input.down = true;
        viewer.update_orbit(200, 100);
        viewer.input.pos = [60.0, 10.0];
        viewer.update_orbit(200, 100);
        assert_eq!(viewer.orbit, before);

        viewer.input = Input::default();
        viewer.input.pos = [SIDEBAR_W as f32 + 10.0, 10.0];
        viewer.input.scroll = 2.0;
        viewer.update_orbit(200, 100);
        assert!(viewer.orbit.zoom < 1.0, "scrolling up zooms in");
    }

    #[test]
    fn a_session_restores_the_view_and_its_source() {
        let dir = std::env::temp_dir().join("tpt-nova-viz-app-session");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("session-source.obj");
        std::fs::copy(bracket(), &source).unwrap();

        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.open_path(&source);
        assert!(viewer.cad_requested);
        viewer.state.mode = ViewMode::Cad;
        viewer.orbit = Orbit {
            yaw: 0.25,
            pitch: -0.4,
            zoom: 1.5,
            pan: [0.1, -0.2],
        };
        viewer.save_session();
        let saved = dir.join("session-source.obj.nviz.json");
        assert!(saved.exists(), "{}", viewer.state.status);

        let mut again = Viewer::new(phantom().unwrap());
        again.open_path(&saved);
        assert_eq!(again.orbit.yaw, 0.25);
        assert_eq!(again.orbit.zoom, 1.5);
        assert_eq!(again.session_mode, Some(ViewMode::Cad));
        assert!(again.cad_requested);
        assert!(again.cad_path.ends_with("session-source.obj"));
    }

    #[test]
    fn a_session_cannot_name_another_session() {
        let dir = std::env::temp_dir().join("tpt-nova-viz-app-session");
        std::fs::create_dir_all(&dir).unwrap();
        let looping = dir.join("looping.nviz.json");
        let session = Session {
            version: SESSION_VERSION,
            source: looping.display().to_string(),
            kind: "cad".into(),
            mode: "cad".into(),
            window: 1.0,
            level: 0.5,
            point_size: 1.5,
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            measurements: Vec::new(),
            notes: Vec::new(),
            cloud_notes: Vec::new(),
            volume_notes: Vec::new(),
            transfer: None,
        };
        write_session(&looping, &session).unwrap();
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.open_path(&looping);
        assert!(
            viewer.state.status.contains("cannot be opened"),
            "{}",
            viewer.state.status
        );
        assert!(!viewer.cad_requested);
    }

    #[test]
    fn letters_switch_the_view_unless_a_field_has_focus() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.on_key(KeyCode::P);
        assert_eq!(viewer.state.mode, ViewMode::Points);
        viewer.on_key(KeyCode::S);
        assert_eq!(viewer.state.mode, ViewMode::Slice);
        viewer.ui_state = {
            let mut st = UiState::default();
            let mut img = RgbaImage::new(SIDEBAR_W, 64);
            let click = Input {
                pos: [10.0, 8.0],
                pressed: true,
                down: true,
                ..Default::default()
            };
            let mut text = String::new();
            Ui::new(&mut img, click, &mut st, [0, 0], 100).text_field("path", &mut text);
            st
        };
        viewer.on_key(KeyCode::V);
        assert_eq!(
            viewer.state.mode,
            ViewMode::Slice,
            "typing goes to the field"
        );
    }

    #[test]
    fn undo_and_redo_keys_follow_the_control_modifier() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.on_key(KeyCode::Z);
        assert!(!viewer.state.undo_requested, "Z alone does nothing");
        viewer.modifiers = ModifiersState::new(false, true, false, false);
        viewer.on_key(KeyCode::Z);
        assert!(viewer.state.undo_requested);
        viewer.modifiers = ModifiersState::new(true, true, false, false);
        viewer.on_key(KeyCode::Z);
        assert!(viewer.state.redo_requested, "Ctrl+Shift+Z redoes");
    }

    #[test]
    fn a_slice_click_maps_to_the_normalised_position_in_the_image() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.state.mode = ViewMode::Slice;
        viewer.slice_rect = Some([220, 0, 100, 50]);
        viewer.input.pos = [270.0, 25.0];
        viewer.input.pressed = true;
        viewer.slice_pointer();
        assert_eq!(viewer.state.slice_click, Some([0.5, 0.5]));
    }
}

/// The window's DPI scale factor, or 1 when the platform reports none usable.
fn window_scale(window: &Window) -> f32 {
    let s = window.scale_factor() as f32;
    if s.is_finite() && s > 0.0 {
        s
    } else {
        1.0
    }
}

/// A window size in logical pixels: the physical size divided by the scale, rounded down and at
/// least one.
fn logical_size(physical: u32, scale: f32) -> u32 {
    ((physical as f32 / scale).floor() as u32).max(1)
}

/// A pointer position in logical pixels, from the physical position the window reports.
fn logical_pos(physical: [f32; 2], scale: f32) -> [f32; 2] {
    [physical[0] / scale, physical[1] / scale]
}

/// Scales a logical frame up to `pw` by `ph` physical pixels. Each physical pixel takes the colour
/// of the logical pixel under it, so a scale of 2 repeats every pixel as a 2 by 2 block. A frame
/// already at the physical size is returned unchanged.
fn to_physical(canvas: RgbaImage, pw: u32, ph: u32) -> RgbaImage {
    if canvas.width == pw && canvas.height == ph {
        return canvas;
    }
    let mut out = RgbaImage::new(pw, ph);
    let (sw, sh) = (u64::from(canvas.width), u64::from(canvas.height));
    for y in 0..ph {
        let sy = (u64::from(y) * sh / u64::from(ph)) as usize;
        for x in 0..pw {
            let sx = (u64::from(x) * sw / u64::from(pw)) as usize;
            let src = (sy * canvas.width as usize + sx) * 4;
            let dst = (y as usize * pw as usize + x as usize) * 4;
            out.pixels[dst..dst + 4].copy_from_slice(&canvas.pixels[src..src + 4]);
        }
    }
    out
}

#[cfg(test)]
mod hidpi_tests {
    use super::*;

    #[test]
    fn a_pointer_and_a_window_size_are_in_logical_pixels() {
        assert_eq!(logical_pos([300.0, 200.0], 2.0), [150.0, 100.0]);
        assert_eq!(logical_size(1536, 1.5), 1024);
        assert_eq!(logical_size(1537, 1.5), 1024, "the size rounds down");
        assert_eq!(logical_size(0, 2.0), 1, "never less than one pixel");
        assert_eq!(
            logical_pos([7.0, 3.0], 1.0),
            [7.0, 3.0],
            "100 per cent is unchanged"
        );
    }

    #[test]
    fn each_logical_pixel_is_repeated_when_the_frame_is_scaled_up() {
        let mut logical = RgbaImage::new(2, 2);
        logical.set(0, 0, [255, 0, 0, 255]);
        logical.set(1, 0, [0, 255, 0, 255]);
        logical.set(0, 1, [0, 0, 255, 255]);
        logical.set(1, 1, [9, 9, 9, 255]);
        let physical = to_physical(logical, 4, 4);
        assert_eq!((physical.width, physical.height), (4, 4));
        assert_eq!(physical.get(0, 0), [255, 0, 0, 255]);
        assert_eq!(physical.get(1, 1), [255, 0, 0, 255]);
        assert_eq!(physical.get(2, 0), [0, 255, 0, 255]);
        assert_eq!(physical.get(3, 3), [9, 9, 9, 255]);
    }

    #[test]
    fn a_fractional_scale_maps_every_physical_pixel_inside_the_frame() {
        let mut logical = RgbaImage::new(2, 2);
        logical.set(1, 1, [1, 2, 3, 255]);
        let physical = to_physical(logical, 5, 3);
        assert_eq!((physical.width, physical.height), (5, 3));
        // The bottom right physical pixel falls in the bottom right logical pixel.
        assert_eq!(physical.get(4, 2), [1, 2, 3, 255]);
        assert_eq!(physical.get(0, 0), [0, 0, 0, 0]);
    }

    #[test]
    fn a_frame_already_at_the_window_size_is_kept_as_it_is() {
        let mut logical = RgbaImage::new(3, 2);
        logical.set(2, 1, [5, 6, 7, 8]);
        let same = to_physical(logical, 3, 2);
        assert_eq!(same.get(2, 1), [5, 6, 7, 8]);
    }
}

#[cfg(test)]
mod notes_tests {
    use super::*;

    #[test]
    fn a_cloud_note_is_on_the_drawn_point_nearest_the_pointer_in_cloud_coordinates() {
        // A cloud centred on (100, 100, 100). Its scene points are relative to that centre.
        let bounds = Aabb::from_points([
            DVec3::new(99.0, 99.0, 99.0),
            DVec3::new(101.0, 101.0, 101.0),
        ]);
        let center = bounds.center();
        let view = camera_for_bounds(&bounds, 200, 200);
        let target = DVec3::new(0.5, 0.25, 0.0);
        let point = |position| ScenePoint {
            position,
            color: [255, 255, 255, 255],
            size: 2.0,
        };
        let points = [point(target), point(DVec3::new(-0.9, 0.0, 0.0))];
        let px = project_view(&view, 200, 200, target).expect("the point is in front of the eye");
        let at = nearest_drawn_point(&points, &view, center, 200, 200, px[0], px[1])
            .expect("a point under the pointer");
        assert!((at - (target + center)).length() < 1e-9, "got {at:?}");
        let away =
            nearest_drawn_point(&points, &view, center, 200, 200, px[0] + 60.0, px[1] + 60.0);
        assert!(
            away.is_none(),
            "no point within {CLOUD_PICK_PX} px is no note"
        );
    }

    #[test]
    fn a_note_is_placed_on_the_part_under_the_pointer_and_drawn_there() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.cad = Some(Arc::new(
            tpt_nova_viz_cad::load_cad(&super::tests::bracket()).unwrap(),
        ));
        viewer.state.mode = ViewMode::Cad;
        let model = viewer.display_cad().unwrap();
        let mut spot = None;
        'scan: for gy in 0..24 {
            for gx in 0..32 {
                let (x, y) = (f64::from(gx) * 5.0 + 2.5, f64::from(gy) * 5.0 + 2.5);
                if pick_point(&model, viewer.orbit, 160, 120, x, y).is_some() {
                    spot = Some((x, y));
                    break 'scan;
                }
            }
        }
        let (x, y) = spot.expect("the bracket is visible");
        viewer.input.pos = [SIDEBAR_W as f32 + x as f32, y as f32];
        viewer.state.placing_note = true;
        viewer.state.note_text = "thin wall".into();
        viewer.place_note_at_pointer(160, 120);
        assert_eq!(viewer.state.notes.len(), 1);
        assert_eq!(viewer.state.notes[0].text, "thin wall");
        assert!(!viewer.state.placing_note, "one click places one note");

        // The note's marker is drawn where the note sits, and the note projects back to the click.
        let at = project_point(&model, viewer.orbit, 160, 120, viewer.state.notes[0].at).unwrap();
        assert!((at[0] - x as f32).abs() < 1.0 && (at[1] - y as f32).abs() < 1.0);
        let img = viewer.render_cad_view(160, 120).unwrap();
        assert_eq!(
            img.get(at[0].round() as u32, at[1].round() as u32),
            [255, 190, 60, 255]
        );
    }

    #[test]
    fn a_note_is_not_placed_while_the_parts_are_exploded() {
        let mut viewer = Viewer::new(phantom().unwrap());
        viewer.cad = Some(Arc::new(
            tpt_nova_viz_cad::load_cad(&super::tests::bracket()).unwrap(),
        ));
        viewer.state.mode = ViewMode::Cad;
        viewer.state.explode = 0.5;
        viewer.state.placing_note = true;
        viewer.input.pos = [SIDEBAR_W as f32 + 80.0, 60.0];
        viewer.place_note_at_pointer(160, 120);
        assert!(viewer.state.notes.is_empty());
        assert!(
            viewer.state.placing_note,
            "placing stays on until a note can be placed"
        );
    }
}

#[cfg(test)]
mod menu_tests {
    use super::*;

    #[test]
    fn the_menu_bar_lays_out_the_modes_side_by_side_inside_the_bar() {
        let items = menu_layout();
        assert_eq!(items.len(), MENU_MODES.len());
        for pair in items.windows(2) {
            assert!(pair[0].2 + pair[0].3 < pair[1].2, "buttons do not overlap");
        }
        let last = items.last().unwrap();
        assert!(
            last.2 + last.3 < 1024,
            "the four modes fit a 1024 pixel window"
        );
    }

    #[test]
    fn a_click_on_a_mode_button_switches_the_mode() {
        let mut viewer = Viewer::new(phantom().unwrap());
        assert_eq!(viewer.state.mode, ViewMode::Volume);
        let (_, mode, x, width) = menu_layout()[1];
        assert_eq!(mode, ViewMode::Points);
        // The pointer is in body coordinates: a point in the bar is above the body, at a
        // negative y.
        viewer.input.pos = [(x + width / 2) as f32, -(MENU_H as f32) / 2.0];
        let mut canvas = RgbaImage::new(1024, MENU_H);
        // A choice switches on release, after the press that starts it.
        viewer.input.pressed = true;
        viewer.input.down = true;
        viewer.draw_menu(&mut canvas, 1024);
        viewer.input.pressed = false;
        viewer.input.down = false;
        viewer.input.released = true;
        viewer.draw_menu(&mut canvas, 1024);
        assert_eq!(viewer.state.mode, ViewMode::Points);
    }
}
