// SPDX-License-Identifier: MIT OR Apache-2.0
//! E57 (ASTM E2807) point cloud reader, built on the `e57` crate.
//!
//! E57 stores each point cloud in a separate binary section, so the reader needs random
//! access and takes a path. Only valid Cartesian points are kept. Spherical-only clouds are
//! converted to Cartesian by the crate. Colour and intensity are normalised by the crate
//! (to 0..1), then scaled to the 8-bit and 16-bit ranges used by [`Point`].
use crate::Point;
use std::path::Path;
use tpt_nova_viz_core::{DVec3, VizError, VizResult};

fn e57_err(e: e57::Error) -> VizError {
    VizError::Format(format!("E57: {e}"))
}

/// Most points one E57 load keeps (2^27, about 4 GiB of `Point`s). The whole cloud is held in
/// memory, so a file that declares more is refused instead of exhausting the machine.
pub const MAX_E57_POINTS: usize = 1 << 27;

/// Refuses one more point once `held` points are kept, so a file over the cap is an error.
fn ensure_room(held: usize) -> VizResult<()> {
    if held >= MAX_E57_POINTS {
        return Err(VizError::Format(format!(
            "E57 file has more than {MAX_E57_POINTS} points"
        )));
    }
    Ok(())
}

/// Loads every point cloud in an E57 file into one list of points.
pub fn load_e57(path: &Path) -> VizResult<Vec<Point>> {
    let mut reader = e57::E57Reader::from_file(path).map_err(e57_err)?;
    let clouds = reader.pointclouds();
    let mut out = Vec::new();
    for cloud in &clouds {
        let mut iter = reader.pointcloud_simple(cloud).map_err(e57_err)?;
        iter.normalize_color(true);
        iter.normalize_intensity(true);
        for point in iter {
            let point = point.map_err(e57_err)?;
            let e57::CartesianCoordinate::Valid { x, y, z } = point.cartesian else {
                continue;
            };
            ensure_room(out.len())?;
            let mut p = Point::at(DVec3::new(x, y, z));
            if let Some(c) = point.color {
                p.rgb = [unit_to_u8(c.red), unit_to_u8(c.green), unit_to_u8(c.blue)];
            }
            if let Some(i) = point.intensity {
                p.intensity = (i.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16;
            }
            out.push(p);
        }
    }
    Ok(out)
}

fn unit_to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_point_cap_refuses_the_point_after_the_limit() {
        assert!(ensure_room(MAX_E57_POINTS - 1).is_ok());
        assert!(matches!(
            ensure_room(MAX_E57_POINTS),
            Err(VizError::Format(_))
        ));
    }

    use super::*;

    #[test]
    fn unit_colour_scales_to_bytes() {
        assert_eq!(unit_to_u8(0.0), 0);
        assert_eq!(unit_to_u8(1.0), 255);
        assert_eq!(unit_to_u8(2.0), 255);
    }

    #[test]
    fn missing_file_is_a_format_error() {
        let err = load_e57(Path::new("does-not-exist.e57")).unwrap_err();
        assert!(matches!(err, VizError::Format(_)));
    }
}
