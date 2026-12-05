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

/// World resource recording completed measurements.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeasurementHistory {
    pub entries: Vec<HistoryEntry>,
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
