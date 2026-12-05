// SPDX-License-Identifier: MIT OR Apache-2.0
//! `measurement_calc_driver` hot-swap through the real tpt-nova-drivers registry.
use std::sync::Arc;
use tpt_nova_drivers::{CapabilitySet, DriverContext, DriverRegistry, DriverVersion};
use tpt_nova_ecs::{ComponentTypeId, World};
use tpt_nova_viz::core::DVec3;
use tpt_nova_viz::measure::{
    EuclideanDistance, GeodesicDistance, Measurement, MeasurementCalcDriver, MeasurementKind,
    MeasurementSurface, MeasurementUnit,
};

/// Two unit squares folded 90° along x = 1 (see the geodesic unit test).
fn folded_surface() -> Vec<[DVec3; 3]> {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    vec![
        [v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(1.0, 0.0, 1.0)],
        [v(0.0, 0.0, 0.0), v(1.0, 0.0, 1.0), v(0.0, 0.0, 1.0)],
        [v(1.0, 0.0, 0.0), v(1.0, 1.0, 0.0), v(1.0, 1.0, 1.0)],
        [v(1.0, 0.0, 0.0), v(1.0, 1.0, 1.0), v(1.0, 0.0, 1.0)],
    ]
}

fn value_under(registry: &DriverRegistry, world: &mut World) -> f64 {
    let comp = ComponentTypeId::of::<Measurement>();
    let driver = registry.active(comp).expect("a driver is active");
    driver
        .update(&DriverContext::new(0, 0.016, CapabilitySet::empty()), world)
        .expect("driver update succeeds");
    let entity = world.entities()[0];
    world.get_component::<Measurement>(entity).unwrap().value
}

#[test]
fn measurement_driver_hot_swaps_between_euclidean_and_geodesic() {
    let registry = DriverRegistry::new();
    let euclid = MeasurementCalcDriver::new(
        "measurement_calc",
        DriverVersion::new(1, 0, 0),
        Box::new(EuclideanDistance),
    )
    .unwrap();
    let geodesic = MeasurementCalcDriver::new(
        "measurement_calc",
        DriverVersion::new(1, 1, 0),
        Box::new(GeodesicDistance),
    )
    .unwrap();
    assert_eq!(euclid.strategy_name(), "euclidean");
    registry.register(Arc::new(euclid)).unwrap();
    registry.register(Arc::new(geodesic)).unwrap();

    let comp = ComponentTypeId::of::<Measurement>();
    registry
        .activate(comp, DriverVersion::new(1, 0, 0))
        .unwrap();

    let mut world = World::new();
    let e = world.spawn();
    let m = Measurement::new(
        MeasurementKind::Distance,
        MeasurementUnit::Meters,
        vec![DVec3::ZERO, DVec3::new(1.0, 1.0, 0.0)],
    );
    world.add_component(e, m);
    world.add_resource(MeasurementSurface {
        triangles: folded_surface(),
    });

    let straight = value_under(&registry, &mut world);
    assert!(
        (straight - 2f64.sqrt()).abs() < 1e-12,
        "straight={straight}"
    );

    // Swap the active version: no restart, and the next update uses the new rule.
    registry
        .activate(comp, DriverVersion::new(1, 1, 0))
        .unwrap();
    let geo = value_under(&registry, &mut world);
    assert!((geo - 2.0).abs() < 1e-12, "geo={geo}");

    // Roll back to the previous version.
    registry.rollback(comp).unwrap();
    let back = value_under(&registry, &mut world);
    assert!((back - 2f64.sqrt()).abs() < 1e-12);
}
