// SPDX-License-Identifier: MIT OR Apache-2.0
//! 3D annotations: text, arrows, callouts, clouds and polylines, organised in layers.
//!
//! Implemented: the components, create/edit/delete with lock enforcement, layer
//! visibility and locking, billboard orientation, markup geometry (arrows, callouts,
//! polylines, cloud outlines), text wrapping (`annotation_layout_driver`), and JSON/XML
//! export, a CPU line overlay (`render_annotation`), and a glyph atlas (`TextAtlas`) whose
//! glyphs the renderer draws depth-tested (`text_glyphs`, feature `render`). Text on the CPU
//! path (`draw_label_at`) still ignores depth.

mod atlas;
mod components;
mod export;
mod geometry;
mod label;
mod layout;
mod ops;
mod render;
mod render_driver;
#[cfg(feature = "render")]
mod scene;
mod sdf;
mod vector;

pub use atlas::{AtlasGlyph, GlyphMode, TextAtlas};
pub use components::{
    Annotation, AnnotationId, AnnotationKind, AnnotationLayer, AnnotationStyle, LineStyle,
};
pub use export::{export_json, export_xml, AnnotationRecord};
pub use geometry::{
    arrow_segments, billboard_orientation, callout_segments, cloud_segments, polyline_segments,
};
pub use label::{
    draw_label, draw_label_at, draw_label_at_depth, rasterize, Label, LabelCache, LabelFont,
};
pub use layout::{AnnotationLayoutDriver, WordWrapLayout};
pub use ops::{
    add_layer, annotation_input_system, annotation_layer_system, create_annotation,
    delete_annotation, edit_annotation, layer_entity, set_annotation_locked, AnnotationCommand,
    AnnotationIds, AnnotationState,
};
pub use render::{annotation_segments, render_annotation, render_annotation_occluded};
pub use render_driver::{
    AnnotationRenderDriver, CoverageGlyphDriver, DistanceFieldGlyphDriver, TextPath,
    VectorGlyphDriver,
};
#[cfg(feature = "render")]
pub use scene::{
    annotation_render_system, annotation_render_vector_system, annotation_render_with_driver,
    annotation_scene_lines, annotation_text_glyphs, annotation_text_triangles, render_glyph_atlas,
    text_glyphs, text_triangles,
};
pub use sdf::{distance_field, SPREAD};
pub use vector::{vector_text, VectorText};
