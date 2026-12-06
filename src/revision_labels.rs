use crate::Revision;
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
            crate::clock::local_time(time).format(format_description!("[year]-[month]-[day] [hour]:[minute] [offset_hour sign:mandatory]:[offset_minute]"))
                .ok()
        })
        .unwrap_or_else(|| timestamp.to_string())
}
