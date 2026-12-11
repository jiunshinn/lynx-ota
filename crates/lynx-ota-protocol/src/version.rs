//! Dotted numeric versions such as `3.4` or `3.4.1-beta`. Anything after the
//! first `-` or `+` is ignored, and missing parts count as zero.

use std::cmp::Ordering;

pub fn parse(v: &str) -> Option<Vec<u64>> {
    let core = v.trim().split(['-', '+']).next()?;
    if core.is_empty() {
        return None;
    }
    core.split('.').map(|p| p.parse::<u64>().ok()).collect()
}

pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    let (a, b) = (parse(a)?, parse(b)?);
    let len = a.len().max(b.len());
    let at = |v: &Vec<u64>, i: usize| v.get(i).copied().unwrap_or(0);
    Some(
        (0..len)
            .map(|i| at(&a, i).cmp(&at(&b, i)))
            .find(|o| o.is_ne())
            .unwrap_or(Ordering::Equal),
    )
}

/// True if a device running `engine` can load bundles that need `min_engine`.
/// Unparseable versions never match.
pub fn engine_satisfies(engine: &str, min_engine: &str) -> bool {
    matches!(
        compare(engine, min_engine),
        Some(Ordering::Greater | Ordering::Equal)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparisons() {
        assert!(engine_satisfies("3.4.1", "3.4"));
        assert!(engine_satisfies("3.4", "3.4.0"));
        assert!(engine_satisfies("3.10", "3.9"));
        assert!(!engine_satisfies("3.3.9", "3.4"));
        assert!(engine_satisfies("3.5.0-rc.1", "3.5"));
        assert!(!engine_satisfies("garbage", "3.4"));
        assert!(!engine_satisfies("3.4", ""));
    }
}
