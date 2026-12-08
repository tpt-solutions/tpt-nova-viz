// SPDX-License-Identifier: MIT OR Apache-2.0
//! CAD mesh parsing and assembly tools for tpt-nova-viz.
//!
//! Implemented: OBJ (with MTL), binary and ASCII STL, glTF 2.0 / GLB (triangle
//! primitives, node hierarchy, PBR materials), async parsing through the ECS, picking,
//! part isolation, exploded views, section clipping, metadata, and CPU material models.
//! STEP and IFC (mesh-level: tessellated faces and placements), and a CPU software renderer
//! (`render_model`, z-buffered, flat-shaded). B-rep tessellation and GPU rendering are not
//! implemented.

mod assembly;
mod brep;
mod bspline;
mod components;
mod diff;
mod explode;
mod gltf;
#[cfg(feature = "render")]
mod gpu_scene;
mod ifc;
mod material;
mod obj;
mod parser;
mod render;
mod section;
mod selection;
mod step;
mod stl;

pub use brep::{CadTessellationDriver, EarClipTessellator};
pub use components::{
    CadMaterial, CadMesh, CadMetadata, CadModel, CadNode, CadParts, CadSource, CadUnits,
};
pub use diff::{diff_models, AssemblyDiff, DiffTolerance};
pub use explode::{cad_explode_system, explode_offsets, CadExplode, ExplodeAnimation};
pub use gltf::{base64_decode, parse_gltf};
#[cfg(feature = "render")]
pub use gpu_scene::{cad_render_system, cad_scene, cad_world_scene};
pub use ifc::parse_ifc;
pub use material::{material_model, MaterialModel, PbrModel, PhongModel};
pub use obj::parse_obj;
pub use parser::{
    cad_parse_system, load_cad, parse_async, request_cad_load, CadFailure, CadParseQueue,
    CadParser, CadParserRegistry,
};
pub use render::render_model;
pub use section::{clip_model, plane_segments, SectionPlane};
pub use selection::{cad_select_system, pick, CadSelection, PickHit};
pub use step::parse_step;
pub use stl::parse_stl;
