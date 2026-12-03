//! The JSON output, format 1: one object with `format`, `system`, `items`,
//! `notes` and `summary`. See docs/json-format.md.

use crate::model::Report;
use crate::wsl::MARKER;

/// The report as JSON. With `marker`, the marker line comes first, so a
/// reader can skip anything a login shell printed before it.
pub fn render(report: &Report, marker: bool) -> String {
    let mut text = String::new();
    if marker {
        text.push_str(MARKER);
        text.push('\n');
    }
    text.push_str(&serde_json::to_string_pretty(report).expect("a report is always valid JSON"));
    text.push('\n');
    text
}
