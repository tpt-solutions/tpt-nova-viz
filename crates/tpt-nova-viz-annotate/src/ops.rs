// SPDX-License-Identifier: MIT OR Apache-2.0
//! Create, edit and delete with lock enforcement; layer state; the input command entry point.
use crate::{Annotation, AnnotationId, AnnotationKind, AnnotationLayer, AnnotationStyle};
use std::collections::HashSet;
use std::fmt;
use tpt_nova_ecs::{Entity, World};
use tpt_nova_viz_core::DVec3;

/// Errors from annotation operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnnotationError {
    NotFound(AnnotationId),
    /// The annotation or its layer is locked.
    Locked(AnnotationId),
    LayerNotFound,
}

impl fmt::Display for AnnotationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnnotationError::NotFound(id) => write!(f, "annotation {} not found", id.0),
            AnnotationError::Locked(id) => write!(f, "annotation {} is locked", id.0),
            AnnotationError::LayerNotFound => write!(f, "layer not found"),
        }
    }
}

impl std::error::Error for AnnotationError {}

/// Monotonic id source; insert as a world resource (created on demand).
#[derive(Debug, Clone, Default)]
pub struct AnnotationIds {
    next: u64,
}

impl AnnotationIds {
    fn allocate(&mut self) -> AnnotationId {
        self.next += 1;
        AnnotationId(self.next)
    }
}

/// Effective per-frame state after layer rules are applied.
#[derive(Debug, Clone, Default)]
pub struct AnnotationState {
    /// Annotations that should be drawn.
    pub visible: HashSet<AnnotationId>,
    /// Annotations that may be edited or deleted.
    pub editable: HashSet<AnnotationId>,
}

fn ids(world: &mut World) -> AnnotationId {
    if let Some(ids) = world.resource_mut::<AnnotationIds>() {
        return ids.allocate();
    }
    // First use in this world: insert the counter and allocate from it directly, so no
    // lookup can fail after the insert.
    let mut ids = AnnotationIds::default();
    let id = ids.allocate();
    world.add_resource(ids);
    id
}

/// Creates an empty layer and returns its entity.
pub fn add_layer(world: &mut World, name: &str) -> Entity {
    let e = world.spawn();
    world.add_component(
        e,
        AnnotationLayer {
            name: name.to_string(),
            annotations: Vec::new(),
            visible: true,
            locked: false,
        },
    );
    e
}

/// Finds the entity of the annotation with `id`.
fn annotation_entity(world: &World, id: AnnotationId) -> Option<Entity> {
    world
        .query_1::<Annotation>()
        .into_iter()
        .find(|(_, a)| a.id == id)
        .map(|(e, _)| e)
}

/// Finds a layer entity by name.
pub fn layer_entity(world: &World, name: &str) -> Option<Entity> {
    world
        .query_1::<AnnotationLayer>()
        .into_iter()
        .find(|(_, l)| l.name == name)
        .map(|(e, _)| e)
}

/// Creates an annotation in `layer`.
pub fn create_annotation(
    world: &mut World,
    layer: Entity,
    kind: AnnotationKind,
    position: DVec3,
    text: &str,
    style: AnnotationStyle,
) -> Result<AnnotationId, AnnotationError> {
    let id = ids(world);
    {
        let l = world
            .get_component_mut::<AnnotationLayer>(layer)
            .ok_or(AnnotationError::LayerNotFound)?;
        if l.locked {
            return Err(AnnotationError::Locked(id));
        }
        l.annotations.push(id);
    }
    let e = world.spawn();
    world.add_component(
        e,
        Annotation {
            id,
            kind,
            position,
            text: text.to_string(),
            style,
            visible: true,
            locked: false,
        },
    );
    Ok(id)
}

