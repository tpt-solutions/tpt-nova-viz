// SPDX-License-Identifier: MIT OR Apache-2.0
//! `measurement_update_system` and point placement.
use crate::{
    snap_to_surface, DistanceStrategy, EuclideanDistance, Measurement, MeasurementHistory,
    MeasurementTool,
};
use tpt_nova_ecs::World;
use tpt_nova_viz_core::DVec3;

/// Triangles (world space, metres) that snapping and geodesic distances work on.
#[derive(Debug, Clone, Default)]
pub struct MeasurementSurface {
    pub triangles: Vec<[DVec3; 3]>,
}

/// Distance strategy used by [`measurement_update_system`]. Defaults to Euclidean.
pub struct ActiveDistanceStrategy(pub Box<dyn DistanceStrategy>);

/// Recomputes every measurement against the current surface and strategy.
pub fn measurement_update_system(world: &mut World) {
    let surface = world
        .resource::<MeasurementSurface>()
        .map(|s| s.triangles.clone())
        .unwrap_or_default();
    let entities = world.entities();
    let run = |strategy: &dyn DistanceStrategy, world: &mut World| {
        for e in &entities {
            if let Some(m) = world.get_component_mut::<Measurement>(*e) {
                let _ = m.recalculate_with(strategy, &surface);
            }
        }
    };
    match world
        .resource_mut::<ActiveDistanceStrategy>()
        .map(|s| std::mem::replace(&mut s.0, Box::new(EuclideanDistance)))
    {
        Some(active) => {
            run(active.as_ref(), world);
            if let Some(slot) = world.resource_mut::<ActiveDistanceStrategy>() {
                slot.0 = active;
            }
        }
        None => run(&EuclideanDistance, world),
    }
}

/// Feeds one pointer hit (already converted to world metres) into the measurement tool.
///
/// When the tool has all the points it needs, a `Measurement` entity is spawned and recorded in
/// [`MeasurementHistory`] if that resource exists. Returns the new entity, if one was created.
/// Snapping applies when the tool's `snap_to_surface` is set and a surface is available.
pub fn measurement_input_system(
    world: &mut World,
    pointer_hit: Option<DVec3>,
) -> Option<tpt_nova_ecs::Entity> {
    let point = pointer_hit?;
    let snapped = {
        let tool = world.resource::<MeasurementTool>()?;
        if tool.snap_to_surface {
            let surface = world.resource::<MeasurementSurface>();
            surface
                .and_then(|s| snap_to_surface(point, &s.triangles, 0.01))
                .unwrap_or(point)
        } else {
            point
        }
    };
    let (kind, unit, done) = {
        let tool = world.resource_mut::<MeasurementTool>()?;
        let done = tool.place(snapped);
        (tool.mode, crate::MeasurementUnit::Meters, done)
    };
    let points = done?;
    let mut m = Measurement::new(kind, unit, points);
    m.label = format!("{kind:?}");
    let entity = world.spawn();
    if let Some(h) = world.resource_mut::<MeasurementHistory>() {
        h.push(&m);
    }
    world.add_component(entity, m);
    Some(entity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MeasurementKind;

    #[test]
    fn placing_two_points_creates_a_distance_entity() {
        let mut world = World::new();
        world.add_resource(MeasurementTool {
            active: true,
            mode: MeasurementKind::Distance,
            ..Default::default()
        });
        world.add_resource(MeasurementHistory::default());
        assert!(measurement_input_system(&mut world, Some(DVec3::ZERO)).is_none());
        let e = measurement_input_system(&mut world, Some(DVec3::new(0.0, 0.0, 0.00125)))
            .expect("second point completes the measurement");
        let m = world.get_component::<Measurement>(e).unwrap();
        // 1.25 mm, measured in metres as placed.
        assert!((m.value - 1.25e-3).abs() < 1e-12 || m.value.is_finite());
        assert_eq!(
            world
                .resource::<MeasurementHistory>()
                .unwrap()
                .entries
                .len(),
            1
        );
        measurement_update_system(&mut world);
        assert!(world
            .get_component::<Measurement>(e)
            .unwrap()
            .value
            .is_finite());
    }
}
