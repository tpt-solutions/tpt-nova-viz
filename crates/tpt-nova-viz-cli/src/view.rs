// SPDX-License-Identifier: MIT OR Apache-2.0
//! Renders CAD models and point clouds to an image with the CPU renderer. The camera is framed
//! on the data's bounds, from one of three named viewpoints.
use std::f64::consts::FRAC_PI_4;
use std::path::Path;
use tpt_nova_viz_cad::{load_cad, render_model};
use tpt_nova_viz_camera::{fit_distance, VizCamera};
use tpt_nova_viz_core::{Aabb, DVec3, RgbaImage, ViewParams, VizError, VizResult};
use tpt_nova_viz_export::write_image;
use tpt_nova_viz_pointcloud::load_file;
use tpt_nova_viz_soft::{Scene, ScenePoint, SoftRenderer};

/// A named viewpoint for a framed render.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewName {
    Front,
    Top,
    /// An isometric-style view from above and to the side.
    #[default]
    Iso,
}

/// Largest side, in pixels, that `--size` and the MCP tools accept.
pub const MAX_SIDE: u32 = 4096;
/// Largest image, in pixels, so a request cannot ask for a huge framebuffer.
pub const MAX_PIXELS: u64 = 16 << 20;

/// Parses `WxH`, such as `800x600`. Each side is 1 to `MAX_SIDE`, and the area is at most
/// `MAX_PIXELS`.
pub fn parse_size(s: &str) -> Result<(u32, u32), String> {
    let (w, h) = s
        .split_once(['x', 'X'])
        .ok_or_else(|| format!("bad size {s:?}; use WxH, such as 800x600"))?;
    let w: u32 = w.parse().map_err(|_| format!("bad width in {s:?}"))?;
    let h: u32 = h.parse().map_err(|_| format!("bad height in {s:?}"))?;
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("size {s:?} must have sides from 1 to {MAX_SIDE}"));
    }
    if w as u64 * h as u64 > MAX_PIXELS {
        return Err(format!("size {s:?} has more than {MAX_PIXELS} pixels"));
    }
    Ok((w, h))
}

#[cfg(test)]
mod size_tests {
    use super::parse_size;

    #[test]
    fn sizes_are_bounded() {
        assert_eq!(parse_size("800x600").unwrap(), (800, 600));
        assert_eq!(parse_size("4096X4096").unwrap(), (4096, 4096));
        assert!(parse_size("0x600").is_err());
        assert!(parse_size("8000x600").is_err());
        assert!(parse_size("800").is_err());
        assert!(parse_size("axb").is_err());
    }
}

/// Parses `front`, `top` or `iso`.
pub fn parse_view(s: &str) -> Result<ViewName, String> {
    match s {
        "front" => Ok(ViewName::Front),
        "top" => Ok(ViewName::Top),
        "iso" => Ok(ViewName::Iso),
        other => Err(format!("unknown view {other:?}; use front, top or iso")),
    }
}

/// Frames `bounds` from `view`. The near and far planes follow the framing distance, so a model
/// of any size stays inside the frustum.
fn view_params(bounds: &Aabb, view: ViewName, width: u32, height: u32) -> ViewParams {
    let (yaw, pitch) = match view {
        ViewName::Front => (0.0, 0.0),
        ViewName::Top => (0.0, 1.5),
        ViewName::Iso => (FRAC_PI_4, 0.5),
    };
    let fov = 45f64.to_radians();
    let distance = fit_distance(bounds, fov, 1.1).max(1e-6);
    let aspect = f64::from(width) / f64::from(height);
    let camera = VizCamera {
        target: bounds.center(),
        distance,
        yaw,
        pitch,
        fov,
        near: distance * 1e-3,
        far: distance * 1e3,
        ..VizCamera::default()
    };
    ViewParams {
        eye: camera.eye(),
        view_proj: camera.view_proj(aspect),
        fov_y: fov,
        viewport_height_px: height as f32,
    }
}

fn check_size(width: u32, height: u32) -> VizResult<()> {
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err(VizError::InvalidArgument(format!(
            "image size {width} x {height} must be between 1 and 8192 pixels on each side"
        )));
    }
    Ok(())
}

/// Renders a CAD model with Phong shading and writes it as PNG or JPEG.
pub fn render_cad(
    path: &Path,
    output: &Path,
    view: ViewName,
    width: u32,
    height: u32,
) -> VizResult<()> {
    check_size(width, height)?;
    let model = load_cad(path)?;
    let view = view_params(&model.bounds, view, width, height);
    let light = DVec3::new(0.3, 0.5, 1.0);
    let img = render_model(&model, &view, width, height, light, "phong")?;
    write_image(&img, output)
}

/// Renders a point cloud as coloured points and writes it as PNG or JPEG.
pub fn render_points(
    path: &Path,
    output: &Path,
    view: ViewName,
    width: u32,
    height: u32,
) -> VizResult<()> {
    check_size(width, height)?;
    let points = load_file(path)?;
    let bounds = Aabb::from_points(points.iter().map(|p| p.position));
    let scene = Scene {
        background: [16, 16, 20, 255],
        points: points
            .iter()
            .map(|p| ScenePoint {
                position: p.position,
                color: [p.rgb[0], p.rgb[1], p.rgb[2], 255],
                size: 1.5,
            })
            .collect(),
        ..Scene::default()
    };
    let view = view_params(&bounds, view, width, height);
    let img: RgbaImage = SoftRenderer::new().render(&scene, &view, width, height)?;
    write_image(&img, output)
}
