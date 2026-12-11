use std::io::Write;

use flate2::write::GzEncoder;
use flate2::Compression;
use lynx_ota_protocol::signing::generate_signing_key;
use lynx_ota_protocol::SigningKey;

use super::*;

struct Fixture {
    _dir: tempfile::TempDir,
    key: SigningKey,
    cfg: ClientConfig,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let key = generate_signing_key();
        let mut keys = TrustedKeys::new();
        keys.insert("k1", key.verifying_key());
        let cfg = ClientConfig::new(
            // Nothing listens here; reports fail silently in the background.
            "http://127.0.0.1:9",
            "demo",
            "production",
            Platform::Ios,
            "3.4.0",
            "native-1",
            "device-1",
            dir.path().join("ota"),
            keys,
        );
        Self {
            _dir: dir,
            key,
            cfg,
        }
    }

    /// Simulates an app process start.
    fn launch(&self) -> OtaClient {
        OtaClient::new(self.cfg.clone()).unwrap()
    }

    fn manifest(&self, id: &str, archive: &[u8]) -> (Manifest, SignedManifest) {
        let m = Manifest {
            release_id: id.into(),
            app_id: "demo".into(),
            channel: "production".into(),
            platform: Platform::Ios,
            entry: "main.lynx.bundle".into(),
            min_engine_version: "3.4".into(),
            native_fingerprint: "native-1".into(),
            archive_sha256: sha256_hex(archive),
            archive_size: archive.len() as u64,
            created_at: 1,
        };
        let s = SignedManifest::sign(&m, "k1", &self.key).unwrap();
        (m, s)
    }

    /// Installs a release with the given main bundle contents as pending.
    fn stage(&self, client: &OtaClient, id: &str, body: &str) {
        let archive = tar_gz(&[
            ("main.lynx.bundle", body.as_bytes()),
            ("lazy/page.bundle", b"lazy"),
        ]);
        let (m, s) = self.manifest(id, &archive);
        client.install(&m, &s, &archive).unwrap();
    }
}

fn tar_gz(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut b = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    for (path, data) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        b.append_data(&mut h, path, *data).unwrap();
    }
    b.into_inner().unwrap().finish().unwrap()
}

fn read_entry(b: &ActiveBundle) -> String {
    fs::read_to_string(&b.entry_path).unwrap()
}

#[test]
fn fresh_install_uses_embedded_bundle() {
    let f = Fixture::new();
    let c = f.launch();
    assert_eq!(c.begin_launch(), None);
    assert_eq!(c.resolve("main.lynx.bundle"), None);
}

#[test]
fn trial_is_promoted_after_first_screen() {
    let f = Fixture::new();
    let c = f.launch();
    c.begin_launch();
    f.stage(&c, "r1", "v1");
    drop(c);

    let c = f.launch();
    let b = c.begin_launch().unwrap();
    assert!(b.is_trial);
    assert_eq!(read_entry(&b), "v1");
    // The iOS sample asks for "main.lynx" and expects ".bundle" appended.
    assert_eq!(c.resolve("main.lynx").unwrap(), b.entry_path);
    assert_eq!(
        fs::read_to_string(c.resolve("lazy/page.bundle").unwrap()).unwrap(),
        "lazy"
    );
    assert_eq!(c.resolve("../state.json"), None);
    assert_eq!(c.resolve("https://cdn.example.com/main.lynx.bundle"), None);
    c.confirm_launch().unwrap();
    drop(c);

    let c = f.launch();
    let b = c.begin_launch().unwrap();
    assert_eq!(b.release_id, "r1");
    assert!(!b.is_trial);
}

#[test]
fn crash_loop_rolls_back_to_current() {
    let f = Fixture::new();
    let c = f.launch();
    c.begin_launch();
    f.stage(&c, "r1", "v1");
    drop(c);
    let c = f.launch();
    c.begin_launch();
    c.confirm_launch().unwrap();
    f.stage(&c, "r2", "v2");
    drop(c);

    // max_trial_launches = 2: two launches that never reach first screen...
    for _ in 0..2 {
        let c = f.launch();
        assert_eq!(c.begin_launch().unwrap().release_id, "r2");
    }
    // ...then the third launch falls back.
    let c = f.launch();
    let b = c.begin_launch().unwrap();
    assert_eq!(b.release_id, "r1");
    assert!(!b.is_trial);
    assert!(c.lock().state.bad.contains(&"r2".to_string()));
    assert!(
        !f.cfg.data_dir.join("releases/r2").exists(),
        "failed release is garbage-collected"
    );
}

