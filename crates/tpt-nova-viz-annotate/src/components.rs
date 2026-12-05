// SPDX-License-Identifier: MIT OR Apache-2.0
use serde::{Deserialize, Serialize};
use tpt_nova_ecs::Component;
use tpt_nova_viz_core::{Color, DVec3};

/// Stable identifier of an annotation, unique within a world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AnnotationId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LineStyle {
    Solid,
    Dashed,
    Dotted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AnnotationKind {
    Text {
        billboard: bool,
    },
    Arrow {
        target: DVec3,
    },
    Callout {
        target: DVec3,
        line_style: LineStyle,
    },
    Cloud {
        points: Vec<DVec3>,
    },
    Polyline {
        points: Vec<DVec3>,
    },
}

impl AnnotationKind {
    pub fn name(&self) -> &'static str {
        match self {
            AnnotationKind::Text { .. } => "text",
            AnnotationKind::Arrow { .. } => "arrow",
            AnnotationKind::Callout { .. } => "callout",
            AnnotationKind::Cloud { .. } => "cloud",
            AnnotationKind::Polyline { .. } => "polyline",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnnotationStyle {
    #[serde(with = "color_serde")]
    pub color: Color,
    pub font_size: f32,
    pub line_width: f32,
    pub opacity: f32,
}

impl Default for AnnotationStyle {
    fn default() -> Self {
        Self {
            color: Color::rgb(1.0, 0.85, 0.1),
            font_size: 14.0,
            line_width: 2.0,
            opacity: 1.0,
        }
    }
}

/// Colours serialise as `[r, g, b, a]`.
mod color_serde {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use tpt_nova_viz_core::Color;

    pub fn serialize<S: Serializer>(c: &Color, s: S) -> Result<S::Ok, S::Error> {
        [c.r, c.g, c.b, c.a].serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Color, D::Error> {
        let [r, g, b, a] = <[f32; 4]>::deserialize(d)?;
        Ok(Color::rgba(r, g, b, a))
    }
}

/// An annotation attached to an entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: AnnotationId,
    pub kind: AnnotationKind,
    pub position: DVec3,
    pub text: String,
    pub style: AnnotationStyle,
    pub visible: bool,
    /// Locked annotations cannot be edited or deleted until unlocked.
    pub locked: bool,
}

impl Component for Annotation {}

/// A named group of annotations. Lives on its own entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnnotationLayer {
    pub name: String,
    pub annotations: Vec<AnnotationId>,
    pub visible: bool,
    pub locked: bool,
}

impl Component for AnnotationLayer {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_names_and_serde_round_trip() {
        let k = AnnotationKind::Callout {
            target: DVec3::X,
            line_style: LineStyle::Dashed,
        };
        assert_eq!(k.name(), "callout");
        let json = serde_json::to_string(&k).unwrap();
        let back: AnnotationKind = serde_json::from_str(&json).unwrap();
        assert_eq!(back, k);
        let s = AnnotationStyle::default();
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<AnnotationStyle>(&j).unwrap(), s);
    }
}
