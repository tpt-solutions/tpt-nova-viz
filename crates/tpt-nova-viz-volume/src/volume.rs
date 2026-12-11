// SPDX-License-Identifier: MIT OR Apache-2.0
use tpt_nova_viz_core::{DVec3, VizError, VizResult};

/// Scalar volume held as `f32` samples, x fastest, then y, then z.
#[derive(Debug, Clone, PartialEq)]
pub struct Volume {
    pub dims: [usize; 3],
    /// Voxel size in world units (metres for medical data after conversion).
    pub spacing: DVec3,
    pub data: Vec<f32>,
}

/// Procedural volume source.
pub trait VolumeGenerator: Send + Sync {
    fn dimensions(&self) -> [usize; 3];
    fn spacing(&self) -> DVec3 {
        DVec3::ONE
    }
    /// Returns `dims[0] * dims[1] * dims[2]` samples.
    fn generate(&self) -> Vec<f32>;
}

impl Volume {
    pub fn new(dims: [usize; 3], spacing: DVec3, data: Vec<f32>) -> VizResult<Self> {
        let n = tpt_nova_viz_core::limits::checked_product(&dims)
            .filter(|&n| n <= tpt_nova_viz_core::limits::MAX_VOXELS)
            .ok_or_else(|| {
                VizError::Format(format!(
                    "volume {dims:?} is larger than {} voxels",
                    tpt_nova_viz_core::limits::MAX_VOXELS
                ))
            })?;
        if data.len() != n {
            return Err(VizError::Format(format!(
                "expected {n} samples, got {}",
                data.len()
            )));
        }
        if !spacing.cmpgt(DVec3::ZERO).all() {
            return Err(VizError::InvalidArgument(
                "voxel spacing must be positive".into(),
            ));
        }
        Ok(Self {
            dims,
            spacing,
            data,
        })
    }

    pub fn index(&self, x: usize, y: usize, z: usize) -> usize {
        x + self.dims[0] * (y + self.dims[1] * z)
    }

    pub fn get(&self, x: usize, y: usize, z: usize) -> f32 {
        self.data[self.index(x, y, z)]
    }

    /// World-space extent of the volume (voxel centres at `(i + 0.5) * spacing`).
    pub fn bounds(&self) -> tpt_nova_viz_core::Aabb {
        let size = DVec3::new(
            self.dims[0] as f64,
            self.dims[1] as f64,
            self.dims[2] as f64,
        ) * self.spacing;
        tpt_nova_viz_core::Aabb::new(DVec3::ZERO, size)
    }

    /// Trilinear sample at a world-space position (outside the volume returns `None`).
    pub fn sample(&self, p: DVec3) -> Option<f32> {
        let local = p / self.spacing - DVec3::splat(0.5);
        let max = DVec3::new(
            self.dims[0] as f64 - 1.0,
            self.dims[1] as f64 - 1.0,
            self.dims[2] as f64 - 1.0,
        );
        if local.cmplt(DVec3::splat(-0.5)).any() || (local - max).cmpgt(DVec3::splat(0.5)).any() {
            return None;
        }
        let c = local.clamp(DVec3::ZERO, max);
        let (x0, y0, z0) = (
            c.x.floor() as usize,
            c.y.floor() as usize,
            c.z.floor() as usize,
        );
        let x1 = (x0 + 1).min(self.dims[0] - 1);
        let y1 = (y0 + 1).min(self.dims[1] - 1);
        let z1 = (z0 + 1).min(self.dims[2] - 1);
        let (fx, fy, fz) = (
            (c.x - x0 as f64) as f32,
            (c.y - y0 as f64) as f32,
            (c.z - z0 as f64) as f32,
        );
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let c00 = lerp(self.get(x0, y0, z0), self.get(x1, y0, z0), fx);
        let c10 = lerp(self.get(x0, y1, z0), self.get(x1, y1, z0), fx);
        let c01 = lerp(self.get(x0, y0, z1), self.get(x1, y0, z1), fx);
        let c11 = lerp(self.get(x0, y1, z1), self.get(x1, y1, z1), fx);
        Some(lerp(lerp(c00, c10, fy), lerp(c01, c11, fy), fz))
    }

    pub fn min_max(&self) -> (f32, f32) {
        self.data
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                (lo.min(v), hi.max(v))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trilinear_sampling_interpolates() {
        let v = Volume::new([2, 1, 1], DVec3::splat(1.0), vec![0.0, 10.0]).unwrap();
        assert!((v.sample(DVec3::new(1.0, 0.5, 0.5)).unwrap() - 5.0).abs() < 1e-5);
        assert!(v.sample(DVec3::new(-2.0, 0.5, 0.5)).is_none());
        assert!(Volume::new([2, 2, 2], DVec3::ONE, vec![0.0]).is_err());
        assert!(Volume::new([1, 1, 1], DVec3::ZERO, vec![0.0]).is_err());
    }
}
