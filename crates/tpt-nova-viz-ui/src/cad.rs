// SPDX-License-Identifier: MIT OR Apache-2.0
//! The CAD view: an orbit around the model, driven by the pointer, and the background read that
//! loads the model. The read runs on a worker thread so the frame loop does not wait for it.
use crate::ui::{fill_rect, CANVAS_BG};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use tpt_nova_viz_cad::{
    clip_triangle, explode_offsets, load_cad, pick, render_model, section_cap, CadMaterial,
    CadMesh, CadModel, PickHit, SectionPlane,
};
use tpt_nova_viz_camera::framed_view;
use tpt_nova_viz_core::{
    draw_world_polyline, widen, Aabb, Color, DVec3, Mat4, RgbaImage, ViewParams, VizResult,
};

/// Light direction for the CAD view, in world space.
const LIGHT: [f64; 3] = [0.3, 0.5, 1.0];
/// Colour of the section outline, where the cutting plane crosses the model.
const OUTLINE_RGBA: [u8; 4] = [255, 190, 60, 255];

/// Draws `model` from the orbit camera at `width` by `height` pixels, over the viewer's canvas
/// colour. With no model it is the canvas alone. `outline` is drawn on top, as world-space
/// segments, for a section; pass none otherwise. The viewport and the export both use this, so
/// they match.
pub fn render_cad_image(
    model: Option<&CadModel>,
    orbit: Orbit,
    width: u32,
    height: u32,
    outline: &[(DVec3, DVec3)],
) -> VizResult<RgbaImage> {
    let mut base = RgbaImage::new(width, height);
    fill_rect(&mut base, 0, 0, width, height, CANVAS_BG);
    let Some(model) = model else {
        return Ok(base);
    };
    let view = view_for(model, orbit, width, height);
    let light = DVec3::from_array(LIGHT);
    let mut drawn = render_model(model, &view, width, height, light, "phong")?;
    for &(a, b) in outline {
        draw_world_polyline(
            &mut drawn,
            view.view_proj,
            &[a, b],
            false,
            OUTLINE_RGBA,
            None,
        );
    }
    let (dx, dy) = pan_px(orbit, width, height);
    over_background(&mut base, &drawn, dx, dy);
    Ok(base)
}

/// The view the model is drawn from. Drawing and picking both use it, so a click finds the part
/// under the pixel it was drawn at.
pub fn view_for(model: &CadModel, orbit: Orbit, width: u32, height: u32) -> ViewParams {
    framed_view(
        &model.bounds,
        orbit.yaw,
        orbit.pitch,
        orbit.zoom,
        width,
        height,
    )
}

/// The pan in whole pixels. The pan is a fraction of the viewport.
fn pan_px(orbit: Orbit, width: u32, height: u32) -> (i64, i64) {
    let dx = (orbit.pan[0] * f64::from(width)).round() as i64;
    let dy = (orbit.pan[1] * f64::from(height)).round() as i64;
    (dx, dy)
}

/// The part of `model` under the point `(x, y)` of a `width` by `height` viewport, counted from
/// its top left corner, when drawn from `orbit`. None when the point shows the background.
pub fn pick_at(
    model: &CadModel,
    orbit: Orbit,
    width: u32,
    height: u32,
    x: f64,
    y: f64,
) -> Option<PickHit> {
    let (origin, dir) = pixel_ray(model, orbit, width, height, x, y);
    pick(model, origin, dir)
}

/// The ray through the point `(x, y)` of the viewport, as an origin and a direction. The
/// direction is not normalised.
fn pixel_ray(
    model: &CadModel,
    orbit: Orbit,
    width: u32,
    height: u32,
    x: f64,
    y: f64,
) -> (DVec3, DVec3) {
    // The image is moved by the pan when drawn, so undo the move before finding the ray.
    let (dx, dy) = pan_px(orbit, width, height);
    let (x, y) = (x - dx as f64, y - dy as f64);
    let view = view_for(model, orbit, width, height);
    let ndc_x = x / f64::from(width.max(1)) * 2.0 - 1.0;
    let ndc_y = 1.0 - y / f64::from(height.max(1)) * 2.0;
    // Any point on the pixel's ray gives the same direction from the eye.
    let far = view
        .view_proj
        .inverse()
        .project_point3(DVec3::new(ndc_x, ndc_y, 1.0));
    (view.eye, far - view.eye)
}

