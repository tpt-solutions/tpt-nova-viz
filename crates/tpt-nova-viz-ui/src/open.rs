// SPDX-License-Identifier: MIT OR Apache-2.0
//! Works out what a path holds, so the viewer can open a file given on the command line or
//! dropped on the window.
use std::path::Path;

/// What a path opens as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// A volume: an NRRD file, a DICOM file, or a folder of DICOM slices.
    Volume,
    /// A point cloud: LAS, PTS, XYZ or E57.
    Points,
    /// A CAD model: OBJ, STL, glTF, GLB, STEP or IFC.
    Cad,
    /// A session file written by the viewer, which names a source and the view to restore.
    Session,
}

/// Extension of a session file. It is checked as a whole name, so `model.nviz.json` is a session
/// and `model.json` is not.
pub const SESSION_SUFFIX: &str = ".nviz.json";

/// Returns what `path` opens as, or `None` for a file the viewer does not read. A folder is a
/// DICOM series.
pub fn classify(path: &Path) -> Option<SourceKind> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    if name.ends_with(SESSION_SUFFIX) {
        return Some(SourceKind::Session);
    }
    if path.is_dir() {
        return Some(SourceKind::Volume);
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "nrrd" | "nhdr" | "dcm" | "dicom" => Some(SourceKind::Volume),
        "las" | "pts" | "xyz" | "e57" => Some(SourceKind::Points),
        "obj" | "stl" | "gltf" | "glb" | "stp" | "step" | "ifc" => Some(SourceKind::Cad),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_pick_the_source_kind() {
        assert_eq!(classify(Path::new("a.nrrd")), Some(SourceKind::Volume));
        assert_eq!(classify(Path::new("scan.LAS")), Some(SourceKind::Points));
        assert_eq!(classify(Path::new("bracket.obj")), Some(SourceKind::Cad));
        assert_eq!(
            classify(Path::new("bracket.nviz.json")),
            Some(SourceKind::Session)
        );
        assert_eq!(classify(Path::new("data.json")), None);
        assert_eq!(classify(Path::new("notes.txt")), None);
        assert_eq!(classify(Path::new("no-extension")), None);
    }

    #[test]
    fn a_folder_is_a_volume() {
        let dir = std::env::temp_dir();
        assert_eq!(classify(&dir), Some(SourceKind::Volume));
    }
}
