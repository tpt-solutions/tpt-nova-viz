// SPDX-License-Identifier: MIT OR Apache-2.0
//! Distance calculation strategies and the `measurement_calc_driver` hot-swap driver.
use crate::calc::MeasureError;
use crate::{Measurement, MeasurementSurface};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use tpt_nova_drivers::{
    CapabilitySet, Driver, DriverContext, DriverError, DriverId, DriverVersion,
};
use tpt_nova_ecs::{ComponentTypeId, World};
use tpt_nova_viz_core::DVec3;

/// How the distance between two points is measured.
pub trait DistanceStrategy: Send + Sync {
    fn name(&self) -> &'static str;
    /// Distance from `a` to `b`. `surface` is the triangle set for surface-based rules.
    fn distance(&self, a: DVec3, b: DVec3, surface: &[[DVec3; 3]]) -> Result<f64, MeasureError>;
}

/// Straight-line distance.
#[derive(Debug, Clone, Copy, Default)]
pub struct EuclideanDistance;

impl DistanceStrategy for EuclideanDistance {
    fn name(&self) -> &'static str {
        "euclidean"
    }

    fn distance(&self, a: DVec3, b: DVec3, _surface: &[[DVec3; 3]]) -> Result<f64, MeasureError> {
        if !a.is_finite() || !b.is_finite() {
            return Err(MeasureError::Degenerate("non-finite point"));
        }
        Ok((b - a).length())
    }
}

/// Shortest path along the mesh edge graph, entering and leaving through the nearest
/// vertices. This is an upper bound on the true surface distance: it cannot cut across
/// faces. Use it when the surface is densely tessellated.
#[derive(Debug, Clone, Copy, Default)]
pub struct GeodesicDistance;

#[derive(PartialEq)]
struct HeapItem(f64, usize);
impl Eq for HeapItem {}
impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap on distance.
        other.0.total_cmp(&self.0)
    }
}

fn nearest_vertex(verts: &[DVec3], p: DVec3) -> Option<usize> {
    verts
        .iter()
        .enumerate()
        .min_by(|a, b| {
            (*a.1 - p)
                .length_squared()
                .total_cmp(&(*b.1 - p).length_squared())
        })
        .map(|(i, _)| i)
}

impl DistanceStrategy for GeodesicDistance {
    fn name(&self) -> &'static str {
        "geodesic"
    }

    fn distance(&self, a: DVec3, b: DVec3, surface: &[[DVec3; 3]]) -> Result<f64, MeasureError> {
        if surface.is_empty() {
            return Err(MeasureError::NoSurface);
        }
        // Deduplicate vertices by exact position and collect edges.
        let mut index: HashMap<[u64; 3], usize> = HashMap::new();
        let mut verts: Vec<DVec3> = Vec::new();
        let mut id_of = |p: DVec3, verts: &mut Vec<DVec3>| -> usize {
            let key = [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
            *index.entry(key).or_insert_with(|| {
                verts.push(p);
                verts.len() - 1
            })
        };
        let mut adj: Vec<Vec<(usize, f64)>> = Vec::new();
        for tri in surface {
            let ids = tri.map(|p| id_of(p, &mut verts));
            adj.resize(verts.len(), Vec::new());
            for k in 0..3 {
                let (i, j) = (ids[k], ids[(k + 1) % 3]);
                if i != j {
                    let w = (verts[j] - verts[i]).length();
                    adj[i].push((j, w));
                    adj[j].push((i, w));
                }
            }
        }
        let va = nearest_vertex(&verts, a).ok_or(MeasureError::NoSurface)?;
        let vb = nearest_vertex(&verts, b).ok_or(MeasureError::NoSurface)?;
        let direct = (a - verts[va]).length() + (b - verts[vb]).length();
        if va == vb {
            return Ok(direct);
        }
        let mut dist = vec![f64::INFINITY; verts.len()];
        dist[va] = 0.0;
        let mut heap = BinaryHeap::new();
        heap.push(HeapItem(0.0, va));
        while let Some(HeapItem(d, u)) = heap.pop() {
            if u == vb {
                break;
            }
            if d > dist[u] {
                continue;
            }
            for &(v, w) in &adj[u] {
                let nd = d + w;
                if nd < dist[v] {
                    dist[v] = nd;
                    heap.push(HeapItem(nd, v));
                }
            }
        }
        if !dist[vb].is_finite() {
            // Disconnected surface pieces: fall back to the straight line.
            return Ok((b - a).length());
        }
        Ok(dist[vb] + (a - verts[va]).length() + (b - verts[vb]).length())
    }
}

