//! The words of a report that agree with a count.

use crate::limits::Limit;

/// `1 module`, `2 modules`.
pub(crate) fn counted(count: usize, noun: &str) -> String {
    format!("{count} {}", agreeing(count, noun, &format!("{noun}s")))
}

/// `one` for a count of 1, else `many`: `is` or `are`.
pub(crate) fn agreeing<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 { one } else { many }
}

/// `a, b, c, +2 more`: at most [`Limit::HeldInMind`] of `names`.
pub(crate) fn listed(names: &[String]) -> String {
    let shown = names.iter().take(Limit::HeldInMind.get()).cloned().collect::<Vec<_>>().join(", ");
    match names.len().checked_sub(Limit::HeldInMind.get()) {
        Some(more) if more > 0 => format!("{shown}, +{more} more"),
        _ => shown,
    }
}
