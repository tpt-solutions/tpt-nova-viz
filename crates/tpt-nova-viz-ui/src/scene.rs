// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the viewer shows: a demo point grid, a synthetic volume, their cameras, and the state
//! the controls change.
use std::ops::RangeInclusive;
use tpt_nova_viz_core::{Aabb, DVec3, ViewParams, VizResult};
use tpt_nova_viz_pointcloud::{LodSettings, Octree};
use tpt_nova_viz_soft::{Scene, ScenePoint};
use tpt_nova_viz_volume::{
    lookup_table, window_level, Axis, RayCamera, RenderOptions, TransferFunction, Volume,
};

/// Most points drawn from a point cloud in one frame. Nodes beyond this are skipped.
pub const CLOUD_POINT_BUDGET: usize = 2_000_000;

/// Point sizes the slider allows, in pixels.
pub const POINT_SIZE_RANGE: RangeInclusive<f32> = 1.0..=12.0;

/// Window width the slider allows, in window-normalised units.
pub const WINDOW_RANGE: RangeInclusive<f32> = 0.05..=2.0;

/// Window centre the slider allows, in window-normalised units.
pub const LEVEL_RANGE: RangeInclusive<f32> = 0.0..=1.0;

/// Largest export size, as a multiple of the viewport size.
pub const EXPORT_SCALE_MAX: u32 = 4;

/// Points along each side of the demo grid.
pub const GRID_SIDE: usize = 24;

/// Voxels along each side of the synthetic volume.
pub const VOLUME_SIDE: usize = 64;

const GRID_SPACING: f64 = 0.2;
const BACKGROUND: [u8; 4] = [18, 18, 24, 255];

/// Which content the viewport shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// The coloured point grid, or a loaded point cloud.
    Points,
    /// The synthetic volume, direct volume rendered.
    #[default]
    Volume,
    /// One slice of the volume, with measurements made by clicking two points on it.
    Slice,
    /// A CAD model, drawn with the CPU renderer. Drag to orbit, wheel to zoom.
    Cad,
}

/// What the point view drew last frame, for the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloudStats {
    /// Points in the chosen nodes that were drawn.
    pub drawn: usize,
    /// Points in the whole cloud.
    pub total: usize,
    /// Octree nodes selected for the view.
    pub nodes: usize,
}

/// A note on the CAD model: text pinned to a point of the loaded model, in its own coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub text: String,
    pub at: DVec3,
}

/// Text for a note from what was typed: trimmed, at most `MAX_NOTE_CHARS` characters, and
/// "Note" when nothing is left.
pub fn note_text(typed: &str) -> String {
    let t = typed.trim();
    if t.is_empty() {
        "Note".to_owned()
    } else {
        t.chars().take(crate::session::MAX_NOTE_CHARS).collect()
    }
}

