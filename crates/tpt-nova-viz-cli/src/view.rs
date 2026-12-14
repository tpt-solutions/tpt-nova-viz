// SPDX-License-Identifier: MIT OR Apache-2.0
//! Renders CAD models and point clouds to an image with the CPU renderer. The camera is framed
//! on the data's bounds, from one of three named viewpoints, or from a turntable of evenly spaced
//! yaw angles.
use std::f64::consts::{FRAC_PI_4, TAU};
use std::path::Path;
use tpt_nova_viz_cad::{load_cad, render_model};
use tpt_nova_viz_camera::framed_view;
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
/// Most frames a turntable may write in one call.
pub const MAX_FRAMES: u32 = 360;
/// Pitch used for the turntable: the same elevation as the iso view.
const TURNTABLE_PITCH: f64 = 0.5;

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

/// Parses `front`, `top` or `iso`.
pub fn parse_view(s: &str) -> Result<ViewName, String> {
    match s {
        "front" => Ok(ViewName::Front),
        "top" => Ok(ViewName::Top),
        "iso" => Ok(ViewName::Iso),
        other => Err(format!("unknown view {other:?}; use front, top or iso")),
    }
}

/// Parses a turntable frame count, from 1 to `MAX_FRAMES`.
pub fn parse_frames(s: &str) -> Result<u32, String> {
    let n: u32 = s
        .parse()
        .map_err(|_| format!("bad frame count {s:?}; use a whole number"))?;
    if n == 0 || n > MAX_FRAMES {
        return Err(format!("frame count {n} must be from 1 to {MAX_FRAMES}"));
    }
    Ok(n)
}

/// Yaw and pitch, in radians, of a named viewpoint.
fn named_angles(view: ViewName) -> (f64, f64) {
    match view {
        ViewName::Front => (0.0, 0.0),
        ViewName::Top => (0.0, 1.5),
        ViewName::Iso => (FRAC_PI_4, 0.5),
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

/// Draws one frame of a subject for the given view and image size.
type DrawFn = Box<dyn Fn(&ViewParams, u32, u32) -> VizResult<RgbaImage>>;

/// A loaded CAD model or point cloud that can be drawn from any viewpoint. Loading happens once,
/// so a turntable of many frames reads the file only once.
pub struct Subject {
    bounds: Aabb,
    draw: DrawFn,
}

impl Subject {
    /// Draws the subject framed on its bounds at the given yaw and pitch.
    fn frame(&self, yaw: f64, pitch: f64, width: u32, height: u32) -> VizResult<RgbaImage> {
        let view = framed_view(&self.bounds, yaw, pitch, 1.0, width, height);
        (self.draw)(&view, width, height)
    }
}

/// Loads a CAD file for drawing.
pub fn load_cad_subject(path: &Path) -> VizResult<Subject> {
    let model = load_cad(path)?;
    let bounds = model.bounds;
    let light = DVec3::new(0.3, 0.5, 1.0);
    Ok(Subject {
        bounds,
        draw: Box::new(move |view, width, height| {
            render_model(&model, view, width, height, light, "phong")
        }),
    })
}

/// Loads a point cloud file for drawing.
pub fn load_points_subject(path: &Path) -> VizResult<Subject> {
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
    Ok(Subject {
        bounds,
        draw: Box::new(move |view, width, height| {
            SoftRenderer::new().render(&scene, view, width, height)
        }),
    })
}

fn write_frame(img: &RgbaImage, output: &Path) -> VizResult<()> {
    write_image(img, output)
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
    let subject = load_cad_subject(path)?;
    let (yaw, pitch) = named_angles(view);
    write_frame(&subject.frame(yaw, pitch, width, height)?, output)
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
    let subject = load_points_subject(path)?;
    let (yaw, pitch) = named_angles(view);
    write_frame(&subject.frame(yaw, pitch, width, height)?, output)
}

/// Writes `frames` views of a CAD model or point cloud into `dir`, turning the camera a full
/// circle around the vertical axis. Frame `i` goes to `dir/frame_NNN.png`. Returns the number of
/// frames written. `kind_is_cad` picks the loader.
pub fn render_turntable(
    path: &Path,
    dir: &Path,
    kind_is_cad: bool,
    frames: u32,
    width: u32,
    height: u32,
) -> VizResult<u32> {
    check_size(width, height)?;
    if frames == 0 || frames > MAX_FRAMES {
        return Err(VizError::InvalidArgument(format!(
            "frame count {frames} must be from 1 to {MAX_FRAMES}"
        )));
    }
    let subject = if kind_is_cad {
        load_cad_subject(path)?
    } else {
        load_points_subject(path)?
    };
    std::fs::create_dir_all(dir).map_err(VizError::Io)?;
    for i in 0..frames {
        let yaw = TAU * f64::from(i) / f64::from(frames);
        let img = subject.frame(yaw, TURNTABLE_PITCH, width, height)?;
        write_frame(&img, &dir.join(format!("frame_{i:03}.png")))?;
    }
    Ok(frames)
}

#[cfg(test)]
mod size_tests {
    use super::{parse_frames, parse_size};

    #[test]
    fn sizes_are_bounded() {
        assert_eq!(parse_size("800x600").unwrap(), (800, 600));
        assert_eq!(parse_size("4096X4096").unwrap(), (4096, 4096));
        assert!(parse_size("0x600").is_err());
        assert!(parse_size("8000x600").is_err());
        assert!(parse_size("800").is_err());
        assert!(parse_size("axb").is_err());
    }

    #[test]
    fn frame_counts_are_bounded() {
        assert_eq!(parse_frames("36").unwrap(), 36);
        assert!(parse_frames("0").is_err());
        assert!(parse_frames("361").is_err());
        assert!(parse_frames("many").is_err());
    }
}
