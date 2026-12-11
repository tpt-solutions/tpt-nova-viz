// SPDX-License-Identifier: MIT OR Apache-2.0
//! Notes on a CAD model, kept in a JSON sidecar file, so an agent (or a person, by hand) can
//! mark points on a model without changing the model file. The sidecar is:
//!
//! ```json
//! { "model": "bracket.obj", "notes": [ { "position": [1.0, 2.0, 3.0], "text": "check hole" } ] }
//! ```
//!
//! Positions are in the model's own units, as the file stores them.
use crate::commands::CmdResult;
use serde_json::{json, Value};
use std::path::Path;
use tpt_nova_viz_cad::load_cad;
use tpt_nova_viz_core::DVec3;

/// Longest note, in characters.
pub const MAX_NOTE_CHARS: usize = 500;
/// Most notes one sidecar may hold.
pub const MAX_NOTES: usize = 10_000;
/// Largest sidecar that will be read back and extended.
pub const MAX_SIDECAR_BYTES: u64 = 16 << 20;

/// Adds a note at `position` to the sidecar, creating it if it does not exist. The model must
/// load, so a note cannot be attached to a file that is not a model.
pub fn add_note(model: &Path, sidecar: &Path, position: DVec3, text: &str) -> CmdResult {
    let loaded = load_cad(model).map_err(|e| e.to_string())?;
    let text = text.trim();
    if text.is_empty() {
        return Err("note text is empty".into());
    }
    if text.chars().count() > MAX_NOTE_CHARS {
        return Err(format!(
            "note text is longer than {MAX_NOTE_CHARS} characters"
        ));
    }
    if !position.is_finite() {
        return Err("note position must be finite".into());
    }

    let mut doc = if sidecar.exists() {
        let len = std::fs::metadata(sidecar).map_err(|e| e.to_string())?.len();
        if len > MAX_SIDECAR_BYTES {
            return Err(format!(
                "{} is larger than {MAX_SIDECAR_BYTES} bytes",
                sidecar.display()
            ));
        }
        let raw = std::fs::read_to_string(sidecar).map_err(|e| e.to_string())?;
        serde_json::from_str::<Value>(&raw).map_err(|e| format!("{}: {e}", sidecar.display()))?
    } else {
        let name = model
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("model");
        json!({ "model": name, "notes": [] })
    };

    let notes = doc
        .get_mut("notes")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| format!("{}: no notes array", sidecar.display()))?;
    if notes.len() >= MAX_NOTES {
        return Err(format!(
            "{} already holds {MAX_NOTES} notes",
            sidecar.display()
        ));
    }
    notes.push(json!({ "position": position.to_array(), "text": text }));
    let count = notes.len();

    let out = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    std::fs::write(sidecar, out).map_err(|e| e.to_string())?;

    let bounds = loaded.bounds;
    let inside = position.cmpge(bounds.min).all() && position.cmple(bounds.max).all();
    let mut msg = format!("note {count} added to {}", sidecar.display());
    if !inside {
        msg.push_str("\nwarning: the point is outside the model's bounds");
    }
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_model() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/bracket.obj")
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("tpt-nova-viz-notes-test");
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn notes_accumulate_in_the_sidecar() {
        let sidecar = scratch("accumulate.json");
        let _ = std::fs::remove_file(&sidecar);
        let model = sample_model();
        add_note(&model, &sidecar, DVec3::new(1.0, 1.0, 1.0), " first ").unwrap();
        let msg = add_note(&model, &sidecar, DVec3::new(2.0, 1.0, 1.0), "second").unwrap();
        assert!(msg.starts_with("note 2 added"), "{msg}");
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&sidecar).unwrap()).unwrap();
        assert_eq!(doc["model"], "bracket.obj");
        assert_eq!(doc["notes"][0]["text"], "first");
        assert_eq!(doc["notes"][1]["position"], json!([2.0, 1.0, 1.0]));
    }

    #[test]
    fn bad_notes_are_refused_and_outside_points_are_flagged() {
        let sidecar = scratch("refused.json");
        let _ = std::fs::remove_file(&sidecar);
        let model = sample_model();
        assert!(add_note(&model, &sidecar, DVec3::ZERO, "   ").is_err());
        let long = "x".repeat(MAX_NOTE_CHARS + 1);
        assert!(add_note(&model, &sidecar, DVec3::ZERO, &long).is_err());
        assert!(add_note(&model, &sidecar, DVec3::new(f64::NAN, 0.0, 0.0), "nan").is_err());
        assert!(
            !sidecar.exists(),
            "a refused note must not create the sidecar"
        );

        let far = add_note(&model, &sidecar, DVec3::splat(1.0e6), "far away").unwrap();
        assert!(far.contains("outside the model's bounds"), "{far}");
    }

    #[test]
    fn a_file_that_is_not_a_sidecar_is_not_overwritten() {
        let sidecar = scratch("not-a-sidecar.json");
        std::fs::write(&sidecar, r#"{"something":"else"}"#).unwrap();
        assert!(add_note(&sample_model(), &sidecar, DVec3::ZERO, "x").is_err());
        assert_eq!(
            std::fs::read_to_string(&sidecar).unwrap(),
            r#"{"something":"else"}"#
        );
    }
}
