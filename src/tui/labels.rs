use super::line;
use snepit::Revision;
use std::collections::BTreeSet;
use time::{OffsetDateTime, macros::format_description};

pub fn version_label(version: &Revision) -> String {
    format!(
        "{} {} {}",
        &version.hash()[..8],
        version.action,
        date(version.timestamp)
    )
}

pub fn date(timestamp: i64) -> String {
    OffsetDateTime::from_unix_timestamp(timestamp)
        .ok()
        .and_then(|time| {
            time.format(format_description!("[year]-[month]-[day] [hour]:[minute]Z"))
                .ok()
        })
        .unwrap_or_else(|| timestamp.to_string())
}

pub fn tags(values: &BTreeSet<String>) -> String {
    values
        .iter()
        .map(|s| line(s))
        .collect::<Vec<_>>()
        .join(", ")
}