/// Applies `edit` to an annotation unless it or its layer is locked.
pub fn edit_annotation(
    world: &mut World,
    id: AnnotationId,
    edit: impl FnOnce(&mut Annotation),
) -> Result<(), AnnotationError> {
    let e = annotation_entity(world, id).ok_or(AnnotationError::NotFound(id))?;
    if is_locked(world, e, id)? {
        return Err(AnnotationError::Locked(id));
    }
    let a = world
        .get_component_mut::<Annotation>(e)
        .ok_or(AnnotationError::NotFound(id))?;
    edit(a);
    Ok(())
}

/// Locks or unlocks an annotation. This is the only operation allowed on a locked annotation,
/// so that it can be unlocked again.
pub fn set_annotation_locked(
    world: &mut World,
    id: AnnotationId,
    locked: bool,
) -> Result<(), AnnotationError> {
    let e = annotation_entity(world, id).ok_or(AnnotationError::NotFound(id))?;
    let a = world
        .get_component_mut::<Annotation>(e)
        .ok_or(AnnotationError::NotFound(id))?;
    a.locked = locked;
    Ok(())
}

/// Deletes an annotation and removes it from its layer. Respects locks.
pub fn delete_annotation(world: &mut World, id: AnnotationId) -> Result<(), AnnotationError> {
    let e = annotation_entity(world, id).ok_or(AnnotationError::NotFound(id))?;
    if is_locked(world, e, id)? {
        return Err(AnnotationError::Locked(id));
    }
    world.despawn(e);
    let layers: Vec<Entity> = world
        .query_1::<AnnotationLayer>()
        .into_iter()
        .map(|(e, _)| e)
        .collect();
    for le in layers {
        if let Some(l) = world.get_component_mut::<AnnotationLayer>(le) {
            l.annotations.retain(|&a| a != id);
        }
    }
    Ok(())
}

/// Whether the annotation at `e` is locked directly or through its layer.
fn is_locked(world: &World, e: Entity, id: AnnotationId) -> Result<bool, AnnotationError> {
    let own = world
        .get_component::<Annotation>(e)
        .ok_or(AnnotationError::NotFound(id))?
        .locked;
    if own {
        return Ok(true);
    }
    Ok(world
        .query_1::<AnnotationLayer>()
        .into_iter()
        .any(|(_, l)| l.locked && l.annotations.contains(&id)))
}

/// Recomputes [`AnnotationState`] from annotation and layer flags.
pub fn annotation_layer_system(world: &mut World) {
    let layers: Vec<AnnotationLayer> = world
        .query_1::<AnnotationLayer>()
        .into_iter()
        .map(|(_, l)| l.clone())
        .collect();
    let mut state = AnnotationState::default();
    for (_, a) in world.query_1::<Annotation>() {
        let layer = layers.iter().find(|l| l.annotations.contains(&a.id));
        let layer_visible = layer.is_none_or(|l| l.visible);
        let layer_locked = layer.is_some_and(|l| l.locked);
        if a.visible && layer_visible {
            state.visible.insert(a.id);
        }
        if !a.locked && !layer_locked {
            state.editable.insert(a.id);
        }
    }
    world.add_resource(state);
}

/// A pointer or UI command for the annotation tools.
#[derive(Debug, Clone, PartialEq)]
pub enum AnnotationCommand {
    Create {
        layer: Entity,
        kind: AnnotationKind,
        position: DVec3,
        text: String,
        style: AnnotationStyle,
    },
    SetText {
        id: AnnotationId,
        text: String,
    },
    Move {
        id: AnnotationId,
        position: DVec3,
    },
    Delete {
        id: AnnotationId,
    },
}

