// SPDX-License-Identifier: MIT OR Apache-2.0
//! Session files: the source and the view settings, saved as JSON so a view can be reopened.
//! The file is `<source name>.nviz.json`, beside the source. Opening a session file opens its
//! source and restores the view.
use crate::open::SESSION_SUFFIX;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tpt_nova_viz_measure::HistoryEntry;

/// The session format this build writes and reads.
pub const SESSION_VERSION: u32 = 1;
/// Largest session file that will be read. A session is a few hundred bytes.
pub const MAX_SESSION_BYTES: u64 = 1 << 20;
/// Most measurements a session file may hold.
pub const MAX_SESSION_MEASUREMENTS: usize = 1000;
/// Most notes a session file may hold.
pub const MAX_SESSION_NOTES: usize = 200;
/// Longest note text a session file may hold, in characters.
pub const MAX_NOTE_CHARS: usize = 200;

/// A note on a CAD model: its text and the model point it is pinned to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionNote {
    pub text: String,
    pub at: [f64; 3],
}

/// The view settings and the source they apply to. Modes and kinds are stored as words, so the
/// file reads well and survives changes to the Rust enums.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub version: u32,
    /// The source path, as it was when saved.
    pub source: String,
    /// `volume`, `points` or `cad`.
    pub kind: String,
    /// `volume`, `points`, `cad` or `slice`.
    pub mode: String,
    pub window: f32,
    pub level: f32,
    pub point_size: f32,
    pub yaw: f64,
    pub pitch: f64,
    pub zoom: f64,
    /// The CAD pan, as a fraction of the viewport. Zero is centred.
    #[serde(default)]
    pub pan_x: f64,
    #[serde(default)]
    pub pan_y: f64,
    /// Completed measurements, oldest first, as the history holds them. A session saved before
    /// measurements were kept has none.
    #[serde(default)]
    pub measurements: Vec<HistoryEntry>,
    /// Notes placed on the CAD model, oldest first. A session saved before notes existed has none.
    #[serde(default)]
    pub notes: Vec<SessionNote>,
}

/// The file a session for `source` is saved to: the source's name with `.nviz.json` appended,
/// in the same folder.
pub fn session_path(source: &Path) -> PathBuf {
    let mut name = source
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "session".into());
    name.push(SESSION_SUFFIX);
    source.with_file_name(name)
}

/// Checks a session read from disk: the version, the words, and the numbers.
pub fn validate(s: &Session) -> Result<(), String> {
    if !(s.pan_x.is_finite() && s.pan_y.is_finite() && s.pan_x.abs() <= 1.0 && s.pan_y.abs() <= 1.0)
    {
        return Err("pan must be finite and within one viewport of the centre".into());
    }
    if s.version != SESSION_VERSION {
        return Err(format!(
            "session version {} is not supported; this viewer reads version {SESSION_VERSION}",
            s.version
        ));
    }
    if s.source.trim().is_empty() {
        return Err("session names no source".into());
    }
    if !matches!(s.kind.as_str(), "volume" | "points" | "cad") {
        return Err(format!("unknown source kind {:?}", s.kind));
    }
    if !matches!(s.mode.as_str(), "volume" | "points" | "cad" | "slice") {
        return Err(format!("unknown view mode {:?}", s.mode));
    }
    let numbers = [
        s.window as f64,
        s.level as f64,
        s.point_size as f64,
        s.yaw,
        s.pitch,
        s.zoom,
    ];
    if numbers.iter().any(|v| !v.is_finite()) {
        return Err("session has a number that is not finite".into());
    }
    if s.zoom <= 0.0 {
        return Err("session zoom must be positive".into());
    }
    if s.measurements.len() > MAX_SESSION_MEASUREMENTS {
        return Err(format!(
            "session has more than {MAX_SESSION_MEASUREMENTS} measurements"
        ));
    }
    for m in &s.measurements {
        let points_ok = m.points.iter().flatten().all(|v| v.is_finite());
        if !points_ok || m.value.is_some_and(|v| !v.is_finite()) {
            return Err(format!(
                "measurement {:?} has a number that is not finite",
                m.label
            ));
        }
    }
    if s.notes.len() > MAX_SESSION_NOTES {
        return Err(format!("session has more than {MAX_SESSION_NOTES} notes"));
    }
    for n in &s.notes {
        if n.at.iter().any(|v| !v.is_finite()) {
            return Err("a note position is not finite".into());
        }
        if n.text.chars().count() > MAX_NOTE_CHARS {
            return Err(format!("a note is longer than {MAX_NOTE_CHARS} characters"));
        }
    }
    Ok(())
}