/// Values the controls write. Nothing else in the viewer holds state.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewerState {
    pub mode: ViewMode,
    /// Size of each demo point in pixels.
    pub point_size: f32,
    /// Window width for the volume, in window-normalised units.
    pub window: f32,
    /// Window centre for the volume, in window-normalised units.
    pub level: f32,
    /// Folder of DICOM slices to load into the viewer.
    pub dicom_path: String,
    /// Set by the Load button; the frame loop does the load and clears it.
    pub load_requested: bool,
    /// Set by the Browse button; the frame loop opens a folder dialog and clears it.
    pub browse_requested: bool,
    /// Dimensions of the volume on screen, filled in by the frame loop for the status bar.
    pub volume_dims: Option<[usize; 3]>,
    /// Voxel size of the volume on screen, in metres.
    pub volume_spacing_m: Option<[f64; 3]>,
    /// Whether the keyboard shortcut overlay is open.
    pub show_shortcuts: bool,
    /// Result of the last load or export, or why it failed.
    pub status: String,
    /// Whether the volume view is drawn on the GPU. Only meaningful when `gpu_available` is set.
    pub use_gpu: bool,
    /// Whether a Vulkan device opened for the volume view. Set by the viewer at start-up.
    pub gpu_available: bool,
    /// File the viewport is saved to. The extension picks PNG or JPEG.
    pub export_path: String,
    /// Export size as a multiple of the viewport size, `1..=EXPORT_SCALE_MAX`.
    pub export_scale: u32,
    /// Set by the Export button; the frame loop does the export and clears it.
    pub export_requested: bool,
    /// Colour and opacity of the volume, over normalised values `0..=1`.
    pub transfer: TransferFunction,
    /// How far the CAD parts move apart from the centre, `0..=1`. Zero draws the model as loaded.
    pub explode: f32,
    /// Name of the CAD part last clicked, or None when the click found no part.
    pub picked: Option<String>,
    /// Indices of the nodes picked, in the order picked. Indices, not names, so parts that
    /// share a name are told apart. Shift-click adds or removes a part.
    pub picked_nodes: Vec<usize>,
    /// Hides every part except the picked parts and the parts under them.
    pub isolate: bool,
    /// Notes on the CAD model, oldest first.
    pub notes: Vec<Note>,
    /// Notes on the point cloud, oldest first, in the cloud's own coordinates.
    pub cloud_notes: Vec<Note>,
    /// Notes on the volume, oldest first, in the unit cube the volume camera frames.
    pub volume_notes: Vec<Note>,
    /// Whether the next click on the CAD model places a note.
    pub placing_note: bool,
    /// Text of the next note placed.
    pub note_text: String,
    /// Whether the CAD model is cut by a plane.
    pub section_on: bool,
    /// Axis the cut plane is normal to: 0 is X, 1 is Y, 2 is Z.
    pub section_axis: usize,
    /// Where the plane sits across the model's bounds, `0..=1`.
    pub section_pos: f32,
    /// Keeps the side of the plane facing away from the axis direction.
    pub section_flip: bool,
    /// Axis the slice view cuts along.
    pub slice_axis: Axis,
    /// Slice number along `slice_axis`, clamped by the frame loop to the volume.
    pub slice_index: usize,
    /// Number of slices along `slice_axis`, set by the frame loop for the slider.
    pub slice_count: usize,
    /// Size of the slice image in pixels, set by the frame loop.
    pub slice_px: Option<[usize; 2]>,
    /// A click on the slice image, as `0..=1` across its width and height, from the last frame.
    pub slice_click: Option<[f32; 2]>,
    /// Set by a right click on the slice; drops the points placed so far.
    pub measure_cancel: bool,
    /// Set by Undo or Ctrl+Z; the frame loop removes the last measurement.
    pub undo_requested: bool,
    /// Set by Redo or Ctrl+Y; the frame loop restores the last undone measurement.
    pub redo_requested: bool,
    /// Points placed for the measurement in progress (0 or 1).
    pub pending_points: usize,
    /// Completed measurements, one line each, for the panel.
    pub measure_lines: Vec<String>,
    /// File the measurement report is written to. The extension must be `.pdf`.
    pub report_path: String,
    /// Set by the Save report button; the frame loop writes the report and clears it.
    pub report_requested: bool,
    /// Point cloud file to load in the point view.
    pub cloud_path: String,
    /// Set by the Load button for a point cloud; the frame loop starts the read and clears it.
    pub cloud_requested: bool,
    /// Set by the Browse button for a point cloud; the frame loop opens the dialog and clears it.
    pub cloud_browse_requested: bool,
    /// What the point view drew last frame, when a point cloud is shown.
    pub cloud_stats: Option<CloudStats>,
    /// Recently opened sources, newest first, shown in the sidebar.
    pub recent: Vec<String>,
    /// Set when a recent entry is clicked; the viewer opens it on the next frame.
    pub open_recent: Option<String>,
}