/// The point of `model` under the pixel `(x, y)`, where the ray from the eye first meets it. None
/// when the pixel shows the background.
pub fn pick_point(
    model: &CadModel,
    orbit: Orbit,
    width: u32,
    height: u32,
    x: f64,
    y: f64,
) -> Option<DVec3> {
    let (origin, dir) = pixel_ray(model, orbit, width, height, x, y);
    let hit = pick(model, origin, dir)?;
    let dir = dir.try_normalize()?;
    Some(origin + dir * hit.distance)
}

/// The viewport pixel where the model point `p` is drawn, as `(x, y)` counted from the top left
/// corner, and moved by the pan. None when `p` is behind the eye.
pub fn project_point(
    model: &CadModel,
    orbit: Orbit,
    width: u32,
    height: u32,
    p: DVec3,
) -> Option<[f32; 2]> {
    let view = view_for(model, orbit, width, height);
    let clip = view.view_proj * p.extend(1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    let (dx, dy) = pan_px(orbit, width, height);
    let x = (ndc.x * 0.5 + 0.5) * f64::from(width) + dx as f64;
    let y = (1.0 - (ndc.y * 0.5 + 0.5)) * f64::from(height) + dy as f64;
    Some([x as f32, y as f32])
}

/// The cutting plane for the section view. `axis` 0 to 2 is X, Y or Z, and `pos` in `0..=1` is
/// where the plane sits across `bounds`. The plane faces the positive axis, or the negative one
/// when `flip` is set.
pub fn section_plane(bounds: &Aabb, axis: usize, pos: f32, flip: bool) -> Option<SectionPlane> {
    let axis = axis.min(2);
    let lo = bounds.min.to_array()[axis];
    let hi = bounds.max.to_array()[axis];
    let mut point = bounds.center();
    point[axis] = lo + (hi - lo) * f64::from(pos.clamp(0.0, 1.0));
    let mut normal = DVec3::ZERO;
    normal[axis] = if flip { -1.0 } else { 1.0 };
    SectionPlane::new(point, normal)
}

/// `model` with every triangle cut to the side of `plane` that the plane keeps. Parts, nodes and
/// transforms stay as they are, so picking finds the cut geometry. The cut is open: no cap is
/// drawn across it.
pub fn sectioned(model: &CadModel, plane: &SectionPlane) -> CadModel {
    let mut out = model.clone();
    for mesh in &mut out.meshes {
        let m = widen(mesh.transform);
        let mut vertices: Vec<tpt_nova_viz_core::Vec3> = Vec::new();
        let mut normals = Vec::new();
        let mut indices = Vec::new();
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v = [tri[0], tri[1], tri[2]]
                .map(|i| m.transform_point3(mesh.vertices[i as usize].as_dvec3()));
            for piece in clip_triangle(v, plane) {
                let normal = (piece[1] - piece[0])
                    .cross(piece[2] - piece[0])
                    .try_normalize()
                    .unwrap_or(DVec3::Z)
                    .as_vec3();
                for p in piece {
                    indices.push(vertices.len() as u32);
                    vertices.push(p.as_vec3());
                    normals.push(normal);
                }
            }
        }
        mesh.vertices = vertices;
        mesh.normals = normals;
        mesh.indices = indices;
        mesh.transform = Mat4::IDENTITY;
    }
    // The cap closes the cut, so the inside of the solid is not seen through the opening. It is a
    // mesh with no node, so picking does not select it.
    let cap = section_cap(model, plane);
    if !cap.is_empty() {
        let mut material = CadMaterial::default_material();
        material.name = "section cap".into();
        material.diffuse = Color::rgb(0.95, 0.72, 0.4);
        // The cap is open to the light from either side of the cut.
        material.double_lit = true;
        let material_index = out.materials.len();
        out.materials.push(material);
        let mut vertices = Vec::with_capacity(cap.len() * 3);
        let mut normals = Vec::with_capacity(cap.len() * 3);
        let mut indices = Vec::with_capacity(cap.len() * 3);
        for tri in &cap {
            let normal = (tri[1] - tri[0])
                .cross(tri[2] - tri[0])
                .try_normalize()
                .unwrap_or(DVec3::Z)
                .as_vec3();
            for p in tri {
                indices.push(vertices.len() as u32);
                vertices.push(p.as_vec3());
                normals.push(normal);
            }
        }
        out.meshes.push(CadMesh {
            vertices,
            normals,
            indices,
            material_index,
            transform: Mat4::IDENTITY,
        });
    }
    out
}