/// Reads and checks a session file.
pub fn read_session(path: &Path) -> Result<Session, String> {
    let len = std::fs::metadata(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?
        .len();
    if len > MAX_SESSION_BYTES {
        return Err(format!(
            "{} is larger than a session file can be",
            path.display()
        ));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let session: Session =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    validate(&session)?;
    Ok(session)
}

/// Writes a session file, replacing any earlier one at `path`.
pub fn write_session(path: &Path, session: &Session) -> Result<(), String> {
    let text = serde_json::to_string_pretty(session).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_nova_viz_measure::{MeasurementKind, MeasurementUnit};

    fn sample() -> Session {
        Session {
            version: SESSION_VERSION,
            source: "models/bracket.obj".into(),
            kind: "cad".into(),
            mode: "cad".into(),
            window: 0.8,
            level: 0.4,
            point_size: 2.0,
            yaw: 0.78,
            pitch: 0.5,
            zoom: 1.25,
            pan_x: 0.0,
            pan_y: 0.0,
            measurements: Vec::new(),
            notes: Vec::new(),
        }
    }

    #[test]
    fn notes_round_trip_and_a_bad_note_is_refused() {
        let mut s = sample();
        s.notes.push(SessionNote {
            text: "thin wall".into(),
            at: [1.0, 2.0, 3.0],
        });
        let text = serde_json::to_string(&s).unwrap();
        let back: Session = serde_json::from_str(&text).unwrap();
        assert_eq!(back.notes, s.notes);
        assert!(validate(&back).is_ok());

        let mut bad = sample();
        bad.notes.push(SessionNote {
            text: "x".into(),
            at: [f64::NAN, 0.0, 0.0],
        });
        assert!(validate(&bad).is_err(), "a note position must be finite");

        let mut long = sample();
        long.notes.push(SessionNote {
            text: "x".repeat(MAX_NOTE_CHARS + 1),
            at: [0.0; 3],
        });
        assert!(validate(&long).is_err(), "a note text is capped");
    }

    #[test]
    fn a_session_round_trips_through_a_file() {
        let dir = std::env::temp_dir().join("tpt-nova-viz-session-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = session_path(&dir.join("round-trip.obj"));
        assert_eq!(path.file_name().unwrap(), "round-trip.obj.nviz.json");
        write_session(&path, &sample()).unwrap();
        assert_eq!(read_session(&path).unwrap(), sample());
    }

    #[test]
    fn measurements_round_trip_and_non_finite_points_are_refused() {
        let mut s = sample();
        s.measurements.push(HistoryEntry {
            label: "distance 1".into(),
            kind: MeasurementKind::Distance,
            unit: MeasurementUnit::Millimeters,
            value: Some(12.5),
            points: vec![[0.0, 0.0, 0.0], [12.5, 0.0, 0.0]],
        });
        validate(&s).unwrap();
        let text = serde_json::to_string(&s).unwrap();
        let back: Session = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
        s.measurements[0].points[1][0] = f64::NAN;
        assert!(validate(&s).is_err());
    }

    #[test]
    fn a_session_saved_before_measurements_still_reads() {
        let mut value = serde_json::to_value(sample()).unwrap();
        value.as_object_mut().unwrap().remove("measurements");
        let old: Session = serde_json::from_value(value).unwrap();
        assert!(old.measurements.is_empty());
        validate(&old).unwrap();
    }

    #[test]
    fn bad_sessions_are_refused_with_a_reason() {
        let mut s = sample();
        s.version = 2;
        assert!(validate(&s).unwrap_err().contains("version 2"));
        let mut s = sample();
        s.mode = "turntable".into();
        assert!(validate(&s).is_err());
        let mut s = sample();
        s.kind = "video".into();
        assert!(validate(&s).is_err());
        let mut s = sample();
        s.zoom = 0.0;
        assert!(validate(&s).is_err());
        let mut s = sample();
        s.source = "  ".into();
        assert!(validate(&s).is_err());
    }

    #[test]
    fn an_oversized_or_malformed_file_is_refused() {
        let dir = std::env::temp_dir().join("tpt-nova-viz-session-test");
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("big.nviz.json");
        std::fs::write(&big, vec![b' '; MAX_SESSION_BYTES as usize + 1]).unwrap();
        assert!(read_session(&big).is_err());
        let junk = dir.join("junk.nviz.json");
        std::fs::write(&junk, "{\"version\": 1").unwrap();
        assert!(read_session(&junk).is_err());
    }
}