impl Default for ViewerState {
    fn default() -> Self {
        Self {
            mode: ViewMode::default(),
            point_size: 4.0,
            window: 1.0,
            level: 0.5,
            dicom_path: String::new(),
            load_requested: false,
            browse_requested: false,
            volume_dims: None,
            volume_spacing_m: None,
            show_shortcuts: false,
            status: String::new(),
            use_gpu: false,
            gpu_available: false,
            export_path: "tpt-nova-viz.png".to_owned(),
            export_scale: 2,
            export_requested: false,
            transfer: TransferFunction::default(),
            explode: 0.0,
            picked: None,
            section_on: false,
            section_axis: 0,
            section_pos: 0.5,
            section_flip: false,
            picked_nodes: Vec::new(),
            isolate: false,
            notes: Vec::new(),
            cloud_notes: Vec::new(),
            volume_notes: Vec::new(),
            placing_note: false,
            note_text: "Note".into(),
            slice_axis: Axis::Axial,
            slice_index: 32,
            slice_count: 0,
            slice_px: None,
            slice_click: None,
            measure_cancel: false,
            undo_requested: false,
            redo_requested: false,
            pending_points: 0,
            measure_lines: Vec::new(),
            report_path: "tpt-nova-viz-report.pdf".to_owned(),
            report_requested: false,
            cloud_path: String::new(),
            cloud_requested: false,
            cloud_browse_requested: false,
            cloud_stats: None,
            recent: Vec::new(),
            open_recent: None,
        }
    }
}

impl ViewerState {
    /// Sets the point size, clamped to [`POINT_SIZE_RANGE`].
    pub fn set_point_size(&mut self, size: f32) {
        self.point_size = size.clamp(*POINT_SIZE_RANGE.start(), *POINT_SIZE_RANGE.end());
    }
}

/// Gives the newest note in `notes` the text that was typed. Returns false when there is no note.
pub fn rename_last(notes: &mut [Note], typed: &str) -> bool {
    match notes.last_mut() {
        Some(last) => {
            last.text = note_text(typed);
            true
        }
        None => false,
    }
}

/// A flat `GRID_SIDE` by `GRID_SIDE` grid of coloured points centred on the origin, every point
/// drawn at `point_size` pixels.
pub fn demo_scene(point_size: f32) -> Scene {
    let half = (GRID_SIDE - 1) as f64 / 2.0;
    let steps = (GRID_SIDE - 1) as f32;
    let mut points = Vec::with_capacity(GRID_SIDE * GRID_SIDE);
    for i in 0..GRID_SIDE {
        for j in 0..GRID_SIDE {
            let position = DVec3::new(
                (i as f64 - half) * GRID_SPACING,
                (j as f64 - half) * GRID_SPACING,
                0.0,
            );
            let color = [
                (i as f32 / steps * 255.0) as u8,
                (j as f32 / steps * 255.0) as u8,
                180,
                255,
            ];
            points.push(ScenePoint {
                position,
                color,
                size: point_size,
            });
        }
    }
    Scene {
        background: BACKGROUND,
        points,
        ..Default::default()
    }
}

/// Number of slices along `axis` for a volume of `dims`.
pub fn slice_count(dims: [usize; 3], axis: Axis) -> usize {
    match axis {
        Axis::Axial => dims[2],
        Axis::Coronal => dims[1],
        Axis::Sagittal => dims[0],
    }
}

