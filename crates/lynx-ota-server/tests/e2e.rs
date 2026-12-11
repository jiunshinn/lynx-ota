//! Runs the real server, publishes with the CLI library, and updates with the
//! client library, simulating app restarts by recreating `OtaClient`.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use lynx_ota_cli::{prepare_release, Admin, ReleaseSpec};
use lynx_ota_client::{CheckOutcome, ClientConfig, OtaClient};
use lynx_ota_protocol::api::ReleasePatch;
use lynx_ota_protocol::signing::generate_signing_key;
use lynx_ota_protocol::{Platform, SigningKey, TrustedKeys};
use lynx_ota_server::{build_app, Config};

const TOKEN: &str = "test-admin-token-0123456789";

struct Env {
    dir: tempfile::TempDir,
    url: String,
    key: SigningKey,
    admin: Admin,
    _rt: tokio::runtime::Runtime,
}

impl Env {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let key = generate_signing_key();
        let mut keys = TrustedKeys::new();
        keys.insert("k1", key.verifying_key());
        let cfg = Config {
            data_dir: dir.path().join("server"),
            admin_token: TOKEN.into(),
            trusted_keys: keys,
            halt_min_failures: 2,
            halt_failure_percent: 50,
            max_archive_bytes: 10 * 1024 * 1024,
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let url = rt.block_on(async {
            let app = build_app(cfg).await.unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            format!("http://{addr}")
        });
        let admin = Admin::new(&url, TOKEN);
        Self {
            dir,
            url,
            key,
            admin,
            _rt: rt,
        }
    }

    fn client_cfg(&self, device: &str) -> ClientConfig {
        let mut keys = TrustedKeys::new();
        keys.insert("k1", self.key.verifying_key());
        ClientConfig::new(
            &self.url,
            "demo",
            "production",
            Platform::Android,
            "3.4.0",
            "native-1",
            device,
            self.dir.path().join(format!("device-{device}")),
            keys,
        )
    }

    /// Writes a fake rspeedy `dist` and publishes it. Returns the release id.
    fn publish(&self, name: &str, main: &str, min_engine: &str, rollout: u8) -> String {
        let dist = self.dir.path().join(format!("dist-{name}"));
        fs::create_dir_all(dist.join("async")).unwrap();
        fs::write(dist.join("main.lynx.bundle"), main).unwrap();
        fs::write(dist.join("async/page.lynx.bundle"), format!("{main}-lazy")).unwrap();
        let spec = ReleaseSpec {
            app_id: "demo".into(),
            channel: "production".into(),
            platform: Platform::Android,
            entry: "main.lynx.bundle".into(),
            min_engine_version: min_engine.into(),
            native_fingerprint: "native-1".into(),
        };
        let (signed, archive) = prepare_release(&spec, &dist, "k1", &self.key).unwrap();
        self.admin
            .publish(&signed, &archive, rollout)
            .unwrap()
            .manifest
            .release_id
    }

    fn failures(&self, id: &str) -> u64 {
        self.admin
            .list(Some("demo"), None, None)
            .unwrap()
            .into_iter()
            .find(|r| r.manifest.release_id == id)
            .unwrap()
            .failures
    }
}

