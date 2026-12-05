// SPDX-License-Identifier: MIT OR Apache-2.0
//! Camera ECS systems: input, fit, and the per-frame view update.
use crate::{damp, fit_distance, VizCamera, VizCameraMode};
use tpt_nova_ecs::{Entity, World};
use tpt_nova_viz_core::{Aabb, DVec2, DVec3, FrameTime, ViewParams};

/// Framebuffer size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

/// The camera entity that drives [`ViewParams`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveVizCamera(pub Entity);

/// One frame of already-mapped input. Consumed by [`viz_camera_input_system`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CameraInput {
    /// Orbit deltas (yaw, pitch) in radians.
    pub orbit: DVec2,
    /// Pan deltas in units of the camera distance.
    pub pan: DVec2,
    /// Zoom factor; `< 1` zooms in, `0` means no zoom.
    pub zoom: f64,
    /// Fly deltas: forward, right, up.
    pub fly: DVec3,
    /// Walk deltas: forward, right.
    pub walk: DVec2,
}

/// Request to frame `bounds`. The camera eases towards it in [`viz_camera_update_system`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraFitRequest {
    pub bounds: Aabb,
    /// 1.0 touches the edges; 1.1 leaves a 10% border.
    pub margin: f64,
}

/// Goal the camera is damping towards after a fit.
#[derive(Debug, Clone, Copy, PartialEq)]
struct CameraGoal {
    target: DVec3,
    distance: f64,
}

/// Damping rate (per second) for fit transitions.
const FIT_LAMBDA: f64 = 8.0;

/// Applies [`CameraInput`] to the active camera according to its mode.
pub fn viz_camera_input_system(world: &mut World) {
    let Some(entity) = world.resource::<ActiveVizCamera>().map(|a| a.0) else {
        return;
    };
    let input = match world.resource_mut::<CameraInput>() {
        Some(i) => std::mem::take(i),
        None => return,
    };
    let Some(cam) = world.get_component_mut::<VizCamera>(entity) else {
        return;
    };
    match cam.mode {
        VizCameraMode::Orbit => {
            cam.orbit(input.orbit.x, input.orbit.y);
            cam.pan(input.pan.x, input.pan.y);
            cam.zoom(zoom_factor(input.zoom));
        }
        VizCameraMode::Pan => {
            cam.pan(input.pan.x, input.pan.y);
            cam.zoom(zoom_factor(input.zoom));
        }
        VizCameraMode::Zoom => cam.zoom(zoom_factor(input.zoom)),
        VizCameraMode::Fly => cam.fly(input.fly.x, input.fly.y, input.fly.z),
        VizCameraMode::Walk => cam.walk(input.walk.x, input.walk.y),
        VizCameraMode::Orthographic => {
            cam.pan(input.pan.x, input.pan.y);
            let f = zoom_factor(input.zoom);
            if f != 1.0 {
                cam.ortho_scale = (cam.ortho_scale * f).max(1e-9);
            }
        }
    }
}

fn zoom_factor(z: f64) -> f64 {
    if z > 0.0 && z.is_finite() {
        z
    } else {
        1.0
    }
}

/// Starts a damped transition that frames `request.bounds`. Resolved by the update system.
pub fn viz_camera_fit_system(world: &mut World) {
    let Some(entity) = world.resource::<ActiveVizCamera>().map(|a| a.0) else {
        return;
    };
    let Some(request) = world.remove_resource::<CameraFitRequest>() else {
        return;
    };
    let Some(cam) = world.get_component::<VizCamera>(entity) else {
        return;
    };
    if request.bounds.is_empty() {
        return;
    }
    let distance = fit_distance(&request.bounds, cam.fov, request.margin)
        .clamp(cam.constraints.min_distance, cam.constraints.max_distance);
    world.add_resource(CameraGoal {
        target: request.bounds.center(),
        distance,
    });
}

/// Recomputes [`ViewParams`] for the active camera, easing towards any fit goal first.
pub fn viz_camera_update_system(world: &mut World) {
    let Some(entity) = world.resource::<ActiveVizCamera>().map(|a| a.0) else {
        return;
    };
    let dt = world
        .resource::<FrameTime>()
        .map(|t| t.seconds as f64)
        .unwrap_or(1.0 / 60.0);
    let viewport = world.resource::<Viewport>().copied().unwrap_or(Viewport {
        width: 1280,
        height: 720,
    });
    let goal = world.resource::<CameraGoal>().copied();
    let mut settled = false;
    if let Some(cam) = world.get_component_mut::<VizCamera>(entity) {
        if let Some(g) = goal {
            cam.target = cam.target + (g.target - cam.target) * (1.0 - (-FIT_LAMBDA * dt).exp());
            cam.distance = damp(cam.distance, g.distance, FIT_LAMBDA, dt);
            settled =
                (cam.target - g.target).length() < 1e-9 && (cam.distance - g.distance).abs() < 1e-9;
            if settled {
                cam.target = g.target;
                cam.distance = g.distance;
            }
        }
        cam.apply_constraints();
    }
    if settled {
        world.remove_resource::<CameraGoal>();
    }
    let Some(cam) = world.get_component::<VizCamera>(entity) else {
        return;
    };
    let aspect = viewport.width as f64 / viewport.height.max(1) as f64;
    let view = ViewParams {
        eye: cam.eye(),
        view_proj: cam.view_proj(aspect),
        fov_y: cam.fov,
        viewport_height_px: viewport.height as f32,
    };
    world.add_resource(view);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_nova_viz_core::DVec3;

    fn setup() -> (World, Entity) {
        let mut w = World::new();
        let e = w.spawn();
        w.add_component(e, VizCamera::default());
        w.add_resource(ActiveVizCamera(e));
        w.add_resource(Viewport {
            width: 800,
            height: 600,
        });
        w.add_resource(CameraInput::default());
        w.add_resource(FrameTime {
            seconds: 1.0 / 60.0,
        });
        (w, e)
    }

    #[test]
    fn input_orbits_and_update_publishes_view() {
        let (mut w, e) = setup();
        let before = w.get_component::<VizCamera>(e).unwrap().yaw;
        *w.resource_mut::<CameraInput>().unwrap() = CameraInput {
            orbit: DVec2::new(0.5, 0.0),
            ..Default::default()
        };
        viz_camera_input_system(&mut w);
        assert!((w.get_component::<VizCamera>(e).unwrap().yaw - before - 0.5).abs() < 1e-12);
        assert_eq!(
            *w.resource::<CameraInput>().unwrap(),
            CameraInput::default()
        );
        viz_camera_update_system(&mut w);
        let view = w.resource::<ViewParams>().unwrap();
        assert!(view.eye.is_finite());
        assert_eq!(view.viewport_height_px, 600.0);
    }

    #[test]
    fn fit_eases_to_bounds() {
        let (mut w, e) = setup();
        let b = Aabb::new(
            DVec3::new(100.0, 100.0, 100.0),
            DVec3::new(101.0, 101.0, 101.0),
        );
        w.add_resource(CameraFitRequest {
            bounds: b,
            margin: 1.0,
        });
        viz_camera_fit_system(&mut w);
        for _ in 0..600 {
            viz_camera_update_system(&mut w);
        }
        let cam = w.get_component::<VizCamera>(e).unwrap();
        assert!((cam.target - b.center()).length() < 1e-6);
        assert!(
            w.resource::<CameraGoal>().is_none(),
            "goal should settle and clear"
        );
    }
}