/// The world point under a click on a slice image, in metres. `norm` is the click across the
/// image as `0..=1`, from its top-left corner. Image rows run top-down and the volume's vertical
/// axis runs up, as in `tpt_nova_viz_volume::render_slice`. Voxel centres are used.
pub fn slice_point_world(
    norm: [f32; 2],
    axis: Axis,
    index: usize,
    dims: [usize; 3],
    spacing: DVec3,
) -> DVec3 {
    let (w, h, fixed) = match axis {
        Axis::Axial => (dims[0], dims[1], index),
        Axis::Coronal => (dims[0], dims[2], index),
        Axis::Sagittal => (dims[1], dims[2], index),
    };
    let col = ((norm[0].clamp(0.0, 1.0) * w as f32) as usize).min(w.saturating_sub(1));
    let row = ((norm[1].clamp(0.0, 1.0) * h as f32) as usize).min(h.saturating_sub(1));
    // Row 0 is the top of the image, which is the highest coordinate on the vertical axis.
    let v = h.saturating_sub(1) - row;
    let voxel = match axis {
        Axis::Axial => DVec3::new(col as f64, v as f64, fixed as f64),
        Axis::Coronal => DVec3::new(col as f64, fixed as f64, v as f64),
        Axis::Sagittal => DVec3::new(fixed as f64, col as f64, v as f64),
    };
    (voxel + DVec3::splat(0.5)) * spacing
}

/// Points of a point cloud for one frame, chosen by level of detail for `view`. Stops adding
/// nodes once `budget` points are in the scene.
pub fn cloud_scene(
    octree: &Octree,
    view: &ViewParams,
    origin: DVec3,
    point_size: f32,
    budget: usize,
) -> (Scene, CloudStats) {
    let selections = octree.select(view, LodSettings::default());
    let mut points = Vec::new();
    for sel in &selections {
        for p in octree.node_points(sel.node) {
            if points.len() >= budget {
                break;
            }
            points.push(ScenePoint {
                // Drawn relative to `origin`, so file coordinates far from zero keep precision.
                position: p.position - origin,
                color: [p.rgb[0], p.rgb[1], p.rgb[2], 255],
                size: point_size,
            });
        }
    }
    let stats = CloudStats {
        drawn: points.len(),
        total: octree.points().len(),
        nodes: selections.len(),
    };
    let scene = Scene {
        background: BACKGROUND,
        points,
        ..Default::default()
    };
    (scene, stats)
}

/// A perspective camera that frames `bounds` from the front, for a viewport of the given size.
pub fn camera_for_bounds(bounds: &Aabb, width: u32, height: u32) -> ViewParams {
    let center = bounds.center();
    let radius = (bounds.diagonal() * 0.5).max(1e-6);
    let fov_y = 45f64.to_radians();
    let eye = center + DVec3::new(0.0, 0.0, radius / (fov_y * 0.5).sin() * 1.1);
    let aspect = f64::from(width.max(1)) / f64::from(height.max(1));
    let proj =
        tpt_nova_viz_core::compat::perspective_rh_gl(fov_y, aspect, radius * 0.01, radius * 100.0);
    let view = tpt_nova_viz_core::compat::look_at_rh(eye, center, DVec3::Y);
    ViewParams {
        eye,
        view_proj: proj * view,
        fov_y,
        viewport_height_px: height.max(1) as f32,
    }
}

/// A perspective camera in front of the grid, looking at the origin, for a viewport of the
/// given size in pixels.
pub fn camera(width: u32, height: u32) -> ViewParams {
    let eye = DVec3::new(0.0, 0.0, 6.0);
    let fov_y = 45f64.to_radians();
    let aspect = f64::from(width.max(1)) / f64::from(height.max(1));
    let proj = tpt_nova_viz_core::compat::perspective_rh_gl(fov_y, aspect, 0.1, 100.0);
    let view = tpt_nova_viz_core::compat::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
    ViewParams {
        eye,
        view_proj: proj * view,
        fov_y,
        viewport_height_px: height.max(1) as f32,
    }
}

/// A synthetic `VOLUME_SIDE`³ phantom with a bright core inside a shell, in a unit cube. It
/// stands in for a CT series, which is not in the repository.
pub fn phantom() -> VizResult<Volume> {
    let n = VOLUME_SIDE;
    let spacing = 1.0 / n as f64;
    let mut data = Vec::with_capacity(n * n * n);
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let p = DVec3::new(x as f64, y as f64, z as f64) * spacing - DVec3::splat(0.5);
                let r = p.length();
                // Shell between radii 0.28 and 0.36 at 0.5, core below 0.18 at 0.9.
                let shell: f32 = if (0.28..=0.36).contains(&r) { 0.5 } else { 0.0 };
                let core: f32 = if r < 0.18 { 0.9 } else { 0.0 };
                data.push(shell.max(core));
            }
        }
    }
    Volume::new([n, n, n], DVec3::splat(spacing), data)
}

