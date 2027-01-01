//! Whether a version of Minecraft or of a mod is in a range, in the formats of mod loaders.

use std::cmp::Ordering;

/// Compares two versions, where "1.21" is "1.21.0", or returns `None` if one isn't made of
/// numbers, e.g., a snapshot.
fn compare(a: &str, b: &str) -> Option<Ordering> {
    let numbers = |text: &str| -> Option<Vec<u32>> {
        // What's after it only tells builds apart.
        let text = text.split(['-', '+']).next()?;
        text.split('.').map(|it| it.parse().ok()).collect()
    };
    let (mut a, mut b) = (numbers(a)?, numbers(b)?);
    let length = a.len().max(b.len());
    a.resize(length, 0);
    b.resize(length, 0);
    Some(a.cmp(&b))
}

/// The first version after all that start with the first `count` numbers of `version`.
fn end_of(version: &str, count: usize) -> Option<String> {
    let version = version.split(['-', '+']).next()?;
    let mut numbers: Vec<u32> = version
        .split('.')
        .take(count)
        .map(|it| it.parse().ok())
        .collect::<Option<_>>()?;
    *numbers.last_mut()? += 1;
    let numbers: Vec<_> = numbers.iter().map(u32::to_string).collect();
    Some(numbers.join("."))
}

/// Whether `version` is in a range like Fabric's, e.g., ">=1.21 <1.22" or "~1.21.1", or
/// `None` if Forb can't tell.
pub(super) fn in_fabric_range(version: &str, range: &str) -> Option<bool> {
    let mut fits = true;
    for part in range.split_whitespace() {
        let split = part.find(|c: char| c.is_ascii_digit() || matches!(c, 'x' | 'X' | '*'));
        let (operator, wanted) = part.split_at(split?);
        // "1.21-" means "with its betas".
        let wanted = wanted.trim_end_matches('-');
        let wildcard = wanted
            .split('.')
            .position(|it| matches!(it, "x" | "X" | "*"));
        let is_from_to = |from: &str, to: &str| -> Option<bool> {
            Some(compare(version, from)?.is_ge() && compare(version, to)?.is_lt())
        };
        fits &= match (operator, wildcard) {
            (_, Some(0)) => true,
            (_, Some(count)) => {
                let parts: Vec<_> = wanted.split('.').take(count).collect();
                let start = parts.join(".");
                is_from_to(&start, &end_of(&start, count)?)?
            }
            (">=", _) => compare(version, wanted)?.is_ge(),
            (">", _) => compare(version, wanted)?.is_gt(),
            ("<=", _) => compare(version, wanted)?.is_le(),
            ("<", _) => compare(version, wanted)?.is_lt(),
            ("~", _) => is_from_to(wanted, &end_of(wanted, 2)?)?,
            ("^", _) => is_from_to(wanted, &end_of(wanted, 1)?)?,
            ("" | "=", _) => compare(version, wanted)?.is_eq(),
            _ => return None,
        };
    }
    Some(fits)
}

/// Whether `version` comes after `start`, or is the same if that's `included`, where an empty
/// `start` has no limit, or `None` if Forb can't tell.
fn is_after(version: &str, start: &str, included: bool) -> Option<bool> {
    if start.is_empty() {
        return Some(true);
    }
    let order = compare(version, start)?;
    Some(order.is_gt() || (included && order.is_eq()))
}

/// Like `is_after`, for the end of a range.
fn is_before(version: &str, end: &str, included: bool) -> Option<bool> {
    if end.is_empty() {
        return Some(true);
    }
    let order = compare(version, end)?;
    Some(order.is_lt() || (included && order.is_eq()))
}

/// Whether `version` is in a range like Maven's, e.g., "[1.21,1.22)", or `None` if Forb
/// can't tell.
pub(super) fn in_maven_range(version: &str, range: &str) -> Option<bool> {
    let mut rest = range.trim();
    if !rest.starts_with(['[', '(']) {
        // Without brackets it's only a wish.
        return Some(true);
    }
    while let Some(start) = rest.find(['[', '(']) {
        let end = start + rest[start..].find([']', ')'])?;
        let inside = rest[start + 1..end].trim();
        let (from_included, to_included) = (&rest[start..=start] == "[", &rest[end..=end] == "]");
        let fits = match inside.split_once(',') {
            Some((from, to)) => {
                let after = is_after(version, from.trim(), from_included)?;
                let before = is_before(version, to.trim(), to_included)?;
                after && before
            }
            None => compare(version, inside)?.is_eq(),
        };
        if fits {
            return Some(true);
        }
        rest = &rest[end + 1..];
    }
    Some(false)
}

#[cfg(test)]
mod test_range {
    use super::{in_fabric_range, in_maven_range};

    #[test]
    fn fabric() {
        for (range, fits) in [
            (">=1.21 <1.22", true),
            ("~1.21.1", true),
            ("~1.21", true),
            ("1.21.x", true),
            ("1.21", false),
            ("1.21.1", true),
            (">=1.21.2-", false),
            ("*", true),
            ("^1.20", true),
        ] {
            assert_eq!(in_fabric_range("1.21.1", range), Some(fits), "{range}");
        }
        assert_eq!(in_fabric_range("25w05a", ">=1.21"), None);
    }

    #[test]
    fn maven() {
        for (range, fits) in [
            ("[1.21,1.22)", true),
            ("[1.21.1]", true),
            ("(1.21.1,)", false),
            ("[1.20,1.20.4],[1.21,)", true),
            ("[1.20,1.21)", false),
            ("1.20", true),
        ] {
            assert_eq!(in_maven_range("1.21.1", range), Some(fits), "{range}");
        }
    }
}
