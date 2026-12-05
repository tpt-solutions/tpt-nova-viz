// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::Point;
use tpt_nova_viz_core::{Aabb, DVec3};

/// Produces points procedurally instead of reading a file.
pub trait PointGenerator: Send + Sync {
    /// Bounds of everything this generator will emit.
    fn bounds(&self) -> Aabb;
    /// Number of points [`PointGenerator::generate`] appends.
    fn point_count(&self) -> u64;
    /// Appends all generated points to `out`.
    fn generate(&self, out: &mut Vec<Point>);
}

/// Regular grid of points, `nx * ny * nz` samples spaced `spacing` apart from the origin.
#[derive(Debug, Clone, Copy)]
pub struct GridGenerator {
    pub dims: [u32; 3],
    pub spacing: f64,
}

impl PointGenerator for GridGenerator {
    fn bounds(&self) -> Aabb {
        let [nx, ny, nz] = self.dims;
        if nx == 0 || ny == 0 || nz == 0 {
            return Aabb::EMPTY;
        }
        Aabb::new(
            DVec3::ZERO,
            DVec3::new(
                (nx - 1) as f64 * self.spacing,
                (ny - 1) as f64 * self.spacing,
                (nz - 1) as f64 * self.spacing,
            ),
        )
    }

    fn point_count(&self) -> u64 {
        self.dims.iter().map(|&d| d as u64).product()
    }

    fn generate(&self, out: &mut Vec<Point>) {
        let [nx, ny, nz] = self.dims;
        out.reserve(self.point_count() as usize);
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let p = DVec3::new(x as f64, y as f64, z as f64) * self.spacing;
                    out.push(Point::at(p));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_counts_and_bounds_agree() {
        let g = GridGenerator {
            dims: [4, 3, 2],
            spacing: 0.5,
        };
        let mut pts = Vec::new();
        g.generate(&mut pts);
        assert_eq!(pts.len() as u64, g.point_count());
        assert_eq!(
            Aabb::from_points(pts.iter().map(|p| p.position)),
            g.bounds()
        );
    }
}
