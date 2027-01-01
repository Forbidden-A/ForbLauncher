//! Counts for the log.

/// How many of something there are, e.g., "1 file" or "2 files".
pub(crate) fn counted(count: usize, thing: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {thing}{plural}")
}
