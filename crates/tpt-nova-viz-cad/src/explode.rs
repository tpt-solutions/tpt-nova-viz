// SPDX-License-Identifier: MIT OR Apache-2.0
//! Exploded-view offsets and their animation.
use crate::CadModel;
use tpt_nova_ecs::{Entity, World};
use tpt_nova_viz_core::{DVec3, FrameTime, Vec3};

/// Per-node translation that moves each part away from the model centre.
///
/// `factor` in `0..=1` scales the displacement; at 1 a part at the model's edge moves
/// by half the model diagonal. Parts that already sit at the centre do not move.
pub fn explode_offsets(model: &CadModel, factor: f32) -> Vec<Vec3> {
    let center = model.bounds.center();
    let reach = model.bounds.diagonal() * 0.5 * factor as f64;
    let mut out = vec![Vec3::ZERO; model.nodes.len()];
    for (i, node) in model.nodes.iter().enumerate() {
        let bounds = node
            .meshes
            .iter()
            .fold(tpt_nova_viz_core::Aabb::EMPTY, |acc, &m| {
                acc.union(&model.meshes[m].world_bounds())
            });
        if bounds.is_empty() {
            continue;
        }
        let dir: DVec3 = bounds.center() - center;
        if let Some(unit) = dir.try_normalize() {
            // Scale by how far the part sits from the centre so nearer parts move less.
            let dist = dir.length() / model.bounds.diagonal().max(f64::EPSILON);
            out[i] = (unit * reach * dist.min(1.0) * 2.0).as_vec3();
        }
    }
    out
}

/// Animates the explode factor towards a target with smoothstep easing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExplodeAnimation {
    pub target: f32,
    /// Position along the animation in `0..=1`, before easing.
    progress: f32,
    /// Seconds for a full 0→1 transition.
    pub duration: f32,
}

impl Default for ExplodeAnimation {
    fn default() -> Self {
        Self {
            target: 0.0,
            progress: 0.0,
            duration: 0.5,
        }
    }
}

impl ExplodeAnimation {
    pub fn set_target(&mut self, target: f32) {
        self.target = target.clamp(0.0, 1.0);
    }

    /// Advances by `dt` seconds and returns the eased factor.
    pub fn step(&mut self, dt: f32) -> f32 {
        let goal = self.target;
        let rate = if self.duration > 0.0 {
            1.0 / self.duration
        } else {
            f32::INFINITY
        };
        let delta = (goal - self.progress).clamp(-rate * dt, rate * dt);
        self.progress = if goal > self.progress {
            (self.progress + delta.max(0.0)).min(goal)
        } else {
            (self.progress + delta.min(0.0)).max(goal)
        };
        self.eased()
    }

    pub fn eased(&self) -> f32 {
        let t = self.progress.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    pub fn is_settled(&self) -> bool {
        (self.progress - self.target).abs() < 1e-6
    }
}

/// World resource for the exploded view of one model.
#[derive(Debug, Clone, Default)]
pub struct CadExplode {
    pub entity: Option<Entity>,
    pub animation: ExplodeAnimation,
    /// Current per-node offsets, recomputed by [`cad_explode_system`].
    pub offsets: Vec<Vec3>,
}

/// Advances the explode animation by [`FrameTime`] and refreshes per-node offsets.
pub fn cad_explode_system(world: &mut World) {
    let dt = world
        .resource::<FrameTime>()
        .map(|t| t.seconds)
        .unwrap_or(0.0);
    let Some(state) = world.resource::<CadExplode>().cloned() else {
        return;
    };
    let Some(entity) = state.entity else {
        return;
    };
    let mut anim = state.animation;
    let factor = anim.step(dt);
    let offsets = world
        .get_component::<CadModel>(entity)
        .map(|m| explode_offsets(m, factor))
        .unwrap_or_default();
    if let Some(s) = world.resource_mut::<CadExplode>() {
        s.animation = anim;
        s.offsets = offsets;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animation_reaches_target_and_eases() {
        let mut a = ExplodeAnimation::default();
        a.set_target(1.0);
        let first = a.step(0.1);
        assert!(first > 0.0 && first < 0.5);
        for _ in 0..10 {
            a.step(0.1);
        }
        assert!(a.is_settled());
        assert!((a.eased() - 1.0).abs() < 1e-6);
        a.set_target(0.0);
        a.step(10.0);
        assert_eq!(a.eased(), 0.0);
    }
}
