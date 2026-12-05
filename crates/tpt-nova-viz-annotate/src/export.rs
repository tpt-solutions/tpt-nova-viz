// SPDX-License-Identifier: MIT OR Apache-2.0
//! JSON and XML export of annotations.
use crate::{Annotation, AnnotationKind, AnnotationLayer};
use serde::{Deserialize, Serialize};
use tpt_nova_ecs::World;
use tpt_nova_viz_core::DVec3;

/// Export shape for one annotation (layer name included).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnnotationRecord {
    pub id: u64,
    pub layer: Option<String>,
    pub annotation: Annotation,
}

fn collect(world: &World) -> Vec<AnnotationRecord> {
    let layers: Vec<AnnotationLayer> = world
        .query_1::<AnnotationLayer>()
        .into_iter()
        .map(|(_, l)| l.clone())
        .collect();
    let mut records: Vec<AnnotationRecord> = world
        .query_1::<Annotation>()
        .into_iter()
        .map(|(_, a)| AnnotationRecord {
            id: a.id.0,
            layer: layers
                .iter()
                .find(|l| l.annotations.contains(&a.id))
                .map(|l| l.name.clone()),
            annotation: a.clone(),
        })
        .collect();
    records.sort_by_key(|r| r.id);
    records
}

/// All annotations as a pretty-printed JSON array, sorted by id.
pub fn export_json(world: &World) -> serde_json::Result<String> {
    serde_json::to_string_pretty(&collect(world))
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' && c != '\r' => {}
            c => out.push(c),
        }
    }
    out
}

fn point_xml(tag: &str, p: DVec3) -> String {
    format!(r#"<{tag} x="{}" y="{}" z="{}"/>"#, p.x, p.y, p.z)
}

/// All annotations as an XML document rooted at `<annotations>`.
pub fn export_xml(world: &World) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<annotations>\n");
    for r in collect(world) {
        let a = &r.annotation;
        let layer_attr = r
            .layer
            .as_deref()
            .map(|l| format!(" layer=\"{}\"", escape(l)))
            .unwrap_or_default();
        out.push_str(&format!(
            "  <annotation id=\"{}\" kind=\"{}\" visible=\"{}\" locked=\"{}\"{}>\n",
            a.id.0,
            a.kind.name(),
            a.visible,
            a.locked,
            layer_attr
        ));
        out.push_str(&format!("    <text>{}</text>\n", escape(&a.text)));
        out.push_str(&format!("    {}\n", point_xml("position", a.position)));
        match &a.kind {
            AnnotationKind::Text { billboard } => {
                out.push_str(&format!("    <billboard>{billboard}</billboard>\n"));
            }
            AnnotationKind::Arrow { target } | AnnotationKind::Callout { target, .. } => {
                out.push_str(&format!("    {}\n", point_xml("target", *target)));
            }
            AnnotationKind::Cloud { points } | AnnotationKind::Polyline { points } => {
                for p in points {
                    out.push_str(&format!("    {}\n", point_xml("point", *p)));
                }
            }
        }
        out.push_str("  </annotation>\n");
    }
    out.push_str("</annotations>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{add_layer, create_annotation, AnnotationStyle};

    #[test]
    fn json_and_xml_contain_annotation() {
        let mut w = World::new();
        let layer = add_layer(&mut w, "inspection");
        create_annotation(
            &mut w,
            layer,
            AnnotationKind::Cloud {
                points: vec![DVec3::X, DVec3::Y, DVec3::Z],
            },
            DVec3::new(0.001, 0.002, 0.003),
            "a < b & \"c\"",
            AnnotationStyle::default(),
        )
        .unwrap();
        let json = export_json(&w).unwrap();
        let records: Vec<AnnotationRecord> = serde_json::from_str(&json).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].layer.as_deref(), Some("inspection"));
        assert_eq!(
            records[0].annotation.position,
            DVec3::new(0.001, 0.002, 0.003)
        );

        let xml = export_xml(&w);
        assert!(xml.contains("a &lt; b &amp; &quot;c&quot;"));
        assert_eq!(xml.matches("<point ").count(), 3);
        assert!(xml.contains("layer=\"inspection\""));
    }
}
