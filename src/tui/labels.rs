use super::line;
pub use snepit::revision_labels::{date, version_label};
use std::collections::BTreeSet;

pub fn tags(values: &BTreeSet<String>) -> String {
    values
        .iter()
        .map(|s| line(s))
        .collect::<Vec<_>>()
        .join(", ")
}