/// `model` with each part moved away from the centre by `factor`, as the explode slider does. The
/// framing comes from the original bounds, so the camera holds still while the parts move.
pub fn exploded(model: &CadModel, factor: f32) -> CadModel {
    let offsets = explode_offsets(model, factor);
    let owners = model.mesh_owners();
    let mut out = model.clone();
    for (mesh, owner) in out.meshes.iter_mut().zip(owners) {
        if let Some(node) = owner {
            mesh.transform = Mat4::from_translation(offsets[node]) * mesh.transform;
        }
    }
    out
}

/// `model` with only the nodes in `keep`, and the nodes under them. Other meshes lose their
/// triangles, so they neither draw nor pick, and the part tree stays whole. A node is under a kept
/// node when following its parent links reaches it.
pub fn isolated(model: &CadModel, keep: &[usize]) -> CadModel {
    // The walk is bounded by the node count, so a cycle of parent links cannot loop forever.
    let under = |start: usize| {
        let mut node = start;
        for _ in 0..=model.nodes.len() {
            if keep.contains(&node) {
                return true;
            }
            match model.nodes.get(node).and_then(|n| n.parent) {
                Some(parent) => node = parent,
                None => return false,
            }
        }
        false
    };
    let owners = model.mesh_owners();
    let mut out = model.clone();
    for (mesh, owner) in out.meshes.iter_mut().zip(owners) {
        if !owner.is_some_and(under) {
            mesh.indices.clear();
        }
    }
    out
}

/// Draws a straight-alpha image over the opaque `base`, moved by `(dx, dy)` pixels. Pixels that
/// land outside `base` are dropped.
fn over_background(base: &mut RgbaImage, src: &RgbaImage, dx: i64, dy: i64) {
    for y in 0..src.height {
        for x in 0..src.width {
            let (tx, ty) = (i64::from(x) + dx, i64::from(y) + dy);
            if tx < 0 || ty < 0 || tx >= i64::from(base.width) || ty >= i64::from(base.height) {
                continue;
            }
            let s = src.get(x, y);
            let a = f32::from(s[3]) / 255.0;
            if a <= 0.0 {
                continue;
            }
            let (tx, ty) = (tx as u32, ty as u32);
            let d = base.get(tx, ty);
            let mix = |i: usize| {
                (f32::from(s[i]) * a + f32::from(d[i]) * (1.0 - a))
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            base.set(tx, ty, [mix(0), mix(1), mix(2), 255]);
        }
    }
}

/// Radians of orbit per pixel dragged.
const ORBIT_RATE: f64 = 0.01;
/// Pitch stays inside this, so the view never flips over the pole.
const PITCH_LIMIT: f64 = 1.5;
/// Zoom factor per wheel step, and the range the zoom may take.
const ZOOM_STEP: f64 = 1.1;
pub const ZOOM_RANGE: (f64, f64) = (0.05, 20.0);
/// The pan may move the model by up to one viewport from the centre.
pub const PAN_LIMIT: f64 = 1.0;
/// A press that moves less than this many pixels is a click, which picks a part.
pub const PICK_SLOP_PX: f32 = 4.0;

/// The orbit camera: yaw and pitch in radians, a zoom on the framing distance, and a pan as a
/// fraction of the viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Orbit {
    pub yaw: f64,
    pub pitch: f64,
    pub zoom: f64,
    pub pan: [f64; 2],
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            yaw: std::f64::consts::FRAC_PI_4,
            pitch: 0.5,
            zoom: 1.0,
            pan: [0.0, 0.0],
        }
    }
}

