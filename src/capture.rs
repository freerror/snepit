/// Suggested local-time title for a fresh capture.
pub fn default_title() -> String {
    format!("{} Snep", crate::clock::timestamp(crate::clock::now()))
}
