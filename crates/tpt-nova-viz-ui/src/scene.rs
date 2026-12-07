// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the viewer shows: a demo point grid, a synthetic volume, their cameras, and the state
//! the controls change.
use std::ops::RangeInclusive;
use tpt_nova_viz_core::{DMat4, DVec3, ViewParams, VizResult};
use tpt_nova_viz_render::{Scene, ScenePoint};
use tpt_nova_viz_volume::{RayCamera, RenderOptions, TransferFunction, Volume};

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
    /// The coloured point grid.
    Points,
    /// The synthetic volume, direct volume rendered.
    #[default]
    Volume,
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
    /// Result of the last load or export, or why it failed.
    pub status: String,
    /// File the viewport is saved to. The extension picks PNG or JPEG.
    pub export_path: String,
    /// Export size as a multiple of the viewport size, `1..=EXPORT_SCALE_MAX`.
    pub export_scale: u32,
    /// Set by the Export button; the frame loop does the export and clears it.
    pub export_requested: bool,
    /// Colour and opacity of the volume, over normalised values `0..=1`.
    pub transfer: TransferFunction,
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
            status: String::new(),
            export_path: "tpt-nova-viz.png".to_owned(),
            export_scale: 2,
            export_requested: false,
            transfer: TransferFunction::default(),
        }
    }
}

impl ViewerState {
    /// Sets the point size, clamped to [`POINT_SIZE_RANGE`].
    pub fn set_point_size(&mut self, size: f32) {
        self.point_size = size.clamp(*POINT_SIZE_RANGE.start(), *POINT_SIZE_RANGE.end());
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

/// A perspective camera in front of the grid, looking at the origin, for a viewport of the
/// given size in pixels.
pub fn camera(width: u32, height: u32) -> ViewParams {
    let eye = DVec3::new(0.0, 0.0, 6.0);
    let fov_y = 45f64.to_radians();
    let aspect = f64::from(width.max(1)) / f64::from(height.max(1));
    let proj = DMat4::perspective_rh_gl(fov_y, aspect, 0.1, 100.0);
    let view = DMat4::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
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

/// The volume camera: outside the unit cube, looking at its centre.
pub fn volume_camera() -> RayCamera {
    RayCamera {
        eye: DVec3::new(0.5, 0.5, 2.2),
        target: DVec3::splat(0.5),
        up: DVec3::Y,
        fov_y: 45f64.to_radians(),
    }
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
    fn demo_scene_draws_points_on_the_gpu() {
        let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("viewer demo scene") else {
            return;
        };
        let target = renderer.create_render_target(64, 64).unwrap();
        renderer.render_into(&target, &demo_scene(6.0), &[], &camera(64, 64));
        let img = renderer.read_target(&target).unwrap();
        let background = [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], BACKGROUND[3]];
        assert!(img
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| *p != background));
    }

    #[test]
    fn phantom_draws_on_the_gpu() {
        let Some(mut renderer) = tpt_nova_viz_render::gpu_for_test("viewer phantom") else {
            return;
        };
        let volume = phantom().unwrap();
        let uploaded = tpt_nova_viz_volume::upload_volume(&mut renderer, &volume).unwrap();
        let target = renderer.create_render_target(64, 64).unwrap();
        let state = ViewerState::default();
        tpt_nova_viz_volume::render_dvr_uploaded_into(
            &mut renderer,
            &target,
            &uploaded,
            &tpt_nova_viz_volume::TransferFunction::default(),
            &volume_camera(),
            &volume_options(&state),
        )
        .unwrap();
        let img = renderer.read_target(&target).unwrap();
        assert!(img.pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    }
}