#[test]
fn load_error_before_first_screen_rolls_back_immediately() {
    let f = Fixture::new();
    let c = f.launch();
    c.begin_launch();
    f.stage(&c, "r1", "v1");
    drop(c);
    let c = f.launch();
    c.begin_launch();
    c.confirm_launch().unwrap();
    f.stage(&c, "r2", "v2");
    drop(c);

    let c = f.launch();
    assert_eq!(c.begin_launch().unwrap().release_id, "r2");
    match c
        .report_launch_failure("TypeError: x is undefined")
        .unwrap()
    {
        FailureAction::Reload(Some(b)) => assert_eq!(read_entry(&b), "v1"),
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        c.resolve("main.lynx.bundle").unwrap(),
        f.cfg.data_dir.join("releases/r1/files/main.lynx.bundle")
    );
    drop(c);

    // r2 is never retried, even if staged again.
    let c = f.launch();
    assert_eq!(c.begin_launch().unwrap().release_id, "r1");
}

#[test]
fn first_release_failure_falls_back_to_embedded() {
    let f = Fixture::new();
    let c = f.launch();
    c.begin_launch();
    f.stage(&c, "r1", "v1");
    drop(c);
    let c = f.launch();
    c.begin_launch();
    assert_eq!(
        c.report_launch_failure("boom").unwrap(),
        FailureAction::Reload(None)
    );
    assert_eq!(c.resolve("main.lynx.bundle"), None);
}

#[test]
fn errors_after_first_screen_do_not_roll_back() {
    let f = Fixture::new();
    let c = f.launch();
    c.begin_launch();
    f.stage(&c, "r1", "v1");
    drop(c);
    let c = f.launch();
    c.begin_launch();
    c.confirm_launch().unwrap();
    assert_eq!(
        c.report_launch_failure("late error").unwrap(),
        FailureAction::Ignored
    );
    assert_eq!(c.active_bundle().unwrap().release_id, "r1");
}

#[test]
fn rejects_path_traversal_and_symlinks() {
    let f = Fixture::new();
    let c = f.launch();

    let mut raw = Vec::new();
    {
        let mut b = tar::Builder::new(GzEncoder::new(&mut raw, Compression::default()));
        let mut h = tar::Header::new_gnu();
        h.set_size(1);
        h.set_mode(0o644);
        // Bypass tar::Builder's own path checks to forge a malicious entry.
        h.as_gnu_mut().unwrap().name[..12].copy_from_slice(b"../evil.txt\0");
        h.set_cksum();
        b.append(&h, &b"x"[..]).unwrap();
        b.into_inner().unwrap().finish().unwrap();
    }
    let (m, s) = f.manifest("bad1", &raw);
    assert!(c.install(&m, &s, &raw).is_err());
    assert!(!f.cfg.data_dir.join("evil.txt").exists());

    let mut b = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Symlink);
    h.set_size(0);
    b.append_link(&mut h, "main.lynx.bundle", "/etc/passwd")
        .unwrap();
    let archive = b.into_inner().unwrap().finish().unwrap();
    let (m, s) = f.manifest("bad2", &archive);
    assert!(c.install(&m, &s, &archive).is_err());
}

#[test]
fn rejects_archive_without_entry() {
    let f = Fixture::new();
    let c = f.launch();
    let archive = tar_gz(&[("other.bundle", b"x")]);
    let (m, s) = f.manifest("r1", &archive);
    assert!(matches!(
        c.install(&m, &s, &archive),
        Err(ClientError::Rejected(_))
    ));
}

#[test]
fn ignores_releases_for_other_native_builds() {
    let f = Fixture::new();
    let c = f.launch();
    c.begin_launch();
    f.stage(&c, "r1", "v1");
    drop(c);

    // Same data dir, but the app was updated with new native code.
    let mut cfg = f.cfg.clone();
    cfg.native_fingerprint = "native-2".into();
    let c = OtaClient::new(cfg).unwrap();
    assert_eq!(c.begin_launch(), None);
}

#[test]
fn corrupt_state_file_means_embedded() {
    let f = Fixture::new();
    let c = f.launch();
    c.begin_launch();
    f.stage(&c, "r1", "v1");
    drop(c);
    let mut file = fs::File::create(f.cfg.data_dir.join(STATE_FILE)).unwrap();
    file.write_all(b"{not json").unwrap();
    let c = f.launch();
    assert_eq!(c.begin_launch(), None);
}
