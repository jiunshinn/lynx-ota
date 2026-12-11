use sha2::{Digest, Sha256};

/// Deterministic bucket in `0..100` for a device and release. The same device
/// always lands in the same bucket for a given release, and buckets are
/// independent across releases.
pub fn bucket(device_id: &str, release_id: &str) -> u8 {
    let mut h = Sha256::new();
    h.update(release_id.as_bytes());
    h.update(b":");
    h.update(device_id.as_bytes());
    let d = h.finalize();
    let n = u64::from_be_bytes(d[..8].try_into().unwrap());
    (n % 100) as u8
}

pub fn in_rollout(device_id: &str, release_id: &str, percent: u8) -> bool {
    bucket(device_id, release_id) < percent.min(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_and_distribution() {
        assert!(!in_rollout("d", "r", 0));
        assert!(in_rollout("d", "r", 100));
        let hits = (0..10_000)
            .filter(|i| in_rollout(&format!("dev-{i}"), "r1", 25))
            .count();
        assert!((2_200..2_800).contains(&hits), "got {hits}");
    }
}
