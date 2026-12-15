//! The helper's side: how it says what a bundle held.

use plugin_host::ScanReport;

use crate::PREFIX;

/// The one line the helper prints for a bundle it read: [`PREFIX`], then
/// the report as JSON. Anything else it (or a plug-in) prints is skipped.
#[must_use]
pub fn line(report: &ScanReport) -> String {
    format!("{PREFIX}{}", serde_json::to_string(report).expect("a report is plain data"))
}
