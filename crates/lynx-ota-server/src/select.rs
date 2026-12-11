//! Which release a device should run.

use lynx_ota_protocol::api::{UpdateQuery, UpdateResponse};
use lynx_ota_protocol::{rollout, version, Manifest, SignedManifest};

use crate::Meta;

/// Picks the newest release that matches the device's app, channel,
/// platform, native fingerprint and engine version, is not disabled or
/// halted, and includes the device in its rollout.
///
/// A device keeps a release it already has even if the rollout percentage
/// drops later. Lowering the percentage pauses a rollout; disabling a
/// release withdraws it.
pub(crate) fn select<'a>(
    releases: impl Iterator<Item = (&'a Manifest, &'a SignedManifest, &'a Meta)>,
    q: &UpdateQuery,
) -> UpdateResponse {
    let current = q.current_release.as_deref();
    let skipped: Vec<&str> = q.skipped().collect();
    let mut eligible: Vec<_> = releases
        .filter(|(m, _, meta)| {
            !skipped.contains(&m.release_id.as_str())
                && m.app_id == q.app_id
                && m.channel == q.channel
                && m.platform == q.platform
                && m.native_fingerprint == q.native_fingerprint
                && version::engine_satisfies(&q.engine_version, &m.min_engine_version)
                && !meta.disabled
                && !meta.auto_halted
        })
        .collect();
    eligible.sort_by_key(|r| std::cmp::Reverse(r.2.seq));

    let pick = eligible.into_iter().find(|(m, _, meta)| {
        Some(m.release_id.as_str()) == current
            || rollout::in_rollout(&q.device_id, &m.release_id, meta.rollout_percent)
    });

    match (pick, current) {
        (Some((m, _, _)), Some(cur)) if m.release_id == cur => UpdateResponse::None,
        (Some((m, signed, _)), _) => UpdateResponse::Update {
            manifest: signed.clone(),
            archive_url: format!("/v1/releases/{}/archive", m.release_id),
        },
        // The device runs an OTA release that is no longer eligible and
        // nothing replaces it.
        (None, Some(_)) => UpdateResponse::RevertToEmbedded,
        (None, None) => UpdateResponse::None,
    }
}

#[cfg(test)]
mod tests {
    use lynx_ota_protocol::signing::generate_signing_key;
    use lynx_ota_protocol::Platform;

    use super::*;

    fn rel(id: &str, seq: u64, min_engine: &str, fp: &str) -> (Manifest, SignedManifest, Meta) {
        let m = Manifest {
            release_id: id.into(),
            app_id: "demo".into(),
            channel: "production".into(),
            platform: Platform::Android,
            entry: "main.lynx.bundle".into(),
            min_engine_version: min_engine.into(),
            native_fingerprint: fp.into(),
            archive_sha256: "0".repeat(64),
            archive_size: 1,
            created_at: seq,
        };
        let s = SignedManifest::sign(&m, "k", &generate_signing_key()).unwrap();
        let meta = Meta {
            seq,
            rollout_percent: 100,
            disabled: false,
            auto_halted: false,
            successes: 0,
            failures: 0,
        };
        (m, s, meta)
    }

    fn query(current: Option<&str>) -> UpdateQuery {
        UpdateQuery {
            app_id: "demo".into(),
            channel: "production".into(),
            platform: Platform::Android,
            engine_version: "3.4.0".into(),
            native_fingerprint: "fp1".into(),
            device_id: "device-1".into(),
            current_release: current.map(Into::into),
            skip_releases: None,
        }
    }

    fn picked(rels: &[(Manifest, SignedManifest, Meta)], q: &UpdateQuery) -> Option<String> {
        match select(rels.iter().map(|(a, b, c)| (a, b, c)), q) {
            UpdateResponse::Update { manifest, .. } => Some(
                serde_json::from_str::<Manifest>(&manifest.payload)
                    .unwrap()
                    .release_id,
            ),
            UpdateResponse::None => None,
            UpdateResponse::RevertToEmbedded => Some("<embedded>".into()),
        }
    }

    #[test]
    fn newest_compatible_wins() {
        let rels = vec![
            rel("a", 1, "3.0", "fp1"),
            rel("b", 2, "3.4", "fp1"),
            rel("c", 3, "3.9", "fp1"),
            rel("d", 4, "3.0", "fp2"),
        ];
        assert_eq!(picked(&rels, &query(None)).as_deref(), Some("b"));
        assert_eq!(picked(&rels, &query(Some("b"))), None);
    }

    #[test]
    fn disabled_release_falls_back_or_reverts() {
        let mut rels = vec![rel("a", 1, "3.0", "fp1"), rel("b", 2, "3.0", "fp1")];
        rels[1].2.disabled = true;
        assert_eq!(picked(&rels, &query(Some("b"))).as_deref(), Some("a"));
        rels[0].2.auto_halted = true;
        assert_eq!(
            picked(&rels, &query(Some("b"))).as_deref(),
            Some("<embedded>")
        );
        assert_eq!(picked(&rels, &query(None)), None);
    }

    #[test]
    fn kill_switch_falls_back_past_releases_that_failed_on_the_device() {
        let mut rels = vec![
            rel("a", 1, "3.0", "fp1"),
            rel("bad", 2, "3.0", "fp1"),
            rel("c", 3, "3.0", "fp1"),
        ];
        rels[2].2.disabled = true;
        let mut q = query(Some("c"));
        assert_eq!(picked(&rels, &q).as_deref(), Some("bad"));
        q.skip_releases = Some("x, bad".into());
        assert_eq!(picked(&rels, &q).as_deref(), Some("a"));
        rels[0].2.disabled = true;
        assert_eq!(picked(&rels, &q).as_deref(), Some("<embedded>"));
    }

    #[test]
    fn zero_rollout_keeps_existing_devices_only() {
        let mut rels = vec![rel("a", 1, "3.0", "fp1"), rel("b", 2, "3.0", "fp1")];
        rels[1].2.rollout_percent = 0;
        assert_eq!(picked(&rels, &query(Some("a"))), None);
        assert_eq!(picked(&rels, &query(Some("b"))), None);
        assert_eq!(picked(&rels, &query(None)).as_deref(), Some("a"));
    }
}
