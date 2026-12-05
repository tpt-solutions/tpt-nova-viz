// SPDX-License-Identifier: MIT OR Apache-2.0
//! CAD mesh parsing and assembly tools for tpt-nova-viz.
//!
//! Implemented: OBJ (with MTL), binary and ASCII STL, glTF 2.0 / GLB (triangle
//! primitives, node hierarchy, PBR materials), async parsing through the ECS, picking,
//! part isolation, exploded views, section clipping, metadata, and CPU material models.
//! STEP, IFC and B-rep tessellation are not implemented, and nothing here draws to a GPU.

mod components;
mod explode;
mod gltf;
mod material;
mod obj;
mod parser;
mod section;
mod selection;
mod stl;

pub use components::{
    CadMaterial, CadMesh, CadMetadata, CadModel, CadNode, CadParts, CadSource, CadUnits,
};
pub use explode::{cad_explode_system, explode_offsets, CadExplode, ExplodeAnimation};
pub use gltf::{base64_decode, parse_gltf};
pub use material::{material_model, MaterialModel, PbrModel, PhongModel};
pub use obj::parse_obj;
pub use parser::{
    cad_parse_system, load_cad, parse_async, request_cad_load, CadFailure, CadParseQueue,
    CadParser, CadParserRegistry,
};
pub use section::{clip_model, plane_segments, SectionPlane};
pub use selection::{cad_select_system, pick, CadSelection, PickHit};
pub use stl::parse_stl;