impl Orbit {
    /// Turns the view by a pointer drag of `dx` and `dy` pixels.
    pub fn drag(&mut self, dx: f32, dy: f32) {
        self.yaw -= f64::from(dx) * ORBIT_RATE;
        self.pitch = (self.pitch + f64::from(dy) * ORBIT_RATE).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Moves the model by a pointer drag of `dx` and `dy` pixels in a `vw` by `vh` viewport.
    pub fn pan_by(&mut self, dx: f32, dy: f32, vw: u32, vh: u32) {
        if vw == 0 || vh == 0 {
            return;
        }
        self.pan[0] = (self.pan[0] + f64::from(dx) / f64::from(vw)).clamp(-PAN_LIMIT, PAN_LIMIT);
        self.pan[1] = (self.pan[1] + f64::from(dy) / f64::from(vh)).clamp(-PAN_LIMIT, PAN_LIMIT);
    }

    /// Zooms by `steps` wheel steps: positive zooms in, negative zooms out.
    pub fn zoom_by(&mut self, steps: f32) {
        let factor = ZOOM_STEP.powf(-f64::from(steps));
        self.zoom = (self.zoom * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
    }
}

/// A CAD model being read in the background. Its result arrives once; poll for it each frame.
pub struct PendingCad {
    rx: Receiver<Result<CadModel, String>>,
}

impl PendingCad {
    /// Starts reading the model at `path` on a new thread.
    pub fn spawn(path: &str) -> Self {
        let path = path.trim().to_owned();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = load_cad(Path::new(&path)).map_err(|e| e.to_string());
            // The viewer may have closed by now; a failed send is ignored.
            let _ = tx.send(result);
        });
        Self { rx }
    }

    /// `None` while the read is still running.
    pub fn poll(&self) -> Option<Result<CadModel, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the loader thread stopped".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use tpt_nova_viz_core::Vec3;

    /// Two unit triangles on the x axis, ten units apart, each in its own node under a root.
    fn two_parts() -> CadModel {
        use tpt_nova_viz_cad::{CadMesh, CadNode, CadParts, CadSource};
        let tri = |x: f32| CadMesh {
            vertices: vec![
                Vec3::new(x, 0.0, 0.0),
                Vec3::new(x + 1.0, 0.0, 0.0),
                Vec3::new(x, 1.0, 0.0),
            ],
            normals: vec![Vec3::Z; 3],
            indices: vec![0, 1, 2],
            material_index: 0,
            transform: Mat4::IDENTITY,
        };
        let node = |name: &str, parent: Option<usize>, meshes: Vec<usize>| CadNode {
            name: name.into(),
            parent,
            children: Vec::new(),
            meshes,
        };
        CadModel::from_parts(
            CadSource::Obj {
                path: "two.obj".into(),
            },
            CadParts {
                meshes: vec![tri(0.0), tri(10.0)],
                nodes: vec![
                    node("Root", None, vec![]),
                    node("Left", Some(0), vec![0]),
                    node("Right", Some(0), vec![1]),
                ],
                ..Default::default()
            },
        )
    }

    #[test]
    fn isolating_a_part_keeps_it_and_the_parts_under_it_only() {
        let model = two_parts();
        // Node 1 is Left (mesh 0). Its own triangles stay; Right (mesh 1) loses its triangles.
        let left = isolated(&model, &[1]);
        assert_eq!(left.meshes[0].indices.len(), 3);
        assert!(left.meshes[1].indices.is_empty());
        // Node 0 is Root. Both parts are under it, so both stay.
        let root = isolated(&model, &[0]);
        assert_eq!(root.meshes[0].indices.len(), 3);
        assert_eq!(root.meshes[1].indices.len(), 3);
        // The part tree is unchanged, so picking still names the parts.
        assert_eq!(left.nodes.len(), model.nodes.len());
        // Two picked parts keep both, and each one's triangles stay.
        let both = isolated(&model, &[1, 2]);
        assert_eq!(both.meshes[0].indices.len(), 3);
        assert_eq!(both.meshes[1].indices.len(), 3);
        // A part that does not exist keeps nothing.
        assert!(isolated(&model, &[99])
            .meshes
            .iter()
            .all(|m| m.indices.is_empty()));
    }

