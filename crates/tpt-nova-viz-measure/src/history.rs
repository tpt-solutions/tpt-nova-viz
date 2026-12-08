// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::{Measurement, MeasurementKind, MeasurementUnit};
use serde::{Deserialize, Serialize};

/// One completed measurement, as stored in the history and exported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub label: String,
    pub kind: MeasurementKind,
    pub unit: MeasurementUnit,
    /// `None` when the value is not finite (invalid measurement).
    pub value: Option<f64>,
    pub points: Vec<[f64; 3]>,
}

/// World resource recording completed measurements, with undo and redo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeasurementHistory {
    pub entries: Vec<HistoryEntry>,
    /// Entries removed by [`undo`](Self::undo), most recent last, for [`redo`](Self::redo).
    pub undone: Vec<HistoryEntry>,
}

impl MeasurementHistory {
    pub fn push(&mut self, m: &Measurement) {
        self.entries.push(HistoryEntry {
            label: m.label.clone(),
            kind: m.kind,
            unit: m.unit,
            value: m.value.is_finite().then_some(m.value),
            points: m.points.iter().map(|p| p.to_array()).collect(),
        });
        // A new measurement starts a new branch of history, so the redo stack is cleared.
        self.undone.clear();
    }

    /// Removes the most recent measurement and returns it. Returns `None` when empty.
    pub fn undo(&mut self) -> Option<HistoryEntry> {
        let entry = self.entries.pop()?;
        self.undone.push(entry.clone());
        Some(entry)
    }

    /// Restores the most recently undone measurement. Returns `None` when there is none.
    pub fn redo(&mut self) -> Option<HistoryEntry> {
        let entry = self.undone.pop()?;
        self.entries.push(entry.clone());
        Some(entry)
    }

    /// Serialises the history as a pretty-printed JSON array.
    pub fn export_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(&self.entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_nova_viz_core::DVec3;

    fn measurement(label: &str) -> Measurement {
        let mut m = Measurement::new(
            MeasurementKind::Distance,
            MeasurementUnit::Millimeters,
            vec![DVec3::ZERO, DVec3::X],
        );
        m.label = label.into();
        m
    }

    #[test]
    fn undo_and_redo_restore_entries_in_order() {
        let mut h = MeasurementHistory::default();
        h.push(&measurement("a"));
        h.push(&measurement("b"));
        assert_eq!(h.undo().unwrap().label, "b");
        assert_eq!(h.undo().unwrap().label, "a");
        assert!(h.undo().is_none());
        assert_eq!(h.redo().unwrap().label, "a");
        assert_eq!(h.redo().unwrap().label, "b");
        assert!(h.redo().is_none());
        assert_eq!(h.entries.len(), 2);
    }

    #[test]
    fn pushing_after_undo_clears_redo() {
        let mut h = MeasurementHistory::default();
        h.push(&measurement("a"));
        h.push(&measurement("b"));
        h.undo();
        h.push(&measurement("c"));
        assert!(h.redo().is_none());
        let labels: Vec<_> = h.entries.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["a", "c"]);
    }

    #[test]
    fn json_round_trip_and_invalid_values_become_null() {
        let mut h = MeasurementHistory::default();
        let mut ok = Measurement::new(
            MeasurementKind::Distance,
            MeasurementUnit::Millimeters,
            vec![DVec3::ZERO, DVec3::X],
        );
        ok.label = "span".into();
        h.push(&ok);
        let mut bad = ok.clone();
        bad.points.clear();
        let _ = bad.recalculate();
        h.push(&bad);
        let json = h.export_json().unwrap();
        assert!(json.contains("\"span\""));
        assert!(json.contains("null"));
        let back: Vec<HistoryEntry> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, h.entries);
    }
}