/// Maps the values of `volume` linearly onto `0..=1`, so the window and level controls work for
/// any scale. Raw values such as Hounsfield units would otherwise clip. A constant volume maps
/// to zero.
pub fn normalise(volume: &Volume) -> VizResult<Volume> {
    let (lo, hi) = volume.min_max();
    let range = hi - lo;
    let data = volume
        .data
        .iter()
        .map(|&v| if range > 0.0 { (v - lo) / range } else { 0.0 })
        .collect();
    Volume::new(volume.dims, volume.spacing, data)
}

/// The voxel size the volume is sampled with on screen. The volume camera frames a unit cube, so
/// the physical spacing is scaled until the longest side of the volume is one unit. The volume's
/// own spacing stays in metres, which measurements use. A volume with no extent keeps its spacing.
pub fn render_spacing(volume: &Volume) -> DVec3 {
    let extent = DVec3::new(
        volume.dims[0] as f64,
        volume.dims[1] as f64,
        volume.dims[2] as f64,
    ) * volume.spacing;
    let longest = extent.max_element();
    if longest.is_finite() && longest > 0.0 {
        volume.spacing / longest
    } else {
        volume.spacing
    }
}

/// The volume camera: outside the unit cube, looking at its centre.
pub fn volume_camera() -> RayCamera {
    RayCamera {
        eye: DVec3::new(0.5, 0.5, 2.2),
        target: DVec3::splat(0.5),
        up: DVec3::Y,
        fov_y: 45f64.to_radians(),
    }
}

/// The camera's right, up and forward axes, and the tangent of half its field of view, as the
/// raycaster builds them.
fn camera_axes(camera: &RayCamera) -> (DVec3, DVec3, DVec3, f64) {
    let forward = (camera.target - camera.eye).normalize();
    let right = forward.cross(camera.up).normalize();
    let up = right.cross(forward);
    (forward, right, up, (camera.fov_y * 0.5).tan())
}

/// The pixel where the volume camera draws `p`, counted from the top left corner of a `width` by
/// `height` viewport. None when `p` is behind the eye.
pub fn project_volume(camera: &RayCamera, width: u32, height: u32, p: DVec3) -> Option<[f32; 2]> {
    let (forward, right, up, tan_half) = camera_axes(camera);
    let rel = p - camera.eye;
    let depth = rel.dot(forward);
    if depth <= 0.0 {
        return None;
    }
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let aspect = w / h;
    let u = rel.dot(right) / (depth * tan_half * aspect);
    let v = rel.dot(up) / (depth * tan_half);
    Some([((u + 1.0) * 0.5 * w) as f32, ((1.0 - v) * 0.5 * h) as f32])
}

/// The first point along the ray through the pixel `(x, y)` where the volume is opaque enough to
/// see: the nearest voxel's opacity, after window, level and transfer function, is at least a half.
/// `spacing` is the voxel size the volume is drawn with. None when the ray misses the volume.
#[allow(clippy::too_many_arguments)]
pub fn volume_pick(
    volume: &Volume,
    spacing: DVec3,
    tf: &TransferFunction,
    window: f32,
    level: f32,
    camera: &RayCamera,
    (width, height): (u32, u32),
    (x, y): (f64, f64),
) -> Option<DVec3> {
    let (forward, right, up, tan_half) = camera_axes(camera);
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let u = x / w * 2.0 - 1.0;
    let v = 1.0 - y / h * 2.0;
    let dir = (forward + right * (u * tan_half * w / h) + up * (v * tan_half)).normalize();
    let lut = lookup_table(tf);
    let last = (lut.len() - 1) as f32;
    const STEP: f64 = 1.0 / 512.0;
    const FAR: f64 = 4.0;
    let steps = (FAR / STEP) as usize;
    for i in 0..steps {
        let p = camera.eye + dir * (i as f64 * STEP);
        let cell = (p / spacing).floor();
        if cell.min_element() < 0.0 {
            continue;
        }
        let [ci, cj, ck] = [cell.x as usize, cell.y as usize, cell.z as usize];
        if ci >= volume.dims[0] || cj >= volume.dims[1] || ck >= volume.dims[2] {
            continue;
        }
        let t = window_level(volume.get(ci, cj, ck), window, level);
        let index = (t.clamp(0.0, 1.0) * last).round() as usize;
        if lut[index][3] >= 0.5 {
            return Some(p);
        }
    }
    None
}