/// Executes one command. Returns the id of a newly created annotation, if any.
pub fn annotation_input_system(
    world: &mut World,
    command: AnnotationCommand,
) -> Result<Option<AnnotationId>, AnnotationError> {
    match command {
        AnnotationCommand::Create {
            layer,
            kind,
            position,
            text,
            style,
        } => create_annotation(world, layer, kind, position, &text, style).map(Some),
        AnnotationCommand::SetText { id, text } => {
            edit_annotation(world, id, |a| a.text = text).map(|_| None)
        }
        AnnotationCommand::Move { id, position } => {
            edit_annotation(world, id, |a| a.position = position).map(|_| None)
        }
        AnnotationCommand::Delete { id } => delete_annotation(world, id).map(|_| None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LineStyle;

    fn text_kind() -> AnnotationKind {
        AnnotationKind::Text { billboard: true }
    }

    #[test]
    fn create_edit_lock_delete_cycle() {
        let mut w = World::new();
        let layer = add_layer(&mut w, "defects");
        let id = create_annotation(
            &mut w,
            layer,
            text_kind(),
            DVec3::X,
            "crack",
            AnnotationStyle::default(),
        )
        .unwrap();
        edit_annotation(&mut w, id, |a| a.text = "crack 0.3 mm".into()).unwrap();

        // Lock the annotation: edit and delete are refused.
        set_annotation_locked(&mut w, id, true).unwrap();
        assert_eq!(
            edit_annotation(&mut w, id, |a| a.text.clear()),
            Err(AnnotationError::Locked(id))
        );
        assert_eq!(
            delete_annotation(&mut w, id),
            Err(AnnotationError::Locked(id))
        );
        set_annotation_locked(&mut w, id, false).unwrap();

        // Locking the layer also blocks edits.
        w.get_component_mut::<AnnotationLayer>(layer)
            .unwrap()
            .locked = true;
        assert!(edit_annotation(&mut w, id, |_| {}).is_err());
        w.get_component_mut::<AnnotationLayer>(layer)
            .unwrap()
            .locked = false;

        delete_annotation(&mut w, id).unwrap();
        assert!(w
            .get_component::<AnnotationLayer>(layer)
            .unwrap()
            .annotations
            .is_empty());
        assert_eq!(
            delete_annotation(&mut w, id),
            Err(AnnotationError::NotFound(id))
        );
    }

    #[test]
    fn layer_visibility_and_editability_state() {
        let mut w = World::new();
        let a_layer = add_layer(&mut w, "a");
        let b_layer = add_layer(&mut w, "b");
        let style = AnnotationStyle::default();
        let a = create_annotation(&mut w, a_layer, text_kind(), DVec3::ZERO, "a", style).unwrap();
        let b = create_annotation(
            &mut w,
            b_layer,
            AnnotationKind::Arrow { target: DVec3::X },
            DVec3::Y,
            "b",
            style,
        )
        .unwrap();
        w.get_component_mut::<AnnotationLayer>(b_layer)
            .unwrap()
            .visible = false;
        w.get_component_mut::<AnnotationLayer>(a_layer)
            .unwrap()
            .locked = true;
        annotation_layer_system(&mut w);
        let state = w.resource::<AnnotationState>().unwrap();
        assert!(state.visible.contains(&a) && !state.visible.contains(&b));
        assert!(!state.editable.contains(&a) && state.editable.contains(&b));
    }

    #[test]
    fn input_commands_route_to_operations() {
        let mut w = World::new();
        let layer = add_layer(&mut w, "notes");
        let id = annotation_input_system(
            &mut w,
            AnnotationCommand::Create {
                layer,
                kind: AnnotationKind::Callout {
                    target: DVec3::ONE,
                    line_style: LineStyle::Solid,
                },
                position: DVec3::ZERO,
                text: "hi".into(),
                style: AnnotationStyle::default(),
            },
        )
        .unwrap()
        .unwrap();
        annotation_input_system(
            &mut w,
            AnnotationCommand::Move {
                id,
                position: DVec3::Z,
            },
        )
        .unwrap();
        annotation_input_system(
            &mut w,
            AnnotationCommand::SetText {
                id,
                text: "moved".into(),
            },
        )
        .unwrap();
        let found = w
            .query_1::<Annotation>()
            .into_iter()
            .next()
            .unwrap()
            .1
            .clone();
        assert_eq!(found.position, DVec3::Z);
        assert_eq!(found.text, "moved");
        annotation_input_system(&mut w, AnnotationCommand::Delete { id }).unwrap();
        assert!(w.query_1::<Annotation>().is_empty());
    }
}