    #[test]
    fn exploding_moves_each_part_away_from_the_centre_and_zero_keeps_it() {
        let model = two_parts();
        let still = exploded(&model, 0.0);
        assert_eq!(still.meshes[0].transform, model.meshes[0].transform);
        let apart = exploded(&model, 1.0);
        let centre = model.meshes[0].world_bounds().center().x;
        let left = apart.meshes[0].world_bounds().center().x;
        let right = apart.meshes[1].world_bounds().center().x;
        let base_left = model.meshes[0].world_bounds().center().x;
        let base_right = model.meshes[1].world_bounds().center().x;
        assert!(left < base_left, "the left part moves further left");
        assert!(right > base_right, "the right part moves further right");
        assert!(centre < right, "the parts keep their order");
    }

    #[test]
    fn a_point_on_a_part_picks_that_part_and_the_background_picks_nothing() {
        let model = two_parts();
        let (w, h) = (200u32, 150u32);
        let mut named = std::collections::BTreeSet::new();
        for gy in 0..30 {
            for gx in 0..40 {
                let (x, y) = (f64::from(gx) * 5.0 + 2.5, f64::from(gy) * 5.0 + 2.5);
                if let Some(hit) = pick_at(&model, Orbit::default(), w, h, x, y) {
                    named.insert(hit.node);
                }
            }
        }
        assert!(named.contains(&1), "the left part is found by a click");
        assert!(named.contains(&2), "the right part is found by a click");
        assert!(!named.contains(&0), "the root holds no triangles");
        assert!(
            pick_at(&model, Orbit::default(), w, h, 0.5, 0.5).is_none(),
            "a corner of the viewport shows the background"
        );
    }

    #[test]
    fn a_section_keeps_the_side_the_plane_faces_and_drops_the_rest() {
        let model = two_parts();
        let plane = SectionPlane::new(DVec3::new(5.0, 0.0, 0.0), DVec3::X).unwrap();
        let cut = sectioned(&model, &plane);
        assert!(
            cut.meshes[0].indices.is_empty(),
            "the left triangle lies on the removed side"
        );
        assert_eq!(
            cut.meshes[1].indices.len(),
            3,
            "the right triangle is kept whole"
        );
        assert!(cut.meshes[1].vertices.iter().all(|v| v.x >= 10.0 - 1e-4));
        assert_eq!(
            cut.nodes.len(),
            model.nodes.len(),
            "the part tree is unchanged"
        );
        let flipped = SectionPlane::new(DVec3::new(5.0, 0.0, 0.0), -DVec3::X).unwrap();
        let other = sectioned(&model, &flipped);
        assert!(other.meshes[1].indices.is_empty());
        assert_eq!(other.meshes[0].indices.len(), 3);
    }

    #[test]
    fn the_section_plane_sits_across_the_bounds_and_flip_turns_it() {
        let bounds = Aabb {
            min: DVec3::ZERO,
            max: DVec3::new(10.0, 4.0, 2.0),
        };
        let p = section_plane(&bounds, 0, 0.25, false).unwrap();
        assert_eq!(p.point.x, 2.5);
        assert_eq!(p.normal, DVec3::X);
        let q = section_plane(&bounds, 2, 1.0, true).unwrap();
        assert_eq!(q.point.z, 2.0);
        assert_eq!(q.normal, -DVec3::Z);
    }