fn read(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

fn wait_for(mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(5), "timed out");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn full_release_lifecycle() {
    let env = Env::start();
    let cfg = env.client_cfg("device-a");

    // Fresh install: nothing published yet, embedded bundle.
    let c = OtaClient::new(cfg.clone()).unwrap();
    assert_eq!(c.begin_launch(), None);
    assert_eq!(c.check_for_update().unwrap(), CheckOutcome::UpToDate);

    // v1: download, then run it on the next launch and confirm.
    let v1 = env.publish("v1", "v1", "3.4", 100);
    assert_eq!(
        c.check_for_update().unwrap(),
        CheckOutcome::Downloaded {
            release_id: v1.clone()
        }
    );
    assert_eq!(
        c.check_for_update().unwrap(),
        CheckOutcome::UpToDate,
        "staged release is reported back"
    );
    drop(c);
    let c = OtaClient::new(cfg.clone()).unwrap();
    let b = c.begin_launch().unwrap();
    assert_eq!((b.release_id.as_str(), b.is_trial), (v1.as_str(), true));
    assert_eq!(read(&c.resolve("main.lynx.bundle").unwrap()), "v1");
    assert_eq!(
        read(&c.resolve("async/page.lynx.bundle").unwrap()),
        "v1-lazy"
    );
    c.confirm_launch().unwrap();
    wait_for(|| env.admin.list(None, None, None).unwrap()[0].successes == 1);

    // A release needing a newer Lynx engine is never offered.
    env.publish("future", "future", "99.0", 100);
    assert_eq!(c.check_for_update().unwrap(), CheckOutcome::UpToDate);

    // v2 crashes on startup twice, so the third launch rolls back to v1.
    let v2 = env.publish("v2", "v2", "3.4", 100);
    assert_eq!(
        c.check_for_update().unwrap(),
        CheckOutcome::Downloaded {
            release_id: v2.clone()
        }
    );
    drop(c);
    for _ in 0..2 {
        let c = OtaClient::new(cfg.clone()).unwrap();
        assert_eq!(c.begin_launch().unwrap().release_id, v2);
    }
    let c = OtaClient::new(cfg.clone()).unwrap();
    assert_eq!(read(&c.begin_launch().unwrap().entry_path), "v1");
    wait_for(|| env.failures(&v2) == 1);
    // The device tells the server v2 failed here, so it isn't offered again.
    assert_eq!(c.check_for_update().unwrap(), CheckOutcome::UpToDate);

    // A second device fails to load v2 too, which crosses the auto-halt
    // threshold (2 failures, 50%).
    let c2 = OtaClient::new(env.client_cfg("device-b")).unwrap();
    c2.begin_launch();
    c2.check_for_update().unwrap();
    drop(c2);
    let c2 = OtaClient::new(env.client_cfg("device-b")).unwrap();
    c2.begin_launch();
    c2.report_launch_failure("TypeError").unwrap();
    wait_for(|| {
        env.admin
            .list(None, None, None)
            .unwrap()
            .iter()
            .any(|r| r.manifest.release_id == v2 && r.auto_halted)
    });
    assert_eq!(
        c.check_for_update().unwrap(),
        CheckOutcome::UpToDate,
        "halted v2 is no longer offered"
    );

    // Kill switch on v1. v2 is re-enabled on the server, but it failed on
    // this device, so the device reverts to embedded instead of taking it.
    env.admin
        .patch(
            &v2,
            &ReleasePatch {
                disabled: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
    env.admin
        .patch(
            &v1,
            &ReleasePatch {
                disabled: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(c.check_for_update().unwrap(), CheckOutcome::RevertScheduled);
    drop(c);
    let c = OtaClient::new(cfg.clone()).unwrap();
    assert_eq!(c.begin_launch(), None);

    // Re-enabling v1 restores it from the copy still on disk.
    env.admin
        .patch(
            &v1,
            &ReleasePatch {
                disabled: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        c.check_for_update().unwrap(),
        CheckOutcome::Staged {
            release_id: v1.clone()
        }
    );
}

#[test]
fn staged_rollout_and_admin_auth() {
    let env = Env::start();
    let id = env.publish("v1", "v1", "3.4", 30);
    let mut updated = 0;
    for i in 0..60 {
        let c = OtaClient::new(env.client_cfg(&format!("d{i}"))).unwrap();
        c.begin_launch();
        if matches!(
            c.check_for_update().unwrap(),
            CheckOutcome::Downloaded { .. }
        ) {
            updated += 1;
        }
    }
    assert!(
        (8..=30).contains(&updated),
        "30% rollout reached {updated}/60 devices"
    );

    let bad = Admin::new(&env.url, "wrong-token-wrong-token");
    assert!(bad
        .list(None, None, None)
        .unwrap_err()
        .to_string()
        .contains("401"));
    assert!(bad.patch(&id, &ReleasePatch::default()).is_err());
}

#[test]
fn server_rejects_unsigned_or_mismatched_uploads() {
    let env = Env::start();
    let dist = env.dir.path().join("dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("main.lynx.bundle"), "x").unwrap();
    let spec = ReleaseSpec {
        app_id: "demo".into(),
        channel: "production".into(),
        platform: Platform::Android,
        entry: "main.lynx.bundle".into(),
        min_engine_version: "3.4".into(),
        native_fingerprint: "native-1".into(),
    };

    // Signed by a key the server doesn't trust.
    let (signed, archive) = prepare_release(&spec, &dist, "k1", &generate_signing_key()).unwrap();
    let err = env
        .admin
        .publish(&signed, &archive, 100)
        .unwrap_err()
        .to_string();
    assert!(err.contains("400"), "{err}");

    // Valid signature, but the uploaded archive isn't the one it describes.
    let (signed, mut archive) = prepare_release(&spec, &dist, "k1", &env.key).unwrap();
    archive.push(0);
    let err = env
        .admin
        .publish(&signed, &archive, 100)
        .unwrap_err()
        .to_string();
    assert!(err.contains("does not match"), "{err}");
}
