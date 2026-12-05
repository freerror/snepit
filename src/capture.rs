use time::{OffsetDateTime, macros::format_description};

/// Suggested title for a fresh capture, using the vault UI's UTC convention.
pub fn default_title() -> String {
    title_at(OffsetDateTime::now_utc())
}

fn title_at(now: OffsetDateTime) -> String {
    // Day intentionally precedes month in the requested capture format.
    now.format(format_description!(
        "[year][day][month]T[hour][minute][second] Snep"
    ))
    .expect("format contains only date and time components")
}

#[cfg(test)]
mod tests {
    #[test]
    fn title_uses_day_before_month_and_pads_each_component() {
        let now = time::macros::datetime!(2026-05-24 03:04:07 UTC);
        assert_eq!(super::title_at(now), "20262405T030407 Snep");
    }
}