    #[test]
    fn a_section_cap_is_drawn_warm_from_every_side_of_the_cut() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/bracket.obj");
        let model = tpt_nova_viz_cad::load_cad(&p).unwrap();
        let plane = section_plane(&model.bounds, 0, 0.5, false).unwrap();
        let cut = sectioned(&model, &plane);
        // The cap is the warm material. Some yaws show no cap at all (it is edge-on or hidden by
        // the kept part), so this checks the yaws where it is visible. Before the cap was
        // double-lit, its pixels from the removed side were ambient only (red channel about 24);
        // now every visible cap pixel must be lit, so the brightest one is well above that.
        let warm = |c: [u8; 4]| c[0] as i32 - c[2] as i32 > 8;
        let mut visible_yaws = 0;
        for k in 0..8 {
            let orbit = Orbit {
                yaw: f64::from(k) * std::f64::consts::FRAC_PI_4,
                ..Orbit::default()
            };
            let img = render_cad_image(Some(&cut), orbit, 160, 120, &[]).unwrap();
            let warm_pixels: Vec<[u8; 4]> = (0..img.height)
                .flat_map(|y| (0..img.width).map(move |x| (x, y)))
                .map(|(x, y)| img.get(x, y))
                .filter(|&c| warm(c))
                .collect();
            if warm_pixels.is_empty() {
                continue;
            }
            visible_yaws += 1;
            let brightest = warm_pixels.iter().map(|c| c[0]).max().unwrap_or(0);
            assert!(
                warm_pixels.len() > 20 && brightest > 60,
                "the cap is lit at yaw {k}: {} pixels, brightest red {brightest}",
                warm_pixels.len()
            );
        }
        assert!(
            visible_yaws >= 3,
            "the cap shows from several yaws: {visible_yaws}"
        );
    }

    #[test]
    fn a_pan_is_a_fraction_of_the_viewport_and_stays_in_range() {
        let mut o = Orbit::default();
        o.pan_by(50.0, -20.0, 100, 200);
        assert_eq!(o.pan, [0.5, -0.1]);
        o.pan_by(1000.0, 0.0, 100, 200);
        assert_eq!(o.pan[0], PAN_LIMIT);
        o.pan_by(5.0, 5.0, 0, 200);
        assert_eq!(o.pan[0], PAN_LIMIT, "a zero-size viewport changes nothing");
    }

    #[test]
    fn a_shifted_image_lands_at_its_offset_and_drops_what_leaves() {
        let mut base = RgbaImage::new(4, 4);
        fill_rect(&mut base, 0, 0, 4, 4, [0, 0, 0, 255]);
        let mut src = RgbaImage::new(2, 2);
        fill_rect(&mut src, 0, 0, 2, 2, [255, 255, 255, 255]);
        super::over_background(&mut base, &src, 1, 1);
        assert_eq!(base.get(1, 1), [255, 255, 255, 255]);
        assert_eq!(base.get(2, 2), [255, 255, 255, 255]);
        assert_eq!(base.get(0, 0), [0, 0, 0, 255]);
        assert_eq!(base.get(3, 3), [0, 0, 0, 255]);
        super::over_background(&mut base, &src, 3, 3);
        assert_eq!(
            base.get(3, 3),
            [255, 255, 255, 255],
            "only the corner lands inside"
        );
    }

    use super::*;

    #[test]
    fn drag_turns_the_view_and_the_pitch_stops_at_the_limit() {
        let mut o = Orbit::default();
        o.drag(100.0, 0.0);
        assert!((o.yaw - (std::f64::consts::FRAC_PI_4 - 1.0)).abs() < 1e-12);
        o.drag(0.0, 100_000.0);
        assert_eq!(o.pitch, PITCH_LIMIT);
        o.drag(0.0, -1_000_000.0);
        assert_eq!(o.pitch, -PITCH_LIMIT);
    }

    #[test]
    fn wheel_zooms_in_and_out_within_the_range() {
        let mut o = Orbit::default();
        o.zoom_by(1.0);
        assert!(o.zoom < 1.0);
        o.zoom_by(-2.0);
        assert!(o.zoom > 1.0);
        for _ in 0..500 {
            o.zoom_by(1.0);
        }
        assert_eq!(o.zoom, ZOOM_RANGE.0);
    }
}
