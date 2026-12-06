use time::{OffsetDateTime, UtcOffset, macros::format_description};

/// Resolve the OS offset for this instant (not today's offset for historical revisions).
/// Fall back to UTC if the host can't supply a time zone.
pub(crate) fn local_time(instant: OffsetDateTime) -> OffsetDateTime {
    instant.to_offset(UtcOffset::local_offset_at(instant).unwrap_or(UtcOffset::UTC))
}

pub(crate) fn now() -> OffsetDateTime {
    local_time(OffsetDateTime::now_utc())
}

pub(crate) fn timestamp(time: OffsetDateTime) -> String {
    // Day intentionally precedes month.
    time.format(format_description!(
        "[year][day][month]T[hour][minute][second]"
    ))
    .expect("format contains only date and time components")
}

#[cfg(test)]
mod tests {
    #[test]
    fn stamp_uses_local_calendar_day_and_clock_across_midnight() {
        let time = time::macros::datetime!(2026-05-24 03:04:07 UTC)
            .to_offset(time::macros::offset!(-05:00));
        assert_eq!(super::timestamp(time), "20262305T220407");
    }
}