/// Hot-swappable driver that recalculates every [`Measurement`] with its strategy.
///
/// Register several versions with `tpt_nova_drivers::DriverRegistry` and activate the one
/// wanted; the registry guarantees a single active version per component.
pub struct MeasurementCalcDriver {
    id: DriverId,
    version: DriverVersion,
    strategy: Box<dyn DistanceStrategy>,
}

impl MeasurementCalcDriver {
    pub fn new(
        id: &str,
        version: DriverVersion,
        strategy: Box<dyn DistanceStrategy>,
    ) -> Result<Self, DriverError> {
        Ok(Self {
            id: DriverId::new(id)?,
            version,
            strategy,
        })
    }

    pub fn strategy_name(&self) -> &'static str {
        self.strategy.name()
    }
}

impl Driver for MeasurementCalcDriver {
    fn id(&self) -> DriverId {
        self.id.clone()
    }

    fn version(&self) -> DriverVersion {
        self.version
    }

    fn component(&self) -> ComponentTypeId {
        ComponentTypeId::of::<Measurement>()
    }

    fn requested_capabilities(&self) -> CapabilitySet {
        CapabilitySet::empty()
    }

    fn update(&self, _ctx: &DriverContext, world: &mut World) -> Result<(), DriverError> {
        let surface = world
            .resource::<MeasurementSurface>()
            .map(|s| s.triangles.clone())
            .unwrap_or_default();
        for entity in world.entities() {
            if let Some(m) = world.get_component_mut::<Measurement>(entity) {
                // Invalid points leave `value` as NaN; that is the reported state, not a driver failure.
                let _ = m.recalculate_with(self.strategy.as_ref(), &surface);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geodesic_wraps_around_a_fold() {
        // Two unit squares meeting at a right angle along the edge x = 1, y = 0.
        let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
        let surface = [
            [v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(1.0, 0.0, 1.0)],
            [v(0.0, 0.0, 0.0), v(1.0, 0.0, 1.0), v(0.0, 0.0, 1.0)],
            [v(1.0, 0.0, 0.0), v(1.0, 1.0, 0.0), v(1.0, 1.0, 1.0)],
            [v(1.0, 0.0, 0.0), v(1.0, 1.0, 1.0), v(1.0, 0.0, 1.0)],
        ];
        let a = v(0.0, 0.0, 0.0);
        let b = v(1.0, 1.0, 0.0);
        let straight = EuclideanDistance.distance(a, b, &surface).unwrap();
        let geo = GeodesicDistance.distance(a, b, &surface).unwrap();
        assert!((straight - 2f64.sqrt()).abs() < 1e-12);
        assert!((geo - 2.0).abs() < 1e-12, "geo={geo}");
        // Points on one flat face are not affected by the fold.
        let flat = GeodesicDistance
            .distance(v(0.0, 0.0, 0.0), v(1.0, 0.0, 1.0), &surface)
            .unwrap();
        assert!((flat - 2f64.sqrt()).abs() < 1e-12);
    }

    #[test]
    fn geodesic_without_surface_errors() {
        assert!(GeodesicDistance
            .distance(DVec3::ZERO, DVec3::X, &[])
            .is_err());
    }
}