/// Render settings for the volume, from the window and level controls.
pub fn volume_options(state: &ViewerState) -> RenderOptions {
    RenderOptions {
        step: 1.0 / 128.0,
        window: state.window,
        level: state.level,
        clip: None,
        density: 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tpt_nova_viz_soft::SoftRenderer;

    #[test]
    fn note_text_is_trimmed_capped_and_never_empty() {
        assert_eq!(note_text("  thin wall  "), "thin wall");
        assert_eq!(note_text("   "), "Note");
        let long = "x".repeat(crate::session::MAX_NOTE_CHARS + 50);
        assert_eq!(
            note_text(&long).chars().count(),
            crate::session::MAX_NOTE_CHARS
        );
    }

    #[test]
    fn a_volume_note_is_where_the_ray_meets_the_material_and_projects_back_to_the_pixel() {
        // A solid block of full-value voxels fills the unit cube, so every ray through the middle
        // of the view meets it.
        let n = 16usize;
        let spacing = DVec3::splat(1.0 / n as f64);
        let volume = Volume::new([n, n, n], spacing, vec![1.0; n * n * n]).unwrap();
        let tf = TransferFunction::default();
        let camera = volume_camera();
        let (w, h) = (200u32, 160u32);
        let hit = volume_pick(
            &volume,
            spacing,
            &tf,
            1.0,
            0.5,
            &camera,
            (w, h),
            (100.0, 80.0),
        )
        .expect("the block is under the pointer");
        assert!(
            hit.min_element() >= 0.0 && hit.max_element() <= 1.0 + 1e-9,
            "the hit is in the unit cube: {hit:?}"
        );
        let px = project_volume(&camera, w, h, hit).expect("the hit is in front of the eye");
        assert!(
            (px[0] - 100.0).abs() <= 1.0 && (px[1] - 80.0).abs() <= 1.0,
            "projects back to the pixel: {px:?}"
        );
        let empty = Volume::new([n, n, n], spacing, vec![0.0; n * n * n]).unwrap();
        assert!(
            volume_pick(
                &empty,
                spacing,
                &tf,
                1.0,
                0.5,
                &camera,
                (w, h),
                (100.0, 80.0)
            )
            .is_none(),
            "a clear volume has nothing to hit"
        );
    }

    #[test]
    fn renaming_the_last_note_changes_only_that_note() {
        let mut notes: Vec<Note> = Vec::new();
        assert!(!rename_last(&mut notes, "x"), "no note to rename");
        notes.push(Note {
            text: "first".into(),
            at: DVec3::ZERO,
        });
        notes.push(Note {
            text: "second".into(),
            at: DVec3::ZERO,
        });
        assert!(rename_last(&mut notes, "  renamed "));
        assert_eq!(notes[0].text, "first");
        assert_eq!(notes[1].text, "renamed");
        assert_eq!(notes[1].at, DVec3::ZERO, "position is kept");
    }

    #[test]
    fn slice_clicks_map_to_voxel_centres_with_the_image_flipped() {
        let spacing = DVec3::new(0.001, 0.002, 0.003);
        let dims = [4, 3, 2];
        // Top-left of an axial slice is column 0, the highest row of y.
        let top_left = slice_point_world([0.0, 0.0], Axis::Axial, 1, dims, spacing);
        assert!((top_left - DVec3::new(0.5, 2.5, 1.5) * spacing).length() < 1e-12);
        // Bottom-right is column 3, row 0 of y.
        let bottom_right = slice_point_world([0.99, 0.99], Axis::Axial, 1, dims, spacing);
        assert!((bottom_right - DVec3::new(3.5, 0.5, 1.5) * spacing).length() < 1e-12);
    }

    #[test]
    fn slice_count_follows_the_axis() {
        let dims = [4, 5, 6];
        assert_eq!(slice_count(dims, Axis::Axial), 6);
        assert_eq!(slice_count(dims, Axis::Coronal), 5);
        assert_eq!(slice_count(dims, Axis::Sagittal), 4);
    }

    #[test]
    fn point_size_is_clamped_to_the_slider_range() {
        let mut state = ViewerState::default();
        state.set_point_size(100.0);
        assert_eq!(state.point_size, *POINT_SIZE_RANGE.end());
        state.set_point_size(-3.0);
        assert_eq!(state.point_size, *POINT_SIZE_RANGE.start());
    }

    #[test]
    fn viewer_opens_on_the_volume() {
        assert_eq!(ViewerState::default().mode, ViewMode::Volume);
    }

    #[test]
    fn every_demo_point_takes_the_slider_size() {
        let scene = demo_scene(5.0);
        assert_eq!(scene.points.len(), GRID_SIDE * GRID_SIDE);
        assert!(scene.points.iter().all(|p| p.size == 5.0));
    }

    #[test]
    fn demo_grid_fits_the_camera_view() {
        // Corners of the grid must project inside the clip volume for a square viewport.
        let view = camera(64, 64);
        let scene = demo_scene(1.0);
        for p in scene.points.iter().filter(|p| {
            let edge = (GRID_SIDE - 1) as f64 / 2.0 * GRID_SPACING;
            p.position.x.abs() >= edge - 1e-9 || p.position.y.abs() >= edge - 1e-9
        }) {
            let c = view.view_proj * p.position.extend(1.0);
            let (x, y) = (c.x / c.w, c.y / c.w);
            assert!(x.abs() <= 1.0 && y.abs() <= 1.0, "clipped at {p:?}");
        }
    }

    #[test]
    fn phantom_has_the_requested_shape_and_both_structures() {
        let volume = phantom().unwrap();
        assert_eq!(volume.dims, [VOLUME_SIDE; 3]);
        let (lo, hi) = volume.min_max();
        assert_eq!((lo, hi), (0.0, 0.9));
    }

    #[test]
    fn normalise_maps_the_range_onto_the_unit_interval() {
        let v = Volume::new([2, 1, 1], DVec3::ONE, vec![-1000.0, 1000.0]).unwrap();
        assert_eq!(normalise(&v).unwrap().data, vec![0.0, 1.0]);
        let flat = Volume::new([2, 1, 1], DVec3::ONE, vec![5.0, 5.0]).unwrap();
        assert_eq!(normalise(&flat).unwrap().data, vec![0.0, 0.0]);
    }

    #[test]
    fn demo_scene_draws_points() {
        let img = SoftRenderer::new()
            .render(&demo_scene(6.0), &camera(64, 64), 64, 64)
            .unwrap();
        let background = [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], BACKGROUND[3]];
        assert!(img
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| *p != background));
    }

    #[test]
    fn phantom_draws_a_volume() {
        let volume = Arc::new(phantom().unwrap());
        let state = ViewerState::default();
        let content = crate::export::ExportContent::for_view(
            &state,
            &volume,
            None,
            None,
            crate::cad::Orbit::default(),
        );
        let img = crate::export::render_content(&content, 64, 64).unwrap();
        assert!(img.pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    }
}
